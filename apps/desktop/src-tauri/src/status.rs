use crate::tray::TrayIconState;
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    sync::{Mutex, PoisonError},
    time::Duration,
};

struct Feed {
    state: &'static str,
    listeners: Vec<UnixStream>,
}

static FEED: Mutex<Feed> = Mutex::new(Feed {
    state: "idle",
    listeners: Vec::new(),
});

fn socket_path() -> Option<PathBuf> {
    // no fallback to /tmp, where other users could see or replace the socket
    std::env::var_os("XDG_RUNTIME_DIR").map(|dir| PathBuf::from(dir).join("murmur-status.sock"))
}

fn send(stream: &mut UnixStream, state: &str) -> bool {
    writeln!(stream, "{state}").is_ok()
}

pub(crate) fn publish(state: TrayIconState) {
    let state = match state {
        TrayIconState::Idle => "idle",
        TrayIconState::Recording => "recording",
        TrayIconState::Transcribing => "transcribing",
    };
    let mut feed = FEED.lock().unwrap_or_else(PoisonError::into_inner);
    if feed.state != state {
        feed.state = state;
        feed.listeners.retain_mut(|stream| send(stream, state));
    }
}

pub(crate) fn is_busy() -> bool {
    FEED.lock().unwrap_or_else(PoisonError::into_inner).state != "idle"
}

/// Only the app itself serves this, never a headless run, so an existing socket is a leftover.
pub(crate) fn serve() {
    let Some(path) = socket_path() else { return };
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(error) => {
            log::warn!("Status for bars and scripts is off: {error}");
            return;
        }
    };
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            // a stuck reader must never hold up a dictation
            if stream.set_nonblocking(true).is_err() {
                continue;
            }
            let mut feed = FEED.lock().unwrap_or_else(PoisonError::into_inner);
            if send(&mut stream, feed.state) {
                feed.listeners.push(stream);
            }
        }
    });
}

fn line(state: &str, json: bool) -> String {
    if json {
        serde_json::json!({ "text": state, "alt": state, "class": state }).to_string()
    } else {
        state.to_string()
    }
}

fn ask() -> Option<String> {
    let stream = UnixStream::connect(socket_path()?).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
    let mut state = String::new();
    BufReader::new(stream).read_line(&mut state).ok()?;
    (!state.is_empty()).then_some(state)
}

pub(crate) fn is_running() -> bool {
    ask().is_some()
}

/// Print what the running app is doing. Returns the exit code.
pub fn print(follow: bool, json: bool) -> i32 {
    let Some(path) = socket_path() else {
        eprintln!("XDG_RUNTIME_DIR is not set. Run this from your desktop session.");
        return 1;
    };
    let mut last = String::new();
    let mut show = |state: &str| {
        if last == state {
            return true;
        }
        last = state.to_string();
        let mut out = std::io::stdout();
        writeln!(out, "{}", line(state, json))
            .and_then(|()| out.flush())
            .is_ok()
    };
    loop {
        if let Ok(stream) = UnixStream::connect(&path) {
            for state in BufReader::new(stream).lines().map_while(Result::ok) {
                if !show(&state) || !follow {
                    return 0;
                }
            }
        }
        if !show("off") || !follow {
            return 0;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}
