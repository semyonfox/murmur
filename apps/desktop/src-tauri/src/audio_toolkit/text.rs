use natural::phonetics::soundex;
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::HashMap;
use strsim::osa_distance;

fn build_match_key(word: &str) -> String {
    if word.is_ascii() {
        let mut key = String::with_capacity(word.len());
        for b in word.bytes() {
            if b.is_ascii_alphanumeric() {
                key.push(b.to_ascii_lowercase() as char);
            }
        }
        return key;
    }
    word.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

struct CustomWordMatchKey {
    word_index: usize,
    key: String,
}

struct FuzzyWordKey<'a> {
    order: usize,
    word_index: usize,
    key: &'a str,
    supports_soundex: bool,
}

struct CustomWordIndex<'a> {
    exact: HashMap<&'a str, usize>,
    exact_len_mask: u64,
    has_long_exact: bool,
    fuzzy_by_len: Vec<Vec<FuzzyWordKey<'a>>>,
    fuzzy_len_mask: u64,
    fuzzy_prefix_len_mask: u64,
}

impl<'a> CustomWordIndex<'a> {
    fn new(keys: &'a [CustomWordMatchKey]) -> Self {
        let mut exact = HashMap::with_capacity(keys.len());
        let mut exact_len_mask = 0u64;
        let mut has_long_exact = false;
        let mut max_fuzzy_len = 0usize;
        for k in keys {
            exact.entry(k.key.as_str()).or_insert(k.word_index);
            if k.key.len() < 64 {
                exact_len_mask |= 1u64 << k.key.len();
            } else {
                has_long_exact = true;
            }
            if k.key.len() <= 52 && is_supported_fuzzy_key(&k.key) {
                max_fuzzy_len = max_fuzzy_len.max(k.key.len());
            }
        }

        let mut fuzzy_by_len: Vec<Vec<FuzzyWordKey<'a>>> =
            (0..=max_fuzzy_len).map(|_| Vec::new()).collect();
        let mut fuzzy_len_mask = 0u64;
        let mut fuzzy_prefix_len_mask = 0u64;
        for (order, k) in keys.iter().enumerate() {
            let klen = k.key.len();
            if klen <= max_fuzzy_len && is_supported_fuzzy_key(&k.key) {
                fuzzy_by_len[klen].push(FuzzyWordKey {
                    order,
                    word_index: k.word_index,
                    key: k.key.as_str(),
                    supports_soundex: supports_soundex(&k.key),
                });
                for clen in klen.saturating_sub(2)..=(klen + 2).min(50) {
                    fuzzy_len_mask |= 1u64 << clen;
                }
                for clen in klen.saturating_sub(2)..klen.min(51) {
                    fuzzy_prefix_len_mask |= 1u64 << clen;
                }
            }
        }

        Self {
            exact,
            exact_len_mask,
            has_long_exact,
            fuzzy_by_len,
            fuzzy_len_mask,
            fuzzy_prefix_len_mask,
        }
    }

    #[inline]
    fn has_exact_len(&self, len: usize) -> bool {
        if len < 64 {
            (self.exact_len_mask & (1u64 << len)) != 0
        } else {
            self.has_long_exact
        }
    }

    #[inline]
    fn has_fuzzy_for_len(&self, len: usize) -> bool {
        len <= 50 && (self.fuzzy_len_mask & (1u64 << len)) != 0
    }

    #[inline]
    fn has_prefix_fuzzy_for_len(&self, len: usize) -> bool {
        len <= 50 && (self.fuzzy_prefix_len_mask & (1u64 << len)) != 0
    }
}

fn build_custom_word_match_keys(word: &str, word_index: usize) -> Vec<CustomWordMatchKey> {
    let primary_key = build_match_key(word);
    let mut keys = Vec::with_capacity(2);

    // Exact matching works for Unicode names and terms. Fuzzy matching remains
    // ASCII-only below because Soundex is not suitable for CJK scripts.
    if !primary_key.is_empty() {
        keys.push(CustomWordMatchKey {
            word_index,
            key: primary_key.clone(),
        });
    }

    if word.contains('&') {
        let expanded_key = build_match_key(&word.replace('&', " and "));
        if !expanded_key.is_empty() && expanded_key != primary_key {
            keys.push(CustomWordMatchKey {
                word_index,
                key: expanded_key,
            });
        }
    }

    keys
}

