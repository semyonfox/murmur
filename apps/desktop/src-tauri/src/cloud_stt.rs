use std::fmt;
use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Result};
use reqwest::header::{CONTENT_LENGTH, CONTENT_TYPE};
use reqwest::{StatusCode, Url};
use serde::Deserialize;

const MAX_AUDIO_BYTES: usize = 25_000_000;
const MAX_RESPONSE_BYTES: usize = 1_048_576;
static NEXT_BOUNDARY: AtomicU64 = AtomicU64::new(0);

#[derive(Deserialize)]
struct TranscriptionResponse {
    text: String,
}

/// The server could not be reached or did not answer in time. A caller holding
/// more audio for the same server should not send it and wait all over again.
#[derive(Debug)]
pub struct Unreachable;

impl fmt::Display for Unreachable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("speech server unreachable")
    }
}

impl std::error::Error for Unreachable {}

pub fn is_unreachable(error: &anyhow::Error) -> bool {
    error.downcast_ref::<Unreachable>().is_some()
}

/// Hosted servers answer a few seconds of speech in a second or two, so a short
/// take should not sit on "Transcribing" for minutes when one stalls.
fn request_timeout(audio: Duration) -> Duration {
    (Duration::from_secs(15) + audio).clamp(Duration::from_secs(20), Duration::from_secs(120))
}

pub async fn transcribe_samples(
    base_url: &str,
    model: &str,
    api_key: &str,
    samples: &[f32],
    language: Option<&str>,
) -> Result<String> {
    const WAV_HEADER_BYTES: usize = 44;
    const MAX_SAMPLES: usize = (MAX_AUDIO_BYTES - WAV_HEADER_BYTES) / 2;
    const CHUNK_SAMPLES: usize = 16_000 * 120;
    const CUT_SEARCH_SAMPLES: usize = 16_000 * 10;

    if samples.len() <= MAX_SAMPLES {
        return transcribe_wav(base_url, model, api_key, encode_wav(samples)?, language).await;
    }

    let mut text = String::new();
    let mut remaining = samples;
    while !remaining.is_empty() {
        let end = if remaining.len() > CHUNK_SAMPLES {
            crate::audio_toolkit::quietest_cut(&remaining[..CHUNK_SAMPLES], CUT_SEARCH_SAMPLES)
        } else {
            remaining.len()
        };
        let (part, rest) = remaining.split_at(end);
        remaining = rest;
        let part =
            transcribe_wav_piece(base_url, model, api_key, encode_wav(part)?, language).await?;
        if !part.trim().is_empty() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&part);
        }
    }
    if text.is_empty() {
        return Err(anyhow!(
            "The speech server heard no words. Check your microphone, then try again."
        ));
    }
    Ok(text)
}

/// Transcribe WAV audio through an OpenAI-compatible audio transcription endpoint.
///
/// `base_url` may be a `/v1` API base or the full `/audio/transcriptions` URL.
/// An empty `api_key` is allowed for a local server that does not need auth.
/// Remote endpoints require HTTPS because this request may contain private audio
/// and an API key. The caller chooses this provider explicitly; no fallback runs.
pub async fn transcribe_wav(
    base_url: &str,
    model: &str,
    api_key: &str,
    wav: Vec<u8>,
    language: Option<&str>,
) -> Result<String> {
    let text = transcribe_wav_piece(base_url, model, api_key, wav, language).await?;
    if text.trim().is_empty() {
        return Err(anyhow!(
            "The speech server heard no words. Check your microphone, then try again."
        ));
    }
    Ok(text)
}

