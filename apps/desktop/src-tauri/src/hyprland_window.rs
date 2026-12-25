use serde::Deserialize;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Window classes of terminals that paste with Ctrl+Shift+V by default.
/// xterm is left out because it does not.
const TERMINAL_CLASSES: &[&str] = &[
    "alacritty",
    "com.gexperts.tilix",
    "com.mitchellh.ghostty",
    "com.raphaelamorim.rio",
    "dev.warp.warp",
    "foot",
    "footclient",
    "gnome-terminal-server",
    "kgx",
    "kitty",
    "konsole",
    "org.gnome.console",
    "org.gnome.ptyxis",
    "org.gnome.terminal",
    "org.kde.konsole",
    "org.wezfurlong.wezterm",
    "terminator",
    "xfce4-terminal",
];

static MAIN_WINDOW_HANDLED: AtomicBool = AtomicBool::new(false);

#[derive(Deserialize)]
struct Client {
    pid: u32,
    class: String,
    floating: bool,
}

#[derive(Deserialize)]
pub struct ActiveWindow {
    address: String,
    #[serde(default)]
    pub pid: u32,
    pub class: String,
    #[serde(rename = "initialClass")]
    initial_class: String,
}

impl ActiveWindow {
    // some terminals let a launcher rename the class, so the first one counts too
    pub fn is_terminal(&self) -> bool {
        TERMINAL_CLASSES.iter().any(|known| {
            self.class.eq_ignore_ascii_case(known) || self.initial_class.eq_ignore_ascii_case(known)
        })
    }
}

/// None when the focused window is unknown, including on other compositors.
pub fn focused_window() -> Option<ActiveWindow> {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let output = Command::new("hyprctl")
        .args(["-j", "activewindow"])
        .output();
    match output {
        Ok(output) if output.status.success() => serde_json::from_slice(&output.stdout).ok(),
        _ => {
            log::warn!("Could not read the focused window from Hyprland");
            None
        }
    }
}

/// The focused window's address if it is a terminal.
pub fn focused_terminal() -> Option<String> {
    focused_window()
        .filter(ActiveWindow::is_terminal)
        .map(|window| window.address)
}

pub fn open_apps() -> Option<Vec<String>> {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let mut apps: Vec<String> = clients()?
        .into_iter()
        .filter(|client| client.pid != std::process::id() && !client.class.is_empty())
        .map(|client| client.class)
        .collect();
    apps.sort_by_key(|app| app.to_lowercase());
    apps.dedup();
    Some(apps)
}

pub fn float_main_window() {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none()
        || std::env::var_os("WAYLAND_DISPLAY").is_none()
        || MAIN_WINDOW_HANDLED.swap(true, Ordering::Relaxed)
    {
        return;
    }

    std::thread::spawn(|| {
        for _ in 0..20 {
            if let Some(client) = main_client() {
                if !client.floating && !set_compact_floating_window() {
                    log::warn!("Could not make the main window float on Hyprland");
                }
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        log::warn!("Could not locate the main window in Hyprland clients");
    });
}

fn clients() -> Option<Vec<Client>> {
    let output = Command::new("hyprctl")
        .args(["-j", "clients"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }

    serde_json::from_slice(&output.stdout).ok()
}

fn main_client() -> Option<Client> {
    clients()?.into_iter().find(|client| {
        client.pid == std::process::id() && client.class.eq_ignore_ascii_case("murmur")
    })
}

fn set_compact_floating_window() -> bool {
    let selector = format!("pid:{}", std::process::id());
    // Hyprland 0.55 switched dispatchers from hyprlang to Lua.
    let lua = format!(
        "hl.dispatch(hl.dsp.window.float({{ action = \"set\", window = \"{selector}\" }})); \
         hl.dispatch(hl.dsp.window.resize({{ x = 680, y = 570, relative = false, window = \"{selector}\" }})); \
         hl.dispatch(hl.dsp.window.center({{ window = \"{selector}\" }}))"
    );
    if dispatch(&["eval", &lua]) {
        return true;
    }

    dispatch(&["dispatch", "setfloating", &selector])
        && dispatch(&[
            "dispatch",
            "resizewindowpixel",
            &format!("exact 680 570,{selector}"),
        ])
}

fn dispatch(args: &[&str]) -> bool {
    Command::new("hyprctl")
        .args(args)
        .output()
        .is_ok_and(|output| output.status.success())
}

#[cfg(test)]
mod tests {
    use super::ActiveWindow;

    fn is_terminal(json: &str) -> bool {
        serde_json::from_str::<ActiveWindow>(json).is_ok_and(|window| window.is_terminal())
    }

    #[test]
    fn recognises_terminals_from_hyprctl_output() {
        assert!(is_terminal(
            r#"{"address":"0x1","class":"kitty","initialClass":"kitty"}"#
        ));
        assert!(is_terminal(
            r#"{"address":"0x1","class":"scratchpad","initialClass":"com.mitchellh.ghostty"}"#
        ));
        assert!(!is_terminal(
            r#"{"address":"0x1","class":"zen","initialClass":"zen"}"#
        ));
        assert!(!is_terminal("{}"));
    }
}
