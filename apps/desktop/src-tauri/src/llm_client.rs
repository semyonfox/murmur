use crate::settings::PostProcessProvider;
use log::{debug, warn};
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE, USER_AGENT};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

#[derive(Debug, Serialize)]
struct ChatMessage {
    role: String,
    content: String,
}

#[derive(Debug, Serialize)]
struct JsonSchema {
    name: String,
    strict: bool,
    schema: Value,
}

#[derive(Debug, Serialize)]
struct ResponseFormat {
    #[serde(rename = "type")]
    format_type: String,
    json_schema: JsonSchema,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum ReasoningOff {
    ReasoningEffort(&'static str),
    Reasoning(Value),
    Thinking(Value),
    EnableThinking(bool),
}

impl ReasoningOff {
    fn field(&self) -> &'static str {
        match self {
            Self::ReasoningEffort(_) => "reasoning_effort",
            Self::Reasoning(_) => "reasoning",
            Self::Thinking(_) => "thinking",
            Self::EnableThinking(_) => "enable_thinking",
        }
    }
}

fn is_siliconflow(provider: &PostProcessProvider) -> bool {
    provider.id == "siliconflow"
        || reqwest::Url::parse(&provider.base_url)
            .ok()
            .is_some_and(|url| {
                url.host_str().is_some_and(|host| {
                    host.eq_ignore_ascii_case("api.siliconflow.cn")
                        || host.eq_ignore_ascii_case("api.siliconflow.com")
                })
            })
}

fn require_non_thinking(provider: &PostProcessProvider, disable_reasoning: bool) -> bool {
    disable_reasoning && (is_siliconflow(provider) || provider.id == "openrouter")
}

/// Pick the reasoning-disable request fields an endpoint understands.
/// Unknown endpoints get the common OpenAI-style field; if they reject it,
/// the request is retried without it (see `send_chat_completion_with_schema`).
fn reasoning_disable_params(provider: &PostProcessProvider) -> ReasoningOff {
    let is_deepseek = reqwest::Url::parse(&provider.base_url)
        .is_ok_and(|url| url.host_str() == Some("api.deepseek.com"));
    if is_siliconflow(provider) {
        ReasoningOff::EnableThinking(false)
    } else if is_deepseek {
        ReasoningOff::Thinking(serde_json::json!({ "type": "disabled" }))
    } else if provider.id == "openrouter" {
        ReasoningOff::Reasoning(serde_json::json!({ "enabled": false }))
    } else {
        ReasoningOff::ReasoningEffort("none")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum OptionalField {
    Reasoning,
    Temperature,
    ResponseFormat,
    OutputCap,
}

type EndpointModel = (String, String, String);

static REJECTED_FIELDS: LazyLock<Mutex<HashMap<EndpointModel, HashSet<OptionalField>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn endpoint_key(provider: &PostProcessProvider, model: &str) -> EndpointModel {
    (
        provider.id.clone(),
        provider.base_url.trim_end_matches('/').to_string(),
        model.to_string(),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupFailure {
    Authentication,
    Credit,
    RateLimit,
    Server,
    InvalidOutput,
    Timeout,
    Reasoning,
    Configuration,
    CredentialStore,
}

impl std::fmt::Display for CleanupFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Authentication => "Cleanup authentication failed",
            Self::Credit => "Cleanup provider requires payment",
            Self::RateLimit => "Cleanup provider rate limit reached",
            Self::Server => "Cleanup provider unavailable",
            Self::InvalidOutput => "Cleanup returned invalid output or reached its output limit",
            Self::Timeout => "Cleanup provider timed out",
            Self::Reasoning => "Cleanup provider rejected disabling reasoning",
            Self::Configuration => "Cleanup request or configuration was rejected",
            Self::CredentialStore => "Cleanup could not access the system credential store",
        })
    }
}

impl CleanupFailure {
    fn http(status: reqwest::StatusCode) -> Self {
        match status.as_u16() {
            401 | 403 => Self::Authentication,
            402 => Self::Credit,
            408 | 504 => Self::Timeout,
            429 => Self::RateLimit,
            500..=599 => Self::Server,
            _ => Self::Configuration,
        }
    }

