use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn provider(id: &str, base_url: &str) -> PostProcessProvider {
    PostProcessProvider {
        id: id.to_string(),
        label: id.to_string(),
        base_url: base_url.to_string(),
        allow_base_url_edit: true,
        models_endpoint: None,
        supports_structured_output: false,
    }
}

fn request_json(reasoning: Option<ReasoningOff>) -> Value {
    let request = ChatCompletionRequest {
        model: "test-model".to_string(),
        messages: vec![ChatMessage {
            role: "user".to_string(),
            content: "hi".to_string(),
        }],
        stream: false,
        temperature: Some(0.0),
        response_format: None,
        reasoning,
        output_cap: OutputCap::MaxTokens(512),
    };
    serde_json::to_value(&request).unwrap()
}

async fn serve_one_response(status: &str, body: &str) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );

    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = [0_u8; 2048];
        let _ = stream.read(&mut request).await.unwrap();
        stream.write_all(response.as_bytes()).await.unwrap();
    });

    format!("http://{address}")
}

#[test]
fn log_url_sanitization_removes_credentials_and_tokens() {
    let url = "https://user:password@example.com/v1/models?api_key=secret#private";
    assert_eq!(sanitized_url_for_log(url), "https://example.com/v1/models");
}

#[test]
fn invalid_log_urls_are_not_echoed() {
    assert_eq!(
        sanitized_url_for_log("not a URL containing secret"),
        "<invalid URL>"
    );
}

#[tokio::test]
async fn complete_response_preserves_final_punctuation_at_eof() {
    let base_url = serve_one_response(
        "200 OK",
        r#"{"choices":[{"message":{"content":"Keep this."},"finish_reason":"stop"}]}"#,
    )
    .await;

    let result = send_chat_completion(
        &provider("custom", &base_url),
        String::new(),
        "test-model",
        "input".to_string(),
        false,
    )
    .await
    .unwrap();

    assert_eq!(result.as_deref(), Some("Keep this."));
}

const SHORT_SUCCESS: &str = r#"{"choices":[{"message":{"content":"ok"},"finish_reason":"stop"}]}"#;

async fn capture_requests(
    replies: Vec<(&'static str, &'static str)>,
) -> (String, tokio::task::JoinHandle<Vec<Value>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let mut requests = Vec::new();
        for (status, reply) in replies {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut received = Vec::new();
            let mut buffer = [0_u8; 4096];
            let body = loop {
                let read = stream.read(&mut buffer).await.unwrap();
                received.extend_from_slice(&buffer[..read]);
                let text = String::from_utf8_lossy(&received).into_owned();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let length = head
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            name.eq_ignore_ascii_case("content-length")
                                .then(|| value.trim().parse::<usize>().ok())?
                        })
                        .unwrap_or(0);
                    if body.len() >= length {
                        break body.to_string();
                    }
                }
                assert!(read > 0, "connection closed before the body arrived");
            };
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            requests.push(serde_json::from_str(&body).unwrap());
        }
        requests
    });
    (format!("http://{address}"), handle)
}

#[tokio::test]
async fn cleanup_requests_cap_output_in_the_field_each_provider_reads() {
    let transcript = "word ".repeat(400);
    for (id, field, other) in [
        ("openrouter", "max_tokens", "max_completion_tokens"),
        ("openai", "max_completion_tokens", "max_tokens"),
    ] {
        let (base_url, server) = capture_requests(vec![("200 OK", SHORT_SUCCESS)]).await;
        send_chat_completion(
            &provider(id, &base_url),
            String::new(),
            "test-model",
            transcript.clone(),
            true,
        )
        .await
        .unwrap();
        let body = server.await.unwrap().pop().unwrap();
        let cap = body[field].as_u64().expect("output cap missing");
        assert!(
            (500..=2_048).contains(&cap),
            "{id}: cap {cap} is not sized to a 2000 character transcript"
        );
        assert!(body.get(other).is_none(), "{id}: sent both cap fields");
    }
}

#[tokio::test]
async fn schema_retry_keeps_the_cap_and_remembers_only_the_rejected_field() {
    let (base_url, received) = capture_requests(vec![
        (
            "400 Bad Request",
            r#"{"error":{"message":"Unsupported parameter: temperature"}}"#,
        ),
        ("200 OK", SHORT_SUCCESS),
        ("200 OK", SHORT_SUCCESS),
    ])
    .await;
    let provider = provider("custom", &base_url);
    for _ in 0..2 {
        let result = send_chat_completion(&provider, String::new(), "model", "input".into(), true)
            .await
            .unwrap();
        assert_eq!(result.as_deref(), Some("ok"));
    }
    let requests = received.await.unwrap();
    assert_eq!(requests[0]["temperature"], 0.0);
    for request in &requests[1..] {
        assert!(request.get("temperature").is_none());
    }
    for request in requests {
        assert!(request["max_tokens"].as_u64().is_some());
        assert_eq!(request["reasoning_effort"], "none");
    }
}