/// Like [`transcribe_wav`], but an empty transcript is a valid answer: one piece
/// of a longer take can hold a cough or a breath and no words.
pub async fn transcribe_wav_piece(
    base_url: &str,
    model: &str,
    api_key: &str,
    wav: Vec<u8>,
    language: Option<&str>,
) -> Result<String> {
    let url = transcription_url(base_url)?;
    let model = validate_field("model", model, 256)?;
    let language = language
        .map(|value| validate_field("language", value, 64))
        .transpose()?;
    let api_key = api_key.trim();
    if api_key.chars().any(char::is_control) {
        return Err(anyhow!("The speech API key has characters that can't be sent. Copy it again and save it in Settings."));
    }
    let audio = validate_wav(&wav)?;

    let boundary = new_boundary(&wav);
    let body = multipart_body(&boundary, model, language, &wav);
    let client = crate::http_client::client()
        .map_err(|_| anyhow!("Could not create the speech HTTP client"))?;

    let mut request = client
        .post(url)
        .timeout(request_timeout(audio))
        .header(
            CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body);
    if !api_key.is_empty() {
        request = request.bearer_auth(api_key);
    }

    let mut response = request.send().await.map_err(request_error)?;
    if !response.status().is_success() {
        return Err(status_error(response.status()));
    }

    if response
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<usize>().ok())
        .is_some_and(|length| length > MAX_RESPONSE_BYTES)
    {
        return Err(anyhow!(
            "The speech server sent back far too much data. Check the server address in Settings."
        ));
    }

    let mut response_bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(request_error)? {
        if chunk.len() > MAX_RESPONSE_BYTES.saturating_sub(response_bytes.len()) {
            return Err(anyhow!("The speech server sent back far too much data. Check the server address in Settings."));
        }
        response_bytes.extend_from_slice(&chunk);
    }

    let parsed: TranscriptionResponse = serde_json::from_slice(&response_bytes)
        .map_err(|_| anyhow!("The speech server's reply wasn't a transcript. Check the server address and model in Settings."))?;
    Ok(parsed.text)
}

/// The key saved for this endpoint, or the one from the environment, or none
/// for a local server that needs no key.
pub async fn stored_api_key(base_url: &str) -> String {
    let url = base_url.to_owned();
    let stored = tauri::async_runtime::spawn_blocking(move || crate::secrets::get_stt_key(&url))
        .await
        .ok()
        .and_then(Result::ok)
        .flatten()
        .filter(|key| !key.trim().is_empty());
    if stored.is_none() {
        log::debug!("No stored STT key; checking the environment key");
    }
    stored
        .or_else(|| crate::secrets::stt_env_key(base_url))
        .unwrap_or_default()
}

/// 16 kHz mono samples as the 16 bit WAV these endpoints accept.
pub fn encode_wav(samples: &[f32]) -> Result<Vec<u8>> {
    let mut cursor = Cursor::new(Vec::with_capacity(44 + samples.len() * 2));
    let mut writer = hound::WavWriter::new(
        &mut cursor,
        hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )?;
    for sample in samples {
        writer.write_sample((sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)?;
    }
    writer.finalize()?;
    Ok(cursor.into_inner())
}

pub(crate) fn transcription_url(base_url: &str) -> Result<Url> {
    let mut url = Url::parse(base_url.trim()).map_err(|_| {
        anyhow!("That speech server address isn't valid. Enter one like https://example.com/v1.")
    })?;
    if url.host().is_none() || !matches!(url.scheme(), "http" | "https") {
        return Err(anyhow!(
            "The speech server address must start with https:// or http://."
        ));
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(anyhow!(
            "Speech server URL cannot contain credentials, query parameters, or a fragment"
        ));
    }
    if url.scheme() == "http" && !crate::http_client::is_loopback(&url) {
        return Err(anyhow!(
            "Speech servers on other machines need an address that starts with https://."
        ));
    }

    let path = url.path().trim_end_matches('/');
    let path = if path.ends_with("/audio/transcriptions") {
        path.to_owned()
    } else if path.ends_with("/v1") {
        format!("{path}/audio/transcriptions")
    } else if path.is_empty() {
        "/v1/audio/transcriptions".to_owned()
    } else {
        return Err(anyhow!(
            "Speech server URL must end in /v1 or /audio/transcriptions"
        ));
    };
    url.set_path(&path);
    Ok(url)
}

fn validate_field<'a>(name: &str, value: &'a str, max_len: usize) -> Result<&'a str> {
    let value = value.trim();
    if value.is_empty() || value.len() > max_len || value.chars().any(char::is_control) {
        return Err(anyhow!("Invalid {name} for speech transcription"));
    }
    Ok(value)
}