    fn transport(error: reqwest::Error, request_url: &str) -> Self {
        let kind = if error.is_timeout() {
            "timeout"
        } else if error.is_connect() {
            "connect"
        } else if error.is_body() {
            "body"
        } else if error.is_decode() {
            "decode"
        } else if error.is_request() {
            "request"
        } else {
            "other"
        };
        let fallback = reqwest::Url::parse(request_url).ok();
        let host = error
            .url()
            .or(fallback.as_ref())
            .and_then(reqwest::Url::host_str)
            .unwrap_or("<unknown>");
        warn!("Cleanup transport failure ({kind}) at {host}");

        if error.is_timeout() {
            Self::Timeout
        } else {
            Self::Server
        }
    }
}

#[derive(Debug)]
pub struct CleanupCompletion {
    pub text: Option<String>,
    pub structured: bool,
}

const MAX_RESPONSE_BYTES: usize = 1_048_576;
const MAX_SCHEMA_ERROR_BYTES: usize = 65_536;

async fn bounded_response(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, CleanupFailure> {
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(CleanupFailure::InvalidOutput);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| CleanupFailure::transport(error, response.url().as_str()))?
    {
        if chunk.len() > limit - bytes.len() {
            return Err(CleanupFailure::InvalidOutput);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn schema_rejection(
    body: &[u8],
    request: &ChatCompletionRequest,
    cap_already_swapped: bool,
) -> Option<OptionalField> {
    let body = String::from_utf8_lossy(body).to_ascii_lowercase();
    if ![
        "unsupported",
        "not supported",
        "unknown",
        "unrecognized",
        "not allowed",
        "does not support",
        "not permitted",
        "extra inputs",
        "unexpected",
        "must be",
        "only supports",
        "invalid parameter",
    ]
    .iter()
    .any(|marker| body.contains(marker))
    {
        return None;
    }

    let mentions = |field: &str| {
        body.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|word| word == field)
    };
    if request
        .reasoning
        .as_ref()
        .is_some_and(|value| mentions(value.field()))
    {
        Some(OptionalField::Reasoning)
    } else if request.temperature.is_some() && mentions("temperature") {
        Some(OptionalField::Temperature)
    } else if request.response_format.is_some()
        && (mentions("response_format") || mentions("json_schema"))
    {
        Some(OptionalField::ResponseFormat)
    } else if !cap_already_swapped && mentions(request.output_cap.field()) {
        Some(OptionalField::OutputCap)
    } else {
        None
    }
}

#[derive(Debug, Serialize)]
struct ChatCompletionRequest {
    model: String,
    messages: Vec<ChatMessage>,
    stream: bool,
    /// Cleanup should return the same text for the same dictation, and the
    /// model benchmark was run this way. Dropped when an endpoint rejects it.
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    response_format: Option<ResponseFormat>,
    #[serde(flatten)]
    reasoning: Option<ReasoningOff>,
    #[serde(flatten)]
    output_cap: OutputCap,
}

/// Upper bound on generated tokens. A provider that ignores the reasoning-off
/// flag once ran single cleanups to its 262k output limit, so every request
/// carries a cap. OpenAI's newer models reject `max_tokens` and want
/// `max_completion_tokens`; everyone else takes `max_tokens`.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum OutputCap {
    MaxTokens(u32),
    MaxCompletionTokens(u32),
}

impl OutputCap {
    fn for_provider(provider: &PostProcessProvider, content_chars: usize) -> Self {
        let cap = cleanup_output_cap(content_chars);
        if provider.id == "openai" {
            Self::MaxCompletionTokens(cap)
        } else {
            Self::MaxTokens(cap)
        }
    }

    fn field(self) -> &'static str {
        match self {
            Self::MaxTokens(_) => "max_tokens",
            Self::MaxCompletionTokens(_) => "max_completion_tokens",
        }
    }

    fn swap_fields(&mut self) {
        *self = match *self {
            Self::MaxTokens(cap) => Self::MaxCompletionTokens(cap),
            Self::MaxCompletionTokens(cap) => Self::MaxTokens(cap),
        };
    }
}

/// Cleanup returns about as much text as it was given. At roughly four
/// characters a token, three times the input plus a floor leaves room for the
/// JSON wrapper and a little leaked reasoning. Hitting the cap ends in
/// `finish_reason: length`, which is rejected and falls back to the raw
/// transcript.
fn cleanup_output_cap(content_chars: usize) -> u32 {
    let input_tokens = content_chars.div_ceil(4);
    input_tokens
        .saturating_mul(3)
        .saturating_add(512)
        .min(32_768) as u32
}

#[derive(Debug, Deserialize)]
struct ChatCompletionResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatMessageResponse,
    finish_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChatMessageResponse {
    content: Option<String>,
}

fn completion_content(
    completion: ChatCompletionResponse,
) -> Result<Option<String>, CleanupFailure> {
    let Some(choice) = completion.choices.into_iter().next() else {
        return Ok(None);
    };

    match choice.finish_reason.as_deref() {
        Some("length" | "content_filter") => Err(CleanupFailure::InvalidOutput),
        _ => Ok(choice.message.content),
    }
}

fn build_headers(provider: &PostProcessProvider, api_key: &str) -> Result<HeaderMap, String> {
    let mut headers = HeaderMap::new();

    // Common headers
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(USER_AGENT, HeaderValue::from_static("Murmur/0.1.0"));
    headers.insert("X-Title", HeaderValue::from_static("Murmur"));

    // Provider-specific auth headers
    if !api_key.is_empty() {
        if provider.id == "anthropic" {
            headers.insert(
                "x-api-key",
                HeaderValue::from_str(api_key)
                    .map_err(|e| format!("Invalid API key header value: {}", e))?,
            );
            headers.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
        } else {
            headers.insert(
                AUTHORIZATION,
                HeaderValue::from_str(&format!("Bearer {}", api_key))
                    .map_err(|e| format!("Invalid authorization header value: {}", e))?,
            );
        }
    }

    Ok(headers)
}

pub(crate) fn validate_provider_url(base_url: &str) -> Result<(), String> {
    parse_provider_url(base_url).map(|_| ())
}

pub(crate) fn parse_provider_url(base_url: &str) -> Result<reqwest::Url, String> {
    let url = reqwest::Url::parse(base_url.trim()).map_err(|_| {
        "That cleanup server address isn't valid. Enter one like https://example.com/v1."
            .to_string()
    })?;
    if !matches!(url.scheme(), "http" | "https")
        || (url.scheme() == "http" && !crate::http_client::is_loopback(&url))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(
            "Cleanup provider requires HTTPS or a loopback HTTP URL without embedded credentials"
                .to_string(),
        );
    }