fn is_supported_fuzzy_key(key: &str) -> bool {
    !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn supports_soundex(key: &str) -> bool {
    !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphabetic())
}

/// Finds the best matching custom word for a candidate string
///
/// Uses Levenshtein distance and Soundex phonetic matching to find
/// the best match above the given threshold.
///
/// # Arguments
/// * `candidate` - The cleaned/lowercased candidate string to match
/// * `custom_words` - Original custom words (for returning the replacement)
/// * `index` - Indexed normalized custom-word keys for comparison
/// * `threshold` - Maximum similarity score to accept
///
/// # Returns
/// The best matching custom word and its score, if any match was found
fn find_best_match<'a>(
    candidate: &str,
    custom_words: &'a [String],
    index: &CustomWordIndex<'_>,
    threshold: f64,
    exact_or_letter_expansion: bool,
    ends_in_initial: bool,
) -> Option<(&'a String, f64)> {
    if candidate.is_empty() || (candidate.len() > 50 && candidate.chars().count() > 50) {
        return None;
    }

    // Perform exact matching before applying the ASCII-only fuzzy guard. This
    // lets the fallback restore the capitalization of Unicode dictionary
    // entries without making approximate substitutions across scripts.
    if index.has_exact_len(candidate.len()) {
        if let Some(&word_index) = index.exact.get(candidate) {
            return Some((&custom_words[word_index], 0.0));
        }
    }

    // permit a short phonetic expansion of a spelled letter, as in Charge B
    if !is_supported_fuzzy_key(candidate)
        || (exact_or_letter_expansion && !ends_in_initial)
        || index.fuzzy_by_len.is_empty()
    {
        return None;
    }

    let candidate_len = candidate.len();
    let has_fuzzy = if exact_or_letter_expansion {
        index.has_prefix_fuzzy_for_len(candidate_len)
    } else {
        index.has_fuzzy_for_len(candidate_len)
    };
    if !has_fuzzy {
        return None;
    }
    let max_bucket = index.fuzzy_by_len.len() - 1;
    let (min_len, max_len_bound) = if exact_or_letter_expansion {
        (candidate_len + 1, (candidate_len + 2).min(max_bucket))
    } else {
        (
            candidate_len.saturating_sub(2),
            (candidate_len + 2).min(max_bucket),
        )
    };
    if min_len > max_len_bound {
        return None;
    }

    let candidate_soundex = supports_soundex(candidate);
    let mut best_match: Option<&String> = None;
    let mut best_score = f64::MAX;
    let mut best_order = usize::MAX;

    for key_len in min_len..=max_len_bound {
        let max_len = candidate_len.max(key_len);
        let len_diff = candidate_len.abs_diff(key_len);
        for entry in &index.fuzzy_by_len[key_len] {
            if exact_or_letter_expansion && !entry.key.starts_with(candidate) {
                continue;
            }
            let distance = osa_distance(candidate, entry.key);
            if distance > 2 {
                continue;
            }
            let levenshtein_score = distance as f64 / max_len as f64;

            // Soundex is an English/ASCII phonetic algorithm. Numeric terms can
            // still use edit distance, but must not receive a phonetic boost.
            let phonetic_match =
                candidate_soundex && entry.supports_soundex && soundex(candidate, entry.key);

            if !exact_or_letter_expansion
                && max_len < 7
                && distance > 1
                && !(phonetic_match
                    && candidate
                        .get(..3)
                        .is_some_and(|prefix| entry.key.starts_with(prefix))
                    && len_diff <= 1)
            {
                continue;
            }

            // Combine scores: favor phonetic matches, but also consider string similarity
            let combined_score = if phonetic_match {
                levenshtein_score * 0.3 // Give significant boost to phonetic matches
            } else {
                levenshtein_score
            };

            // Accept if the score is good enough (configurable threshold)
            if combined_score < threshold
                && (combined_score < best_score
                    || (combined_score == best_score && entry.order < best_order))
            {
                best_match = Some(&custom_words[entry.word_index]);
                best_score = combined_score;
                best_order = entry.order;
            }
        }
    }

    best_match.map(|m| (m, best_score))
}

