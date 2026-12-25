//! Updates for the Linux AppImage, only when the user asks.
//!
//! The download must carry a minisign signature from the key built into this
//! copy, and the signed comment must name a newer version, so an old release
//! can't be passed off as an update. The old copy then waits for the new one to
//! answer on the status socket, and puts itself back if that doesn't happen.

use futures_util::StreamExt;
use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

// builds without a key can't update themselves
const PUBLIC_KEY: Option<&str> = option_env!("MURMUR_UPDATE_PUBLIC_KEY");
const FEED: &str = match option_env!("MURMUR_UPDATE_FEED") {
    Some(feed) => feed,
    None => "https://github.com/semyonfox/murmur/releases/latest/download/linux-update.json",
};
const MAX_DOWNLOAD_BYTES: u64 = 1024 * 1024 * 1024;
const STOP_LIMIT: Duration = Duration::from_secs(20);
const START_LIMIT: Duration = Duration::from_secs(60);
/// How long the new version must keep running once it has answered.
const SETTLE: Duration = Duration::from_secs(5);

/// A new version may upgrade these in a way the old one can't read.
const SAVED_FILES: [&str; 3] = ["history.db", "history.db-wal", "settings_store.json"];

const NOT_TRUSTED: &str =
    "The download couldn't be confirmed as a real Murmur release, so it was not installed. You still have your current version.";

#[derive(Deserialize)]
struct Release {
    version: String,
    url: String,
    signature: String,
}

fn parse_version(version: &str) -> Option<[u64; 3]> {
    let parts: Vec<u64> = version
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    parts.try_into().ok()
}

fn is_newer(version: &str, current: &str) -> bool {
    matches!((parse_version(version), parse_version(current)), (Some(new), Some(old)) if new > old)
}

fn signed_name(version: &str) -> String {
    format!("murmur {version} {}", std::env::consts::ARCH)
}

/// The AppImage this copy runs from, if it can be replaced.
fn installed_file() -> Option<PathBuf> {
    PUBLIC_KEY?;
    let path = PathBuf::from(std::env::var_os("APPIMAGE")?);
    let folder = path.parent()?;
    tempfile::tempfile_in(folder).ok()?;
    path.is_file().then_some(path)
}

fn beside(path: &Path, ending: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(ending);
    name.into()
}

fn client() -> Result<reqwest::Client, String> {
    let https_only = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() > 5 || attempt.url().scheme() != "https" {
            attempt.stop()
        } else {
            attempt.follow()
        }
    });
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(30))
        .redirect(https_only)
        .build()
        .map_err(|_| {
            "Could not set up the network connection. Restart Murmur, then try again.".into()
        })
}

async fn get(url: &str) -> Result<reqwest::Response, String> {
    let url = reqwest::Url::parse(url).map_err(|_| NOT_TRUSTED.to_string())?;
    if url.scheme() != "https" && !crate::http_client::is_loopback(&url) {
        return Err(NOT_TRUSTED.into());
    }
    client()?
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| {
            log::warn!("Update request failed: {}", error.without_url());
            "Could not reach the update server. Check your internet connection, then try again."
                .into()
        })
}

async fn newest_release() -> Result<Option<Release>, String> {
    let release: Release = get(FEED)
        .await?
        .json()
        .await
        .map_err(|_| "The update server sent something Murmur can't read. Try again later.")?;
    Ok(is_newer(&release.version, env!("CARGO_PKG_VERSION")).then_some(release))
}

async fn download(
    release: &Release,
    key: &PublicKey,
    folder: &Path,
) -> Result<tempfile::NamedTempFile, String> {
    let not_saved = |_| {
        "Could not save the update. Check there is free disk space, then try again.".to_string()
    };
    let signature = Signature::decode(&release.signature).map_err(|_| NOT_TRUSTED)?;
    // finalize also checks this comment against the key, so the version can't be swapped
    if signature.trusted_comment() != signed_name(&release.version) {
        return Err(NOT_TRUSTED.into());
    }
    let mut verifier = key.verify_stream(&signature).map_err(|_| NOT_TRUSTED)?;
    let mut file = tempfile::NamedTempFile::new_in(folder).map_err(not_saved)?;
    let mut body = get(&release.url).await?.bytes_stream();
    let mut received = 0;
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|_| {
            "The download stopped early. Check your internet connection, then try again."
        })?;
        received += chunk.len() as u64;
        if received > MAX_DOWNLOAD_BYTES {
            return Err(NOT_TRUSTED.into());
        }
        verifier.update(&chunk);
        file.write_all(&chunk).map_err(not_saved)?;
    }
    verifier.finalize().map_err(|_| NOT_TRUSTED)?;
    file.as_file().sync_all().map_err(not_saved)?;
    Ok(file)
}