    Ok(url)
}

/// The shared client and this provider's headers. The headers go on each
/// request so the connection pool can be shared across providers and keys.
fn client_and_headers(
    provider: &PostProcessProvider,
    api_key: &str,
) -> Result<(reqwest::Client, HeaderMap), String> {
    validate_provider_url(&provider.base_url)?;
    let headers = build_headers(provider, api_key)?;
    Ok((crate::http_client::client()?, headers))
}

/// The raw text is the fallback, so a stalled model should not hold it for long.
fn cleanup_timeout(content_chars: usize) -> Duration {
    Duration::from_millis(20_000 + 20 * content_chars as u64).min(Duration::from_secs(60))
}

fn sanitized_url(url: &reqwest::Url) -> String {
    let mut url = url.clone();

    // Custom endpoints should not contain credentials or query-string tokens,
    // but omit them from diagnostics in case one does.
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.set_query(None);
    url.set_fragment(None);

    url.to_string()
}

fn sanitized_url_for_log(url: &str) -> String {
    reqwest::Url::parse(url)
        .map(|url| sanitized_url(&url))
        // Do not echo an invalid URL: the parse failure might have been caused
        // by sensitive data entered in the custom endpoint field.
        .unwrap_or_else(|_| "<invalid URL>".to_string())
}

#[cfg(test)]
pub async fn send_chat_completion(
    provider: &PostProcessProvider,
    api_key: String,
    model: &str,
    prompt: String,
    disable_reasoning: bool,
) -> Result<Option<String>, String> {
    send_chat_completion_with_schema(
        provider,
        api_key,
        model,
        prompt,
        None,
        None,
        disable_reasoning,
    )
    .await
    .map(|completion| completion.text)
    .map_err(|error| error.to_string())
}