/// Applies custom word corrections to transcribed text using fuzzy matching
///
/// This function corrects words in the input text by finding the best matches
/// from a list of custom words using a combination of:
/// - Levenshtein distance for string similarity
/// - Soundex phonetic matching for pronunciation similarity
/// - N-gram matching for multi-word speech artifacts (e.g., "Charge B" -> "ChargeBee")
///
/// # Arguments
/// * `text` - The input text to correct
/// * `custom_words` - List of custom words to match against
/// * `threshold` - Maximum similarity score to accept (0.0 = exact match, 1.0 = any match)
///
/// # Returns
/// The corrected text with custom words applied
pub fn apply_custom_words(text: &str, custom_words: &[String], threshold: f64) -> String {
    if custom_words.is_empty() {
        return text.to_string();
    }

    // Pre-compute normalized comparison keys to avoid repeated allocations.
    let custom_word_match_keys: Vec<CustomWordMatchKey> = custom_words
        .iter()
        .enumerate()
        .flat_map(|(index, word)| build_custom_word_match_keys(word, index))
        .collect();
    let index = CustomWordIndex::new(&custom_word_match_keys);

    let words: Vec<&str> = text.split_whitespace().collect();
    let word_keys: Vec<String> = words.iter().map(|w| build_match_key(w)).collect();
    let has_trailing_punct: Vec<bool> = words
        .iter()
        .map(|w| !extract_punctuation(w).1.is_empty())
        .collect();
    let is_initial: Vec<bool> = word_keys
        .iter()
        .map(|key| key.len() == 1 && supports_soundex(key))
        .collect();

    let mut output = String::with_capacity(text.len());
    let mut ngram_buf = String::with_capacity(64);
    let mut i = 0;

    while i < words.len() {
        let mut best_match: Option<(usize, &String, f64)> = None;

        // Do not consume across a punctuation boundary. In
        // "Charge B, che", the comma closes the candidate at "B,".
        let mut max_n = 1;
        while max_n < 4 && i + max_n < words.len() && !has_trailing_punct[i + max_n - 1] {
            max_n += 1;
        }

        // Consider short n-grams and choose the closest match. A
        // longest-first match can consume a following ordinary word when both
        // candidates happen to share a Soundex code (for example,
        // "Charge B, che" matching "ChargeBee").
        for n in (1..=max_n).rev() {
            let ends_in_initial = is_initial[i + n - 1];
            let candidate: &str = if n == 1 {
                let single = &word_keys[i];
                let clen = single.len();
                if clen == 0 || (!index.has_exact_len(clen) && !index.has_fuzzy_for_len(clen)) {
                    continue;
                }
                single.as_str()
            } else {
                let ngram_len: usize = word_keys[i..i + n].iter().map(String::len).sum();
                if ngram_len == 0
                    || (!index.has_exact_len(ngram_len)
                        && !(ends_in_initial && index.has_prefix_fuzzy_for_len(ngram_len)))
                {
                    continue;
                }
                ngram_buf.clear();
                for key in &word_keys[i..i + n] {
                    ngram_buf.push_str(key);
                }
                ngram_buf.as_str()
            };

            if let Some((replacement, score)) = find_best_match(
                candidate,
                custom_words,
                &index,
                threshold,
                n > 1,
                ends_in_initial,
            ) {
                let is_better = best_match
                    .as_ref()
                    .is_none_or(|(_, _, best_score)| score < *best_score);
                if is_better {
                    best_match = Some((n, replacement, score));
                    if score == 0.0 {
                        break;
                    }
                }
            }
        }

        if !output.is_empty() {
            output.push(' ');
        }
        if let Some((n, replacement, _)) = best_match {
            let ngram_words = &words[i..i + n];
            // Extract punctuation from first and last words of the n-gram.
            let (prefix, _) = extract_punctuation(ngram_words[0]);
            let (_, suffix) = extract_punctuation(ngram_words[n - 1]);

            // Preserve case from first word.
            let corrected = preserve_case_pattern(ngram_words[0], replacement);

            output.push_str(prefix);
            output.push_str(&corrected);
            output.push_str(suffix);
            i += n;
        } else {
            output.push_str(words[i]);
            i += 1;
        }
    }

    output
}

