use super::HistoryManager;
use anyhow::Result;
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};

const RECENT_DICTATIONS: i64 = 500;
const TIMES_SEEN: usize = 2;
const MAX_SUGGESTIONS: usize = 5;

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split_whitespace()
        .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|word| !word.is_empty())
}

/// Names and terms only: ordinary words that cleanup reworded are not worth a dictionary entry.
fn looks_like_a_term(word: &str, starts_sentence: bool) -> bool {
    let first_is_upper = word.starts_with(char::is_uppercase);
    let later_is_upper = word.chars().skip(1).any(char::is_uppercase);
    let mixes_digits =
        word.contains(|c: char| c.is_ascii_digit()) && word.starts_with(char::is_alphabetic);
    word.chars().count() >= 3
        && word.chars().count() <= 50
        && word
            .chars()
            .all(|c| c.is_alphanumeric() || "-_.".contains(c))
        && (later_is_upper || mixes_digits || (first_is_upper && !starts_sentence))
}

impl HistoryManager {
    /// Terms that cleanup had to correct in more than one dictation, so speech
    /// recognition probably mishears them.
    pub fn suggest_words(&self, known: &[String]) -> Result<Vec<String>> {
        Self::suggest_words_with_conn(&self.get_connection()?, known)
    }

    pub(super) fn suggest_words_with_conn(
        conn: &Connection,
        known: &[String],
    ) -> Result<Vec<String>> {
        let known: HashSet<String> = known.iter().map(|word| word.to_lowercase()).collect();
        let mut statement = conn.prepare(
            "SELECT transcription_text, post_processed_text FROM transcription_history
             WHERE post_processed_text IS NOT NULL AND post_process_prompt IS NOT NULL
               AND title NOT LIKE 'Lecture · %' AND title NOT LIKE 'Import · %'
             ORDER BY timestamp DESC LIMIT ?1",
        )?;
        let rows = statement.query_map(params![RECENT_DICTATIONS], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;

        let mut seen: HashMap<String, usize> = HashMap::new();
        for row in rows {
            let (heard, corrected) = row?;
            let heard: HashSet<String> = words(&heard).map(str::to_lowercase).collect();
            let mut terms = HashSet::new();
            let mut starts_sentence = true;
            for token in corrected.split_whitespace() {
                for word in words(token) {
                    let lower = word.to_lowercase();
                    if looks_like_a_term(word, starts_sentence)
                        && !heard.contains(&lower)
                        && !known.contains(&lower)
                    {
                        terms.insert(word.to_string());
                    }
                }
                starts_sentence = token.ends_with(['.', '!', '?', ':']);
            }
            for term in terms {
                *seen.entry(term).or_default() += 1;
            }
        }

        let mut found: Vec<_> = seen
            .into_iter()
            .filter(|(_, count)| *count >= TIMES_SEEN)
            .collect();
        found.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Ok(found
            .into_iter()
            .take(MAX_SUGGESTIONS)
            .map(|(word, _)| word)
            .collect())
    }
}