pub async fn send_chat_completion_with_schema(
    provider: &PostProcessProvider,
    api_key: String,
    model: &str,
    user_content: String,
    system_prompt: Option<String>,
    json_schema: Option<Value>,
    disable_reasoning: bool,
) -> Result<CleanupCompletion, CleanupFailure> {
    let base_url = provider.base_url.trim_end_matches('/');
    let url = format!("{}/chat/completions", base_url);

    debug!(
        "Sending chat completion request to: {}",
        sanitized_url_for_log(&url)
    );

    let (client, headers) =
        client_and_headers(provider, &api_key).map_err(|_| CleanupFailure::Configuration)?;
    let content_chars = user_content.chars().count();
    let timeout = cleanup_timeout(content_chars);

    let mut messages = Vec::new();

    if let Some(system) = system_prompt {
        messages.push(ChatMessage {
            role: "system".to_string(),
            content: system,
        });
    }

    messages.push(ChatMessage {
        role: "user".to_string(),
        content: user_content,
    });

    let response_format = json_schema.map(|schema| ResponseFormat {
        format_type: "json_schema".to_string(),
        json_schema: JsonSchema {
            name: "transcription_output".to_string(),
            strict: true,
            schema,
        },
    });

    let key = endpoint_key(provider, model);
    let strict_disable = require_non_thinking(provider, disable_reasoning);
    let mut rejected = REJECTED_FIELDS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&key)
        .cloned()
        .unwrap_or_default();
    let reasoning = (disable_reasoning
        && (strict_disable || !rejected.contains(&OptionalField::Reasoning)))
    .then(|| reasoning_disable_params(provider));
    let mut output_cap = OutputCap::for_provider(provider, content_chars);
    if rejected.contains(&OptionalField::OutputCap) {
        output_cap.swap_fields();
    }
    let mut request = ChatCompletionRequest {
        model: model.to_string(),
        messages,
        stream: false,
        temperature: (!rejected.contains(&OptionalField::Temperature)).then_some(0.0),
        response_format: response_format
            .filter(|_| !rejected.contains(&OptionalField::ResponseFormat)),
        reasoning,
        output_cap,
    };
    let deadline = Instant::now() + timeout;

    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(CleanupFailure::Timeout);
        }
        let response = client
            .post(&url)
            .headers(headers.clone())
            .timeout(remaining)
            .json(&request)
            .send()
            .await
            .map_err(|error| CleanupFailure::transport(error, &url))?;
        let status = response.status();

        if status.is_success() {
            let body = bounded_response(response, MAX_RESPONSE_BYTES).await?;
            let completion =
                serde_json::from_slice(&body).map_err(|_| CleanupFailure::InvalidOutput)?;
            let text = completion_content(completion)?;
            if !rejected.is_empty() {
                REJECTED_FIELDS
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .entry(key)
                    .or_default()
                    .extend(rejected);
            }
            return Ok(CleanupCompletion {
                text,
                structured: request.response_format.is_some(),
            });
        }

        debug!("Cleanup request returned HTTP {status}");
        if matches!(status.as_u16(), 400 | 422) {
            // Provider text is read only to recognise a supported schema rejection.
            let body = match bounded_response(response, MAX_SCHEMA_ERROR_BYTES).await {
                Ok(body) => body,
                Err(CleanupFailure::Timeout) => return Err(CleanupFailure::Timeout),
                Err(_) => return Err(CleanupFailure::http(status)),
            };
            if let Some(field) = schema_rejection(
                &body,
                &request,
                rejected.contains(&OptionalField::OutputCap),
            ) {
                match field {
                    OptionalField::Reasoning if strict_disable => {
                        return Err(CleanupFailure::Reasoning)
                    }
                    OptionalField::Reasoning => request.reasoning = None,
                    OptionalField::Temperature => request.temperature = None,
                    OptionalField::ResponseFormat => request.response_format = None,
                    OptionalField::OutputCap => request.output_cap.swap_fields(),
                }
                rejected.insert(field);
                continue;
            }
        }
        return Err(CleanupFailure::http(status));
    }
}

/// Fetch available models from an OpenAI-compatible API
pub async fn fetch_models(
    provider: &PostProcessProvider,
    api_key: String,
) -> Result<Vec<String>, String> {
    let base_url = provider.base_url.trim_end_matches('/');
    let url = format!("{}/models", base_url);

    debug!("Fetching models from: {}", sanitized_url_for_log(&url));

    let (client, headers) = client_and_headers(provider, &api_key)?;

    let response = client
        .get(&url)
        .headers(headers)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|error| CleanupFailure::transport(error, &url).to_string())?;

    let status = response.status();
    if !status.is_success() {
        return Err(format!("The provider would not list its models (HTTP {}). Check your API key, or type the model name yourself.",
            status.as_u16()
        ));
    }

    let body = bounded_response(response, MAX_RESPONSE_BYTES)
        .await
        .map_err(|error| error.to_string())?;
    let parsed: Value = serde_json::from_slice(&body)
        .map_err(|_| "The provider's model list could not be read. Check the server address, or type the model name yourself.".to_string())?;

    let mut models = Vec::new();

    // Handle OpenAI format: { data: [ { id: "..." }, ... ] }
    if let Some(data) = parsed.get("data").and_then(|d| d.as_array()) {
        for entry in data {
            if let Some(id) = entry.get("id").and_then(|i| i.as_str()) {
                models.push(id.to_string());
            } else if let Some(name) = entry.get("name").and_then(|n| n.as_str()) {
                models.push(name.to_string());
            }
        }
    }
    // Handle array format: [ "model1", "model2", ... ]
    else if let Some(array) = parsed.as_array() {
        for entry in array {
            if let Some(model) = entry.as_str() {
                models.push(model.to_string());
            }
        }
    }

    Ok(models)
}

#[cfg(test)]
mod tests;