/// Preserves the case pattern of the original word when applying a replacement
fn preserve_case_pattern(original: &str, replacement: &str) -> String {
    if original.chars().all(|c| c.is_uppercase()) {
        replacement.to_uppercase()
    } else if original.chars().next().is_some_and(|c| c.is_uppercase()) {
        let mut chars: Vec<char> = replacement.chars().collect();
        if let Some(first_char) = chars.get_mut(0) {
            *first_char = first_char.to_uppercase().next().unwrap_or(*first_char);
        }
        chars.into_iter().collect()
    } else {
        replacement.to_string()
    }
}

/// Extracts punctuation prefix and suffix from a word
fn extract_punctuation(word: &str) -> (&str, &str) {
    // String slices use byte offsets. Derive both boundaries from char_indices
    // so multibyte punctuation such as `。` and `「」` can never be split.
    let prefix_end = word
        .char_indices()
        .find(|(_, c)| c.is_alphanumeric())
        .map(|(index, _)| index)
        .unwrap_or(word.len());
    let suffix_start = word
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_alphanumeric())
        .map(|(index, c)| index + c.len_utf8())
        .unwrap_or(0);

    let prefix = if prefix_end > 0 {
        &word[..prefix_end]
    } else {
        ""
    };

    let suffix = if suffix_start < word.len() {
        &word[suffix_start..]
    } else {
        ""
    };

    (prefix, suffix)
}

/// Evidence for the language of the text being cleaned.
///
/// This intentionally describes the transcription output, not Handy's UI
/// language. Unknown output languages fail closed: built-in filler removal is
/// skipped rather than applying a language profile speculatively.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutputLanguageEvidence {
    UserSelected(String),
    ModelConstrained(String),
    /// The transcription model itself identified the language (audio-based
    /// LID, e.g. Whisper in auto mode).
    ModelDetected(String),
    /// Detected from the transcribed text with high confidence, constrained to
    /// the model's supported languages. Weakest accepted evidence.
    TextDetected(String),
    TranslatedToEnglish,
    Unknown,
}

impl OutputLanguageEvidence {
    fn language(&self) -> Option<&str> {
        match self {
            Self::UserSelected(language)
            | Self::ModelConstrained(language)
            | Self::ModelDetected(language)
            | Self::TextDetected(language) => Some(language),
            Self::TranslatedToEnglish => Some("en"),
            Self::Unknown => None,
        }
    }
}

/// Filler tokens that are not lexical words in any language Handy's models can
/// output, so removing them cannot corrupt text regardless of the (possibly
/// unknown) output language. Kept deliberately conservative: anything that is a
/// real word somewhere ("um" pt/de, "ha" es, "ah"/"eh" interjections, "mm"
/// millimetres) belongs in the language-gated lists instead.
const UNIVERSAL_FILLER_WORDS: &[&str] = &[
    "uh", "uhm", "umm", "uhh", "uhhh", "ehh", "ehm", "ahm", "hmm", "hm", "mmm", "хм", "ммм",
];