#[tokio::test]
async fn length_limited_response_is_rejected() {
    let base_url = serve_one_response(
        "200 OK",
        r#"{"choices":[{"message":{"content":"Keep thi"},"finish_reason":"length"}]}"#,
    )
    .await;

    let error = send_chat_completion(
        &provider("custom", &base_url),
        String::new(),
        "test-model",
        "input".to_string(),
        false,
    )
    .await
    .unwrap_err();

    assert!(error.contains("output limit"));
    assert!(!error.contains("Keep thi"));
}

#[test]
fn requests_explicitly_disable_streaming() {
    let json = request_json(None);
    assert_eq!(json["stream"], false);
    assert_eq!(json["temperature"], 0.0);
}

#[test]
fn default_reasoning_params_serialize_to_no_fields() {
    let json = request_json(None);
    assert!(json.get("reasoning_effort").is_none());
    assert!(json.get("reasoning").is_none());
    assert!(json.get("thinking").is_none());
    assert!(json.get("enable_thinking").is_none());
}

#[test]
fn custom_provider_uses_top_level_reasoning_effort() {
    let params = reasoning_disable_params(&provider("custom", "http://localhost:11434/v1"));
    let json = request_json(Some(params));
    assert_eq!(json["reasoning_effort"], "none");
    assert!(json.get("reasoning").is_none());
    assert!(json.get("thinking").is_none());
    assert!(json.get("enable_thinking").is_none());
}

#[test]
fn openrouter_uses_nested_reasoning_object() {
    let params = reasoning_disable_params(&provider("openrouter", "https://openrouter.ai/api/v1"));
    let json = request_json(Some(params));
    assert!(json.get("reasoning_effort").is_none());
    assert_eq!(json["reasoning"], serde_json::json!({ "enabled": false }));
    assert!(json.get("thinking").is_none());
    assert!(json.get("enable_thinking").is_none());
}

#[test]
fn deepseek_base_url_uses_thinking_disabled() {
    let params = reasoning_disable_params(&provider("custom", "https://api.deepseek.com"));
    let json = request_json(Some(params));
    assert!(json.get("reasoning_effort").is_none());
    assert!(json.get("reasoning").is_none());
    assert_eq!(json["thinking"]["type"], "disabled");
    assert!(json.get("enable_thinking").is_none());
}

#[test]
fn siliconflow_provider_uses_enable_thinking_false() {
    let params =
        reasoning_disable_params(&provider("siliconflow", "https://api.siliconflow.cn/v1"));
    let json = request_json(Some(params));
    assert_eq!(json["enable_thinking"], false);
    assert!(json.get("reasoning_effort").is_none());
    assert!(json.get("reasoning").is_none());
    assert!(json.get("thinking").is_none());
}

#[test]
fn custom_siliconflow_url_uses_enable_thinking_false() {
    let params = reasoning_disable_params(&provider("custom", "https://api.siliconflow.com/v1"));
    let json = request_json(Some(params));
    assert_eq!(json["enable_thinking"], false);
    assert!(json.get("reasoning_effort").is_none());
}

#[test]
fn provider_non_thinking_policy_is_strict_for_siliconflow_and_openrouter() {
    assert!(require_non_thinking(
        &provider("siliconflow", "https://api.siliconflow.com/v1"),
        true
    ));
    assert!(require_non_thinking(
        &provider("custom", "https://api.siliconflow.cn/v1"),
        true
    ));
    assert!(require_non_thinking(
        &provider("openrouter", "https://openrouter.ai/api/v1"),
        true
    ));
    assert!(!require_non_thinking(
        &provider("openrouter", "https://openrouter.ai/api/v1"),
        false
    ));
}

#[test]
fn siliconflow_lookalike_host_keeps_generic_request_fields() {
    let params = reasoning_disable_params(&provider(
        "custom",
        "https://api.siliconflow.cn.example.com/v1",
    ));
    let json = request_json(Some(params));
    assert_eq!(json["reasoning_effort"], "none");
    assert!(json.get("enable_thinking").is_none());
}

#[tokio::test]
async fn cleanup_error_reports_status_without_provider_text() {
    let base_url = serve_one_response("402 Payment Required", "private response text").await;
    let result = send_chat_completion(
        &provider("custom", &base_url),
        String::new(),
        "model",
        "input".into(),
        true,
    )
    .await
    .unwrap_err();
    assert_eq!(result, CleanupFailure::Credit.to_string());
}

#[tokio::test]
async fn oversized_response_is_rejected() {
    let base_url = serve_one_response("200 OK", &"x".repeat(MAX_RESPONSE_BYTES + 1)).await;
    let result = send_chat_completion(
        &provider("custom", &base_url),
        String::new(),
        "model",
        "input".into(),
        true,
    )
    .await
    .unwrap_err();
    assert_eq!(result, CleanupFailure::InvalidOutput.to_string());
}
