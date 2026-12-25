//! Reads a little text around the cursor through AT-SPI, the desktop's
//! accessibility service, so cleanup can spell names that are already on screen.
//! Nothing here is logged or stored.

use crate::hyprland_window::{focused_window, ActiveWindow};
use std::collections::HashMap;
use std::time::Duration;
use zbus::zvariant::{DynamicType, OwnedObjectPath, Type};
use zbus::Connection;

const CHARS_BEFORE: i32 = 400;
const CHARS_AFTER: i32 = 100;
const TIME_LIMIT: Duration = Duration::from_millis(600);

const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const TEXT: &str = "org.a11y.atspi.Text";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

// numbers from the AT-SPI specification
const STATE_EDITABLE: u32 = 7;
const STATE_FOCUSED: u32 = 12;
const ROLE_PASSWORD: u32 = 40;
const ROLE_TERMINAL: u32 = 60;
const MATCH_ALL: i32 = 1;
const SORT_CANONICAL: u32 = 1;

type Object = (String, OwnedObjectPath);
type MatchRule<'a> = (
    &'a [i32],
    i32,
    HashMap<&'a str, &'a str>,
    i32,
    &'a [i32],
    i32,
    &'a [&'a str],
    i32,
    bool,
);

struct Desktop(Connection);

impl Desktop {
    async fn connect() -> zbus::Result<Self> {
        let session = Connection::session().await?;
        let address: String = session
            .call_method(
                Some("org.a11y.Bus"),
                "/org/a11y/bus",
                Some("org.a11y.Bus"),
                "GetAddress",
                &(),
            )
            .await?
            .body()
            .deserialize()?;
        let accessibility = zbus::connection::Builder::address(address.as_str())?
            .build()
            .await?;
        Ok(Self(accessibility))
    }

    async fn call<B, R>(
        &self,
        on: &Object,
        interface: &str,
        method: &str,
        body: &B,
    ) -> zbus::Result<R>
    where
        B: serde::Serialize + DynamicType,
        R: serde::de::DeserializeOwned + Type,
    {
        self.0
            .call_method(Some(on.0.as_str()), &on.1, Some(interface), method, body)
            .await?
            .body()
            .deserialize()
    }

    /// The accessibility tree of the process that owns the focused window.
    async fn app(&self, pid: u32) -> zbus::Result<Option<Object>> {
        let root = object("org.a11y.atspi.Registry", "/org/a11y/atspi/accessible/root")?;
        let bus = object("org.freedesktop.DBus", "/org/freedesktop/DBus")?;
        let apps: Vec<Object> = self.call(&root, ACCESSIBLE, "GetChildren", &()).await?;
        for app in apps {
            let owner: zbus::Result<u32> = self
                .call(
                    &bus,
                    "org.freedesktop.DBus",
                    "GetConnectionUnixProcessID",
                    &(app.0.as_str(),),
                )
                .await;
            if owner.is_ok_and(|owner| owner == pid) {
                return Ok(Some(app));
            }
        }
        Ok(None)
    }

    async fn focused_field(&self, app: &Object) -> zbus::Result<Option<Object>> {
        let windows: Vec<Object> = self.call(app, ACCESSIBLE, "GetChildren", &()).await?;
        let focused = [1 << STATE_FOCUSED, 0];
        for window in windows {
            let rule: MatchRule = (
                &focused,
                MATCH_ALL,
                HashMap::new(),
                MATCH_ALL,
                &[],
                MATCH_ALL,
                &[],
                MATCH_ALL,
                false,
            );
            let found: zbus::Result<Vec<Object>> = self
                .call(
                    &window,
                    "org.a11y.atspi.Collection",
                    "GetMatches",
                    &(rule, SORT_CANONICAL, 0_i32, true),
                )
                .await;
            // a document around the field can count as focused too, so take the innermost
            if let Some(field) = found.ok().and_then(|mut found| found.pop()) {
                return Ok(Some(field));
            }
        }
        Ok(None)
    }

    async fn is_readable(&self, field: &Object) -> zbus::Result<bool> {
        let role: u32 = self.call(field, ACCESSIBLE, "GetRole", &()).await?;
        let states: Vec<u32> = self.call(field, ACCESSIBLE, "GetState", &()).await?;
        let attributes: HashMap<String, String> =
            self.call(field, ACCESSIBLE, "GetAttributes", &()).await?;
        let states = states.first().copied().unwrap_or(0);
        let has = |state: u32| states & (1 << state) != 0;
        let is_password = role == ROLE_PASSWORD
            || attributes
                .get("text-input-type")
                .is_some_and(|kind| kind.eq_ignore_ascii_case("password"));
        Ok(!is_password && role != ROLE_TERMINAL && has(STATE_EDITABLE) && has(STATE_FOCUSED))
    }

