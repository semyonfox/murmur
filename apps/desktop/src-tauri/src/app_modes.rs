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
    /// Send cleanup a little of the text around the cursor in this app.
    #[serde(default)]
    pub read_nearby: bool,
}

/// Returns whether cleanup may use the text around the cursor.
fn apply(settings: &mut AppSettings, focused: &str) -> bool {
    let mode = settings
        .app_modes
        .iter()
        .find(|mode| mode.app.eq_ignore_ascii_case(focused))
        .cloned();
    match mode {
        Some(AppMode {
            formality: Some(formality),
            read_nearby,
            ..
        }) => {
            settings.post_process_formality = formality;
            read_nearby && settings.post_process_enabled
        }
        Some(_) => {
            settings.post_process_enabled = false;
            false
        }
        None => false,
    }
}

/// A mode only ever changes or skips cleanup. It never turns cleanup on, because
/// that could send text to a provider the user has switched off. Returns
/// the app whose text cleanup may use.
pub fn apply_to_focused_app(settings: &mut AppSettings) -> Option<String> {
    if !settings.post_process_enabled || settings.app_modes.is_empty() {
        return None;
    }
    #[cfg(target_os = "linux")]
    if let Some(window) = crate::hyprland_window::focused_window() {
        return apply(settings, &window.class).then_some(window.class);
    }
    None
}

pub fn any_reads_nearby(modes: &[AppMode]) -> bool {
    modes.iter().any(|mode| mode.read_nearby)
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

#[tauri::command]
#[specta::specta]
pub async fn preview_nearby_text(app_name: String) -> Result<String, String> {
    #[cfg(target_os = "linux")]
    return crate::nearby_text::preview(&app_name).await;
    #[cfg(not(target_os = "linux"))]
    Err(format!(
        "Murmur can't read text in {app_name} on this system."
    ))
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
                read_nearby: true,
            },
            AppMode {
                app: "kitty".into(),
                formality: None,
                read_nearby: true,
            },
        ];
        let used = |focused: &str| {
            let mut settings = saved.clone();
            let nearby = apply(&mut settings, focused);
            (
                nearby,
                settings.post_process_enabled,
                settings.post_process_formality,
            )
        };
        assert_eq!(used("Discord"), (true, true, 1));
        assert!(!used("kitty").0 && !used("kitty").1);
        assert_eq!(used("zen"), (false, true, saved.post_process_formality));

        saved.post_process_enabled = false;
        let mut settings = saved.clone();
        assert!(!apply(&mut settings, "discord"));
        assert!(!settings.post_process_enabled);
    }
}