/// Filler words that are only safe to remove with evidence for the output
/// language, because the same token is a real word elsewhere (e.g. Portuguese
/// "um" = "a/an", German "um" = "at/around", Spanish "ha" = "has").
fn gated_filler_words_for_language(lang: &str) -> &'static [&'static str] {
    let base_lang = lang.split(&['-', '_'][..]).next().unwrap_or(lang);

    match base_lang {
        "en" => &["um", "ah", "eh"],
        "de" => &["äh", "ähm"],
        "fr" => &["euh"],
        _ => &[],
    }
}

static MULTI_SPACE_PATTERN: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s{2,}").unwrap());

fn compile_filler_group(words: &[&str], extra: &[&str]) -> Regex {
    let alts: Vec<String> = words
        .iter()
        .chain(extra.iter())
        .map(|w| regex::escape(w))
        .collect();
    Regex::new(&format!(r"(?i)\b(?:{})\b[,.]?", alts.join("|"))).unwrap()
}

static UNIVERSAL_FILLER_REGEX: Lazy<Regex> =
    Lazy::new(|| compile_filler_group(UNIVERSAL_FILLER_WORDS, &[]));
static EN_FILLER_REGEX: Lazy<Regex> = Lazy::new(|| {
    compile_filler_group(
        UNIVERSAL_FILLER_WORDS,
        gated_filler_words_for_language("en"),
    )
});
static DE_FILLER_REGEX: Lazy<Regex> = Lazy::new(|| {
    compile_filler_group(
        UNIVERSAL_FILLER_WORDS,
        gated_filler_words_for_language("de"),
    )
});
static FR_FILLER_REGEX: Lazy<Regex> = Lazy::new(|| {
    compile_filler_group(
        UNIVERSAL_FILLER_WORDS,
        gated_filler_words_for_language("fr"),
    )
});

fn builtin_filler_regex(language: &OutputLanguageEvidence) -> &'static Regex {
    let base_lang = language
        .language()
        .and_then(|lang| lang.split(&['-', '_'][..]).next());
    match base_lang {
        Some("en") => &EN_FILLER_REGEX,
        Some("de") => &DE_FILLER_REGEX,
        Some("fr") => &FR_FILLER_REGEX,
        _ => &UNIVERSAL_FILLER_REGEX,
    }
}

fn strip_filler_matches(text: &str, pattern: &Regex) -> String {
    let joins_compound = |character: char| matches!(character, '-' | '‐' | '‑' | '\'' | '’');
    let mut kept = String::with_capacity(text.len());
    let mut copied_up_to = 0;
    for matched in pattern.find_iter(text) {
        if text[..matched.start()]
            .chars()
            .next_back()
            .is_some_and(joins_compound)
            || text[matched.end()..]
                .chars()
                .next()
                .is_some_and(joins_compound)
        {
            continue;
        }
        kept.push_str(&text[copied_up_to..matched.start()]);
        copied_up_to = matched.end();
    }
    if copied_up_to == 0 {
        return text.to_string();
    }
    kept.push_str(&text[copied_up_to..]);
    kept
}

/// Removes filler words from transcription output when enabled.
///
/// Built-in removal is two-tiered: [`UNIVERSAL_FILLER_WORDS`] apply regardless
/// of language evidence, while [`gated_filler_words_for_language`] tokens are
/// only removed when the output language is known. A custom list is an
/// explicit user override and replaces both tiers without requiring language
/// evidence. `Some(empty vec)` disables removal, preserving the legacy
/// power-user setting. The master toggle takes precedence over both built-in
/// and custom lists.
///
/// # Arguments
/// * `text` - The raw transcription text to filter
/// * `language` - Evidence for the language of the transcription output
/// * `custom_filler_words` - Optional user-provided filler word list. `Some(vec)` overrides
///   language defaults; `Some(empty vec)` disables filtering; `None` uses language defaults.
/// * `enabled` - Whether filler-word removal is enabled
///
/// # Returns
/// The text with configured filler words removed
pub fn remove_filler_words(
    text: &str,
    language: &OutputLanguageEvidence,
    custom_filler_words: &Option<Vec<String>>,
    enabled: bool,
) -> String {
    if !enabled {
        return text.to_string();
    }

    if custom_filler_words.is_none() {
        return strip_filler_matches(text, builtin_filler_regex(language));
    }

    // Build filler patterns from custom list or the built-in tiers
    let patterns: Vec<Regex> = match custom_filler_words {
        Some(words) => words
            .iter()
            .filter_map(|word| Regex::new(&format!(r"(?i)\b{}\b[,.]?", regex::escape(word))).ok())
            .collect(),
        None => unreachable!(),
    };

    let mut filtered = text.to_string();
    for pattern in &patterns {
        filtered = strip_filler_matches(&filtered, pattern);
    }

    filtered
}

