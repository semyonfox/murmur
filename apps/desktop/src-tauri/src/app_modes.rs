use crate::settings::AppSettings;
use serde::{Deserialize, Serialize};
use specta::Type;

const MAX_APP_MODES: usize = 100;

/// How cleanup behaves while one app has the focus.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Type)]
pub struct AppMode {
    /// The window class, such as "kitty".
    pub app: String,
    /// The tone from 1 to 5, or none to insert what was heard without AI cleanup.
    pub formality: Option<u8>,
}

fn apply(settings: &mut AppSettings, focused: &str) {
    let mode = settings
        .app_modes
        .iter()
        .find(|mode| mode.app.eq_ignore_ascii_case(focused));
    match mode.map(|mode| mode.formality) {
        Some(Some(formality)) => settings.post_process_formality = formality,
        Some(None) => settings.post_process_enabled = false,
        None => {}
    }
}

/// A mode only ever changes or skips cleanup. It never turns cleanup on, because
/// that could send text to a provider the user has switched off.
pub fn apply_to_focused_app(settings: &mut AppSettings) {
    if !settings.post_process_enabled || settings.app_modes.is_empty() {
        return;
    }
    #[cfg(target_os = "linux")]
    if let Some(window) = crate::hyprland_window::focused_window() {
        apply(settings, &window.class);
    }
}

pub fn check(modes: &[AppMode]) -> Result<(), String> {
    if modes.len() > MAX_APP_MODES {
        return Err(format!(
            "You can set up to {MAX_APP_MODES} apps. Remove one, then try again."
        ));
    }
    let mut seen = std::collections::HashSet::new();
    for mode in modes {
        if mode.app.trim().is_empty() || mode.formality.is_some_and(|f| !(1..=5).contains(&f)) {
            return Err("That app or tone isn't valid. Choose them from the lists.".into());
        }
        if !seen.insert(mode.app.to_lowercase()) {
            return Err(format!("{} is already in the list.", mode.app));
        }
    }
    Ok(())
}

/// Apps with an open window, or none where Murmur can't see which app is focused.
#[tauri::command]
#[specta::specta]
pub async fn list_open_apps() -> Option<Vec<String>> {
    #[cfg(target_os = "linux")]
    return tauri::async_runtime::spawn_blocking(crate::hyprland_window::open_apps)
        .await
        .ok()
        .flatten();
    #[cfg(not(target_os = "linux"))]
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_changes_or_skips_cleanup_but_never_turns_it_on() {
        let mut saved = crate::settings::get_default_settings();
        saved.post_process_enabled = true;
        saved.app_modes = vec![
            AppMode {
                app: "discord".into(),
                formality: Some(1),
            },
            AppMode {
                app: "kitty".into(),
                formality: None,
            },
        ];
        let used = |focused: &str| {
            let mut settings = saved.clone();
            apply(&mut settings, focused);
            (
                settings.post_process_enabled,
                settings.post_process_formality,
            )
        };
        assert_eq!(used("Discord"), (true, 1));
        assert!(!used("kitty").0);
        assert_eq!(used("zen"), (true, saved.post_process_formality));

        saved.post_process_enabled = false;
        let mut settings = saved.clone();
        apply(&mut settings, "discord");
        assert!(!settings.post_process_enabled);
    }
}