    async fn text_at_cursor(&self, field: &Object) -> zbus::Result<String> {
        let caret: zbus::zvariant::OwnedValue = self
            .call(field, PROPERTIES, "Get", &(TEXT, "CaretOffset"))
            .await?;
        let caret = i32::try_from(caret)?;
        let length: zbus::zvariant::OwnedValue = self
            .call(field, PROPERTIES, "Get", &(TEXT, "CharacterCount"))
            .await?;
        let length = i32::try_from(length)?;
        let caret = caret.clamp(0, length.max(0));
        let start = (caret - CHARS_BEFORE).max(0);
        let end = caret.saturating_add(CHARS_AFTER).min(length);
        self.call(field, TEXT, "GetText", &(start, end)).await
    }
}

fn object(name: &str, path: &str) -> zbus::Result<Object> {
    Ok((name.to_string(), OwnedObjectPath::try_from(path)?))
}

async fn read_window(window: &ActiveWindow) -> Result<String, String> {
    const NOT_SHARED: &str =
        "This app doesn't share its text. Restart it, then try again. Some apps never share it.";
    if window.is_terminal() {
        return Err("Murmur never reads text in terminals.".into());
    }
    let read = async {
        let desktop = Desktop::connect().await?;
        let Some(app) = desktop.app(window.pid).await? else {
            return Ok(Err(NOT_SHARED));
        };
        let Some(field) = desktop.focused_field(&app).await? else {
            return Ok(Err(
                "No text box is selected. Click into one, then try again.",
            ));
        };
        if !desktop.is_readable(&field).await? {
            return Ok(Err(
                "Murmur only reads ordinary text boxes you can type in, never password boxes.",
            ));
        }
        desktop.text_at_cursor(&field).await.map(Ok)
    };
    match tokio::time::timeout(TIME_LIMIT, read).await {
        // embedded pictures and links come back as this character
        Ok(Ok(Ok(text))) => Ok(text.replace('\u{FFFC}', " ").trim().to_string()),
        Ok(Ok(Err(reason))) => Err(reason.into()),
        Ok(Err(error)) => {
            log::debug!("Could not read nearby text: {error}");
            Err(NOT_SHARED.into())
        }
        Err(_) => Err("This app took too long to share its text. Try again.".into()),
    }
}

/// Text around the cursor for one dictation, as long as this app still has the focus.
pub async fn read(app: String) -> Option<String> {
    let window = tokio::task::spawn_blocking(focused_window).await.ok()??;
    if !window.class.eq_ignore_ascii_case(&app) {
        return None;
    }
    let start = std::time::Instant::now();
    let read = read_window(&window).await;
    match &read {
        Ok(text) => log::debug!(
            "Read {} nearby characters in {:?}",
            text.chars().count(),
            start.elapsed()
        ),
        Err(reason) => log::debug!("No nearby text after {:?}: {reason}", start.elapsed()),
    }
    read.ok().filter(|text| !text.is_empty())
}

/// Shows what would be sent for this app, without sending it anywhere.
pub async fn preview(app_name: &str) -> Result<String, String> {
    tokio::time::sleep(Duration::from_secs(4)).await;
    let window = tokio::task::spawn_blocking(focused_window)
        .await
        .ok()
        .flatten()
        .filter(|window| window.class.eq_ignore_ascii_case(app_name))
        .ok_or_else(|| format!("{app_name} wasn't in front. Choose Try it, then click into a text box there within 4 seconds."))?;
    read_window(&window).await
}

/// Apps keep their text to themselves until the desktop says something is
/// listening. This is the same switch a screen reader turns on.
pub async fn ask_apps_to_share() {
    let result = async {
        Connection::session()
            .await?
            .call_method(
                Some("org.a11y.Bus"),
                "/org/a11y/bus",
                Some(PROPERTIES),
                "Set",
                &(
                    "org.a11y.Status",
                    "IsEnabled",
                    zbus::zvariant::Value::from(true),
                ),
            )
            .await
    }
    .await;
    if let Err(error) = result {
        log::warn!("Could not turn on the desktop's accessibility service: {error}");
    }
}