pub fn normalize_transcription_output(text: &str) -> String {
    MULTI_SPACE_PATTERN
        .replace_all(text.trim(), " ")
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exercise the complete cleanup sequence with an explicitly selected
    /// language. Individual tests below predate the split between filler
    /// removal and non-filler normalization.
    fn filter_transcription_output(
        text: &str,
        language: &str,
        custom_filler_words: &Option<Vec<String>>,
    ) -> String {
        let language = OutputLanguageEvidence::UserSelected(language.to_string());
        let filtered = remove_filler_words(text, &language, custom_filler_words, true);
        normalize_transcription_output(&filtered)
    }

    #[test]
    fn test_apply_custom_words_exact_match() {
        let text = "hello world";
        let custom_words = vec!["Hello".to_string(), "World".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "Hello World");
    }

    #[test]
    fn test_apply_custom_words_fuzzy_match() {
        let text = "helo wrold";
        let custom_words = vec!["hello".to_string(), "world".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "hello world");
    }

    #[test]
    fn test_preserve_case_pattern() {
        assert_eq!(preserve_case_pattern("HELLO", "world"), "WORLD");
        assert_eq!(preserve_case_pattern("Hello", "world"), "World");
        assert_eq!(preserve_case_pattern("hello", "WORLD"), "WORLD");
    }

    #[test]
    fn test_extract_punctuation() {
        assert_eq!(extract_punctuation("hello"), ("", ""));
        assert_eq!(extract_punctuation("!hello?"), ("!", "?"));
        assert_eq!(extract_punctuation("...hello..."), ("...", "..."));
    }

    #[test]
    fn test_extract_punctuation_uses_unicode_boundaries() {
        assert_eq!(extract_punctuation("你好。"), ("", "。"));
        assert_eq!(extract_punctuation("「你好」"), ("「", "」"));
        assert_eq!(extract_punctuation("你好！"), ("", "！"));
    }

    #[test]
    fn test_empty_custom_words() {
        let text = "hello world";
        let custom_words = vec![];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "hello world");
    }

    #[test]
    fn test_filter_filler_words() {
        let text = "So uhm I was thinking uh about this";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "So I was thinking about this");
    }

    #[test]
    fn test_filter_filler_words_case_insensitive() {
        let text = "UHM this is UH a test";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "this is a test");
    }

    #[test]
    fn test_filter_filler_words_with_punctuation() {
        let text = "Well, uhm, I think, uh. that's right";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "Well, I think, that's right");
    }

    #[test]
    fn test_filter_cleans_whitespace() {
        let text = "Hello    world   test";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "Hello world test");
    }

    #[test]
    fn test_filter_trims() {
        let text = "  Hello world  ";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "Hello world");
    }

    #[test]
    fn test_filter_combined() {
        let text = "  Uhm, so I was, uh, thinking about this  ";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "so I was, thinking about this");
    }

    #[test]
    fn test_filter_preserves_valid_text() {
        let text = "This is a completely normal sentence.";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "This is a completely normal sentence.");
    }

    #[test]
    fn cleanup_preserves_repetitions_names_and_compounds() {
        let text = "no no no near Ha Long Bay, uh-huh";
        assert_eq!(filter_transcription_output(text, "en", &None), text);
    }

    #[test]
    fn dictionary_preserves_ordinary_phrases() {
        let text = "ask Simon if he can see my own black box";
        let words = vec!["Semyon".into(), "BlackFox".into()];
        assert_eq!(apply_custom_words(text, &words, 0.5), text);
    }

    #[test]
    fn test_filter_english_removes_um() {
        let text = "um I think um this is good";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "I think this is good");
    }

    #[test]
    fn test_filter_portuguese_preserves_um() {
        // "um" means "a/an" in Portuguese
        let text = "um gato bonito";
        let result = filter_transcription_output(text, "pt", &None);
        assert_eq!(result, "um gato bonito");
    }

    #[test]
    fn test_filter_spanish_preserves_ha() {
        // "ha" means "has" in Spanish
        let text = "ha sido un buen día";
        let result = filter_transcription_output(text, "es", &None);
        assert_eq!(result, "ha sido un buen día");
    }

    #[test]
    fn test_filter_language_code_with_region() {
        // "pt-BR" should normalize to "pt"
        let text = "um gato bonito";
        let result = filter_transcription_output(text, "pt-BR", &None);
        assert_eq!(result, "um gato bonito");
    }

    #[test]
    fn test_filter_custom_filler_words_override() {
        let custom = Some(vec!["okay".to_string(), "right".to_string()]);
        let text = "okay so I think right this works";
        let result = filter_transcription_output(text, "en", &custom);
        assert_eq!(result, "so I think this works");
    }

    #[test]
    fn test_filter_custom_filler_words_empty_disables() {
        let custom = Some(vec![]);
        let text = "So uhm I was thinking uh about this";
        let result = filter_transcription_output(text, "en", &custom);
        // No filler words removed since custom list is empty
        assert_eq!(result, "So uhm I was thinking uh about this");
    }

    #[test]
    fn test_filter_unknown_language_still_removes_universal_fillers() {
        let text = "uh I think uhm this works";
        let result = filter_transcription_output(text, "xx", &None);
        assert_eq!(result, "I think this works");
    }

    #[test]
    fn test_filter_unknown_language_does_not_remove_um() {
        let text = "um I think this works";
        let result = filter_transcription_output(text, "xx", &None);
        assert_eq!(result, "um I think this works");
    }

    #[test]
    fn test_filter_unknown_evidence_removes_universal_keeps_gated() {
        let filtered = remove_filler_words(
            "uhh bueno hmm creo que um ha llegado",
            &OutputLanguageEvidence::Unknown,
            &None,
            true,
        );
        assert_eq!(
            normalize_transcription_output(&filtered),
            "bueno creo que um ha llegado"
        );

        let cyrillic = remove_filler_words(
            "хм я думаю ммм это работает",
            &OutputLanguageEvidence::Unknown,
            &None,
            true,
        );
        assert_eq!(
            normalize_transcription_output(&cyrillic),
            "я думаю это работает"
        );
    }

    #[test]
    fn test_filter_german_gated_fillers_require_evidence() {
        let text = "äh ich glaube ähm das passt";

        let unknown = remove_filler_words(text, &OutputLanguageEvidence::Unknown, &None, true);
        assert_eq!(normalize_transcription_output(&unknown), text);

        let result = filter_transcription_output(text, "de", &None);
        assert_eq!(result, "ich glaube das passt");
    }

    #[test]
    fn test_filter_preserves_millimetre_unit() {
        // "mm" was removed from the filler lists because it eats units.
        let text = "the screw is 5 mm long";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "the screw is 5 mm long");
    }

    #[test]
    fn test_filter_detected_evidence_unlocks_gated_fillers() {
        let model = remove_filler_words(
            "um I think this works",
            &OutputLanguageEvidence::ModelDetected("en".to_string()),
            &None,
            true,
        );
        assert_eq!(normalize_transcription_output(&model), "I think this works");

        let text = remove_filler_words(
            "euh je pense que ça marche",
            &OutputLanguageEvidence::TextDetected("fr".to_string()),
            &None,
            true,
        );
        assert_eq!(
            normalize_transcription_output(&text),
            "je pense que ça marche"
        );
    }

    #[test]
    fn test_filter_master_toggle_disables_custom_and_builtin_removal() {
        let text = "um customword I think";
        let language = OutputLanguageEvidence::UserSelected("en".to_string());
        let custom = Some(vec!["customword".to_string()]);

        let result = remove_filler_words(text, &language, &custom, false);

        assert_eq!(result, text);
    }

    #[test]
    fn test_filter_custom_words_apply_without_language_evidence() {
        let custom = Some(vec!["customword".to_string()]);
        let text = "customword should be removed but um should remain";

        let filtered = remove_filler_words(text, &OutputLanguageEvidence::Unknown, &custom, true);
        let result = normalize_transcription_output(&filtered);

        assert_eq!(result, "should be removed but um should remain");
    }

    #[test]
    fn test_apply_custom_words_ngram_two_words() {
        let text = "il cui nome è Charge B, che permette";
        let custom_words = vec!["ChargeBee".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert!(result.contains("ChargeBee,"), "unexpected result: {result}");
        assert!(!result.contains("Charge B"));
    }

    #[test]
    fn test_apply_custom_words_ngram_three_words() {
        let text = "use Chat G P T for this";
        let custom_words = vec!["ChatGPT".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert!(result.contains("ChatGPT"));
    }

    #[test]
    fn test_apply_custom_words_prefers_longer_ngram() {
        let text = "Open AI GPT model";
        let custom_words = vec!["OpenAI".to_string(), "GPT".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "OpenAI GPT model");
    }

    #[test]
    fn test_apply_custom_words_ngram_preserves_case() {
        let text = "CHARGE B is great";
        let custom_words = vec!["ChargeBee".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert!(result.contains("CHARGEBEE"));
    }

    #[test]
    fn test_apply_custom_words_ngram_with_spaces_in_custom() {
        // Custom word with space should also match against split words
        let text = "using Mac Book Pro";
        let custom_words = vec!["MacBook Pro".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "using MacBook Pro");
    }

    #[test]
    fn test_apply_custom_words_trailing_number_not_doubled() {
        // Verify that trailing non-alpha chars (like numbers) aren't double-counted
        // between build_ngram stripping them and extract_punctuation capturing them
        let text = "use GPT4 for this";
        let custom_words = vec!["GPT-4".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        // Should NOT produce "GPT-44" (double-counting the trailing 4)
        assert!(
            !result.contains("GPT-44"),
            "got double-counted result: {}",
            result
        );
    }

    #[test]
    fn test_apply_custom_words_matches_ampersand_word() {
        let text = "send it to RD for review";
        let custom_words = vec!["R&D".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.18);
        assert_eq!(result, "send it to R&D for review");
    }

    #[test]
    fn test_apply_custom_words_matches_spoken_ampersand_word() {
        let text = "send it to R and D for review";
        let custom_words = vec!["R&D".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.18);
        assert_eq!(result, "send it to R&D for review");
    }

    #[test]
    fn test_apply_custom_words_preserves_ampersand_word() {
        let text = "send it to R&D for review";
        let custom_words = vec!["R&D".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.18);
        assert_eq!(result, "send it to R&D for review");
    }

    #[test]
    fn test_apply_custom_words_handles_unicode_punctuation() {
        let text = "「Handee。」";
        let custom_words = vec!["Handy".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "「Handy。」");
    }

    #[test]
    fn test_apply_custom_words_skips_cjk_fuzzy_matching() {
        let text = "你好。";
        let custom_words = vec!["你号".to_string()];
        let result = apply_custom_words(text, &custom_words, 1.0);
        assert_eq!(result, text);
    }

    #[test]
    fn test_apply_custom_words_exactly_matches_unicode_terms() {
        let text = "「иван。」";
        let custom_words = vec!["Иван".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.18);
        assert_eq!(result, "「Иван。」");
    }

    #[test]
    fn test_apply_custom_words_skips_unicode_fuzzy_matching_for_ascii_candidate() {
        let text = "cafe";
        let custom_words = vec!["café".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, text);
    }
}
