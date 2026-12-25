use std::{
    thread::sleep,
    time::{Duration, Instant},
};
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{
        wl_registry::{self, WlRegistry},
        wl_seat::WlSeat,
    },
    Connection, Dispatch, Proxy, QueueHandle, WEnum,
};
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::ContentPurpose;
use wayland_protocols_misc::zwp_input_method_v2::client::{
    zwp_input_method_manager_v2::ZwpInputMethodManagerV2,
    zwp_input_method_v2::{Event, ZwpInputMethodV2},
};

const FIELD_WAIT: Duration = Duration::from_millis(150);
/// The protocol allows 4,000 bytes in one message.
const PART_BYTES: usize = 3_900;

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Sent,
    /// Nothing was sent, so another method can be used safely.
    NotSent(&'static str),
}

#[derive(Default)]
struct Field {
    pending_active: bool,
    active: bool,
    unavailable: bool,
    purpose: Option<ContentPurpose>,
    serial: u32,
}

impl Dispatch<WlRegistry, GlobalListContents> for Field {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Field: ignore WlSeat);
delegate_noop!(Field: ZwpInputMethodManagerV2);

impl Dispatch<ZwpInputMethodV2, ()> for Field {
    fn event(
        field: &mut Self,
        _: &ZwpInputMethodV2,
        event: Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            Event::Activate => {
                field.pending_active = true;
                field.purpose = None;
            }
            Event::Deactivate => field.pending_active = false,
            Event::ContentType {
                purpose: WEnum::Value(purpose),
                ..
            } => field.purpose = Some(purpose),
            Event::Done => {
                field.active = field.pending_active;
                field.serial = field.serial.wrapping_add(1);
            }
            Event::Unavailable => field.unavailable = true,
            // the text around the cursor also arrives here and is ignored on purpose
            _ => {}
        }
    }
}

fn parts(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let (part, remaining) = rest.split_at(rest.floor_char_boundary(PART_BYTES));
        parts.push(part);
        rest = remaining;
    }
    parts
}

fn refusal(purpose: Option<ContentPurpose>, text: &str) -> Result<Option<&'static str>, String> {
    match purpose {
        Some(ContentPurpose::Password | ContentPurpose::Pin) => Err(
            "The focused field is for a password, so nothing was inserted. Copy the text from History."
                .into(),
        ),
        // shells run a raw line break, and only a paste can mark it as text
        Some(ContentPurpose::Terminal) if text.contains(['\r', '\n']) => {
            Ok(Some("line breaks in a terminal"))
        }
        _ => Ok(None),
    }
}

/// Hand text to the focused field through the compositor, with no keys or clipboard.
pub fn insert(text: &str) -> Result<Outcome, String> {
    let Ok(connection) = Connection::connect_to_env() else {
        return Ok(Outcome::NotSent("no Wayland session"));
    };
    let Ok((globals, mut queue)) = registry_queue_init::<Field>(&connection) else {
        return Ok(Outcome::NotSent("the compositor did not answer"));
    };
    let handle = queue.handle();
    let (Ok(seat), Ok(manager)) = (
        globals.bind::<WlSeat, _, _>(&handle, 1..=1, ()),
        globals.bind::<ZwpInputMethodManagerV2, _, _>(&handle, 1..=1, ()),
    ) else {
        return Ok(Outcome::NotSent(
            "the compositor has no input method support",
        ));
    };
    let method = manager.get_input_method(&seat, &handle, ());
    let mut field = Field::default();
    let result = send(&mut queue, &method, &mut field, text);
    if method.is_alive() {
        method.destroy();
    }
    let _ = queue.roundtrip(&mut field);
    result
}

fn send(
    queue: &mut wayland_client::EventQueue<Field>,
    method: &ZwpInputMethodV2,
    field: &mut Field,
    text: &str,
) -> Result<Outcome, String> {
    let started = Instant::now();
    loop {
        if queue.roundtrip(field).is_err() {
            return Ok(Outcome::NotSent("the compositor closed the connection"));
        }
        if field.unavailable {
            return Ok(Outcome::NotSent("another input method is running"));
        }
        if field.active {
            break;
        }
        if started.elapsed() > FIELD_WAIT {
            return Ok(Outcome::NotSent("no text field that supports it"));
        }
        sleep(Duration::from_millis(5));
    }
    if let Some(reason) = refusal(field.purpose, text)? {
        return Ok(Outcome::NotSent(reason));
    }
    // from here on an error must not fall back, or the text could arrive twice
    for part in parts(text) {
        if !field.active || field.unavailable {
            return Err("The text field lost focus before all the text was inserted".into());
        }
        method.commit_string(part.to_string());
        method.commit(field.serial);
        queue
            .roundtrip(field)
            .map_err(|error| format!("The compositor stopped answering: {error}"))?;
    }
    Ok(Outcome::Sent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_is_cut_between_characters_and_stays_whole() {
        let text = "Seán said it’s grand 👍 ".repeat(500);
        let parts = parts(&text);
        assert!(parts.len() > 1);
        assert!(parts.iter().all(|part| part.len() <= PART_BYTES));
        assert_eq!(parts.concat(), text);
    }

    #[test]
    fn passwords_get_nothing_and_terminals_never_get_raw_line_breaks() {
        assert!(refusal(Some(ContentPurpose::Password), "hi").is_err());
        assert!(refusal(Some(ContentPurpose::Pin), "hi").is_err());
        assert!(refusal(Some(ContentPurpose::Terminal), "one\ntwo")
            .unwrap()
            .is_some());
        assert_eq!(refusal(Some(ContentPurpose::Terminal), "one two"), Ok(None));
        assert_eq!(refusal(Some(ContentPurpose::Normal), "one\ntwo"), Ok(None));
    }
}