/// Checks the upload and returns how much audio it holds.
fn validate_wav(wav: &[u8]) -> Result<Duration> {
    if wav.len() > MAX_AUDIO_BYTES {
        return Err(anyhow!("This recording is too large for the speech server. Use a model on this computer, or make a shorter recording."));
    }
    let reader = hound::WavReader::new(Cursor::new(wav)).map_err(|_| {
        anyhow!("The recording file is damaged and can't be read. Dictate it again.")
    })?;
    if reader.duration() == 0 {
        return Err(anyhow!(
            "The recording is empty. Check your microphone in Settings, then try again."
        ));
    }
    Ok(Duration::from_secs_f64(
        f64::from(reader.duration()) / f64::from(reader.spec().sample_rate.max(1)),
    ))
}

fn new_boundary(wav: &[u8]) -> String {
    let sequence = NEXT_BOUNDARY.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut suffix = 0u64;
    loop {
        let boundary = format!("murmur-{nanos:x}-{sequence:x}-{suffix:x}");
        let marker = format!("\r\n--{boundary}");
        if !wav
            .windows(marker.len())
            .any(|window| window == marker.as_bytes())
        {
            return boundary;
        }
        suffix += 1;
    }
}

fn multipart_body(boundary: &str, model: &str, language: Option<&str>, wav: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(wav.len() + 512);
    append_field(&mut body, boundary, "model", model);
    if let Some(language) = language {
        append_field(&mut body, boundary, "language", language);
    }
    append_field(&mut body, boundary, "response_format", "json");
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"recording.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(wav);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

fn append_field(body: &mut Vec<u8>, boundary: &str, name: &str, value: &str) {
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        )
        .as_bytes(),
    );
}

fn request_error(error: reqwest::Error) -> anyhow::Error {
    if error.is_timeout() {
        anyhow::Error::new(Unreachable).context("The speech server took too long to answer. Try again, or use a model on this computer.")
    } else if error.is_connect() {
        anyhow::Error::new(Unreachable).context("Could not reach the speech server. Check your internet connection and the server address.")
    } else {
        anyhow!("The connection to the speech server broke. Check your internet connection, then try again.")
    }
}

fn status_error(status: StatusCode) -> anyhow::Error {
    match status.as_u16() {
        400 => anyhow!("The speech server refused the request (HTTP 400). Check the model name in Settings."),
        401 | 403 => anyhow!("The speech server refused your API key (HTTP {}). Check the key in Settings.",
            status.as_u16()
        ),
        // openrouter also sends this while some balance is left, because it holds
        // back the worst-case cost of the request before running it
        402 => anyhow!(
            "Your speech provider account is out of credit (HTTP 402). Add credit, or use another key."
        ),
        404 => anyhow!("The speech server doesn't have that address or model (HTTP 404). Check both in Settings."),
        413 => anyhow!("This recording is too large for the speech server (HTTP 413). Make a shorter one, or use a model on this computer."),
        429 => anyhow!("The speech server's usage limit is reached (HTTP 429). Wait a few minutes, or check your plan."),
        500..=599 => anyhow!("The speech server is having problems (HTTP {}). Try again in a few minutes.",
            status.as_u16()
        ),
        _ => anyhow!("The speech server refused the request (HTTP {}). Check the server address and model in Settings.",
            status.as_u16()
        ),
    }
}

#[cfg(test)]
mod tests;
