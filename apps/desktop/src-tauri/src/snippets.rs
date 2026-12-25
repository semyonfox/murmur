use serde::{Deserialize, Serialize};
use specta::Type;

pub const MAX_SNIPPETS: usize = 200;
const MAX_TRIGGER_CHARS: usize = 60;
const MAX_TEXT_CHARS: usize = 5000;

/// Saved text that replaces a dictation made of the trigger and nothing else.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Type)]
pub struct Snippet {
    pub trigger: String,
    pub text: String,
}

/// Recognisers disagree on capitals, full stops and "email" or "e-mail".
fn spoken_form(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub fn find<'a>(snippets: &'a [Snippet], heard: &str) -> Option<&'a str> {
    let heard = spoken_form(heard);
    snippets
        .iter()
        .find(|snippet| !heard.is_empty() && spoken_form(&snippet.trigger) == heard)
        .map(|snippet| snippet.text.as_str())
}

pub fn check(snippets: &[Snippet]) -> Result<(), String> {
    if snippets.len() > MAX_SNIPPETS {
        return Err(format!(
            "You can save up to {MAX_SNIPPETS} snippets. Delete one, then try again."
        ));
    }
    let mut seen = std::collections::HashSet::new();
    for snippet in snippets {
        let spoken = spoken_form(&snippet.trigger);
        if spoken.is_empty() || snippet.trigger.chars().count() > MAX_TRIGGER_CHARS {
            return Err(format!(
                "Give the snippet words to say, up to {MAX_TRIGGER_CHARS} characters."
            ));
        }
        if snippet.text.trim().is_empty() || snippet.text.chars().count() > MAX_TEXT_CHARS {
            return Err(format!(
                "Give the snippet some text to insert, up to {MAX_TEXT_CHARS} characters."
            ));
        }
        if !seen.insert(spoken) {
            return Err(format!(
                "\"{}\" sounds the same as another snippet. Choose different words.",
                snippet.trigger
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snippet(trigger: &str) -> Snippet {
        Snippet {
            trigger: trigger.into(),
            text: "niamh@example.com".into(),
        }
    }

    #[test]
    fn only_a_dictation_that_is_just_the_trigger_is_replaced() {
        let saved = [snippet("my email")];
        assert_eq!(find(&saved, "My e-mail."), Some("niamh@example.com"));
        assert_eq!(find(&saved, "Send it to my email."), None);
        assert_eq!(find(&saved, "..."), None);
    }

    #[test]
    fn triggers_that_sound_the_same_are_refused() {
        assert!(check(&[snippet("my email"), snippet("my address")]).is_ok());
        assert!(check(&[snippet("my email"), snippet("My e-mail")]).is_err());
        assert!(check(&[snippet("?!")]).is_err());
    }
}