/// Keeps the running version beside the new one. The installed path always holds
/// a whole file, even if the computer stops halfway.
fn swap_in(file: tempfile::NamedTempFile, installed: &Path) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let previous = beside(installed, ".previous");
    let kept = tempfile::NamedTempFile::new_in(installed.parent().unwrap_or(Path::new(".")))?;
    std::fs::copy(installed, kept.path())?;
    kept.persist(&previous)?;
    file.as_file()
        .set_permissions(std::fs::Permissions::from_mode(0o755))?;
    file.persist(installed)?;
    Ok(previous)
}

pub fn is_available() -> bool {
    installed_file().is_some()
}

pub async fn check() -> Result<Option<String>, String> {
    if !is_available() {
        return Ok(None);
    }
    Ok(newest_release().await?.map(|release| release.version))
}

/// Downloads, checks and swaps in the newest version, then quits so the old copy
/// can start it.
pub async fn install(app: &AppHandle) -> Result<(), String> {
    let (Some(installed), Some(key)) = (installed_file(), PUBLIC_KEY) else {
        return Err(
            "This copy of Murmur can't update itself. Update it the way you installed it.".into(),
        );
    };
    let key = PublicKey::from_base64(key).map_err(|_| NOT_TRUSTED)?;
    let Some(release) = newest_release().await? else {
        return Err("You already have the newest version.".into());
    };
    let folder = installed.parent().ok_or(NOT_TRUSTED)?;
    let data = crate::portable::app_data_dir(app)
        .map_err(|_| "Murmur can't find its data folder. Restart it, then try again.")?;
    let file = download(&release, &key, folder).await?;
    if crate::status::is_busy() {
        return Err("Murmur is busy with a dictation. Update again when it has finished.".into());
    }
    let started = swap_in(file, &installed).and_then(|previous| {
        Command::new(previous)
            .arg("--finish-update")
            .arg(&installed)
            .arg(&data)
            .spawn()
    });
    match started {
        Ok(_) => {
            log::info!("Updating to {}", release.version);
            app.exit(0);
            Ok(())
        }
        Err(error) => {
            log::error!("Could not start the update: {error}");
            let _ = std::fs::rename(beside(&installed, ".previous"), &installed);
            Err("The update could not start, so your version is unchanged. Try again.".into())
        }
    }
}

fn wait_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

fn starts(installed: &Path) -> bool {
    let Ok(mut new) = Command::new(installed).spawn() else {
        return false;
    };
    let mut running = || matches!(new.try_wait(), Ok(None));
    let mut stopped = false;
    let answered = wait_until(START_LIMIT, || {
        stopped = !running();
        stopped || crate::status::is_running()
    });
    if answered && !stopped {
        std::thread::sleep(SETTLE);
        if running() && crate::status::is_running() {
            return true;
        }
    }
    let _ = new.kill();
    let _ = new.wait();
    false
}

fn copy_data(from: &Path, to: &Path) -> std::io::Result<()> {
    for name in SAVED_FILES {
        let (source, target) = (from.join(name), to.join(name));
        if source.exists() {
            std::fs::copy(source, target)?;
        } else if target.exists() {
            std::fs::remove_file(target)?;
        }
    }
    Ok(())
}

/// Runs in the old copy after the app has quit. Returns the exit code.
pub fn finish(installed: &Path, data: &Path) -> i32 {
    if !wait_until(STOP_LIMIT, || !crate::status::is_running()) {
        eprintln!("Murmur is still running, so the update waits for its next start.");
        return 1;
    }
    let saved = tempfile::tempdir_in(data).and_then(|saved| {
        copy_data(data, saved.path())?;
        Ok(saved)
    });
    let saved = match saved {
        Ok(saved) => saved,
        Err(error) => {
            eprintln!("Could not back up your history, so the update was undone: {error}");
            return put_back(installed);
        }
    };
    if starts(installed) {
        return 0;
    }
    eprintln!("The new version did not start. Putting the old one back.");
    if let Err(error) = copy_data(saved.path(), data) {
        let kept = saved.keep();
        eprintln!(
            "Your history from before the update is in {}: {error}",
            kept.display()
        );
    }
    put_back(installed)
}

fn put_back(installed: &Path) -> i32 {
    let restored = std::fs::rename(beside(installed, ".previous"), installed)
        .and_then(|()| Command::new(installed).arg("--update-failed").spawn());
    match restored {
        Ok(_) => 0,
        Err(error) => {
            eprintln!("Could not put the old version back: {error}");
            1
        }
    }
}

/// `murmur --update` asks the running app to do this without opening a window.
pub fn install_from_cli(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = install(&app).await {
            log::warn!("{error}");
            let _ = tauri::Emitter::emit(&app, "update-error", error);
        }
    });
}

pub fn last_update_failed(app: &AppHandle) -> bool {
    app.state::<crate::CliArgs>().update_failed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_higher_version_is_an_update() {
        assert!(is_newer("0.10.0", "0.9.9"));
        for same_or_broken in ["0.9.9", "0.9.8", "1.0", "1.0.0-beta", ""] {
            assert!(!is_newer(same_or_broken, "0.9.9"), "{same_or_broken}");
        }
    }
}
