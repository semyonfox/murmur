use serde::Serialize;
use specta::Type;
use tauri::AppHandle;

#[derive(Serialize, Type)]
pub struct UpdateSupport {
    /// Only an AppImage built with an update key can replace itself.
    pub available: bool,
    pub last_update_failed: bool,
}

#[tauri::command]
#[specta::specta]
pub fn get_update_support(app: AppHandle) -> UpdateSupport {
    #[cfg(target_os = "linux")]
    return UpdateSupport {
        available: crate::updates::is_available(),
        last_update_failed: crate::updates::last_update_failed(&app),
    };
    #[cfg(not(target_os = "linux"))]
    {
        let _ = app;
        UpdateSupport {
            available: false,
            last_update_failed: false,
        }
    }
}

/// The newer version, if there is one.
#[tauri::command]
#[specta::specta]
pub async fn check_for_update() -> Result<Option<String>, String> {
    #[cfg(target_os = "linux")]
    return crate::updates::check().await;
    #[cfg(not(target_os = "linux"))]
    Ok(None)
}

#[tauri::command]
#[specta::specta]
pub async fn install_update(app: AppHandle) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    return crate::updates::install(&app).await;
    #[cfg(not(target_os = "linux"))]
    {
        let _ = app;
        Ok(())
    }
}
