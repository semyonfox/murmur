use crate::managers::audio::AudioRecordingManager;
use crate::managers::history::HistoryManager;
use log::{error, info, warn};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};

/// Insert the newest dictation again, using the normal insertion settings.
pub fn paste_last_transcript(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        if app.state::<Arc<AudioRecordingManager>>().is_recording() {
            warn!("Ignored paste-last while a recording is running");
            return;
        }
        let entry = app
            .state::<Arc<HistoryManager>>()
            .get_latest_completed_entry();
        let text = match entry {
            Ok(Some(entry)) => entry.final_text().to_string(),
            Ok(None) => {
                info!("There is no dictation to paste again");
                return;
            }
            Err(error) => {
                error!("Could not read the last dictation: {error}");
                return;
            }
        };
        if shortcut_still_held() {
            warn!("Shortcut keys stayed down, so the last dictation was copied instead of pasted");
            if let Err(error) = crate::clipboard::write_text_to_clipboard(&app, &text) {
                error!("Could not copy the last dictation: {error}");
            }
            let _ = app.emit("paste-error", ());
            return;
        }
        let handle = app.clone();
        let queued = app.run_on_main_thread(move || {
            if let Err(error) = crate::clipboard::paste(text, handle.clone()) {
                error!("Could not paste the last dictation: {error}");
                let _ = handle.emit("paste-error", ());
            }
        });
        if let Err(error) = queued {
            error!("Could not queue the paste: {error}");
        }
    });
}

// keys held from the calling shortcut would turn ctrl+v into another shortcut
#[cfg(target_os = "linux")]
fn shortcut_still_held() -> bool {
    use crate::linux_modifier_guard::{wait_for_release, ModifierReadiness};
    wait_for_release(std::time::Duration::from_millis(750)) == ModifierReadiness::Held
}

#[cfg(not(target_os = "linux"))]
fn shortcut_still_held() -> bool {
    false
}
