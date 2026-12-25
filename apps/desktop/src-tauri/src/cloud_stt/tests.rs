use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn sample_wav() -> Vec<u8> {
    let mut output = Cursor::new(Vec::new());
    {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::new(&mut output, spec).unwrap();
        writer.write_sample(10i16).unwrap();
        writer.finalize().unwrap();
    }
    output.into_inner()
}

#[test]
fn joins_supported_endpoint_forms() {
    assert_eq!(
        transcription_url("https://api.groq.com/openai/v1/")
            .unwrap()
            .as_str(),
        "https://api.groq.com/openai/v1/audio/transcriptions"
    );
    assert_eq!(
        transcription_url("https://api.openai.com/v1/audio/transcriptions")
            .unwrap()
            .as_str(),
        "https://api.openai.com/v1/audio/transcriptions"
    );
    assert_eq!(
        transcription_url("http://127.0.0.1:8000/v1")
            .unwrap()
            .as_str(),
        "http://127.0.0.1:8000/v1/audio/transcriptions"
    );
}

#[test]
fn rejects_unsafe_or_ambiguous_urls() {
    assert!(transcription_url("http://api.example.com/v1").is_err());
    assert!(transcription_url("https://example.com/v1?token=secret").is_err());
    assert!(transcription_url("https://user:pass@example.com/v1").is_err());
    assert!(transcription_url("https://example.com/unknown").is_err());
}

#[test]
fn validates_audio_and_multipart_fields() {
    assert!(validate_wav(&sample_wav()).is_ok());
    assert!(validate_wav(b"not a wav").is_err());
    assert!(validate_field("model", "bad\r\nHeader: injected", 256).is_err());
    let wav = sample_wav();
    let body = multipart_body("test-boundary", "whisper-1", Some("en"), &wav);
    assert!(body.windows(wav.len()).any(|window| window == wav));
    assert!(body
        .windows(b"name=\"model\"".len())
        .any(|window| window == b"name=\"model\""));
    assert!(body
        .windows(b"name=\"language\"".len())
        .any(|window| window == b"name=\"language\""));
    assert!(body.ends_with(b"\r\n--test-boundary--\r\n"));
}

async fn serve_once(
    status: &'static str,
    payload: Vec<u8>,
) -> (String, tokio::task::JoinHandle<Vec<u8>>) {
    let (url, requests) = serve_responses(vec![(status, payload)]).await;
    (
        url,
        tokio::spawn(async move { requests.await.unwrap().pop().unwrap() }),
    )
}

async fn serve_responses(
    responses: Vec<(&'static str, Vec<u8>)>,
) -> (String, tokio::task::JoinHandle<Vec<Vec<u8>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let mut requests = Vec::new();
        for (status, payload) in responses {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];
            loop {
                let count = stream.read(&mut buffer).await.unwrap();
                if count == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..count]);
                if let Some(end) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&request[..end]);
                    let content_length = head
                        .lines()
                        .find_map(|line| {
                            line.strip_prefix("content-length: ")
                                .or_else(|| line.strip_prefix("Content-Length: "))
                        })
                        .unwrap()
                        .parse::<usize>()
                        .unwrap();
                    if request.len() >= end + 4 + content_length {
                        break;
                    }
                }
            }
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            let _ = stream.write_all(&payload).await;
            requests.push(request);
        }
        requests
    });
    (url, task)
}

#[tokio::test]
async fn uploads_wav_and_reads_transcript() {
    let (url, server) = serve_once("200 OK", br#"{"text":"  hello world  "}"#.to_vec()).await;
    let transcript = transcribe_wav(&url, "whisper-1", "test-key", sample_wav(), Some("en"))
        .await
        .unwrap();
    assert_eq!(transcript, "  hello world  ");
    let request = server.await.unwrap();
    let header_end = request
        .windows(4)
        .position(|bytes| bytes == b"\r\n\r\n")
        .unwrap();
    let headers = String::from_utf8_lossy(&request[..header_end]);
    assert!(headers.starts_with("POST /v1/audio/transcriptions HTTP/1.1"));
    assert!(headers
        .to_ascii_lowercase()
        .contains("authorization: bearer test-key"));
    assert!(headers
        .to_ascii_lowercase()
        .contains("content-type: multipart/form-data; boundary="));
    let body = &request[header_end + 4..];
    assert!(body
        .windows(b"name=\"model\"".len())
        .any(|window| window == b"name=\"model\""));
    assert!(body
        .windows(b"name=\"language\"".len())
        .any(|window| window == b"name=\"language\""));
    assert!(body.windows(b"RIFF".len()).any(|window| window == b"RIFF"));
}

#[tokio::test]
async fn oversized_take_uploads_every_part_and_skips_silent_replies() {
    let sample_count = MAX_AUDIO_BYTES / 2;
    let samples = vec![0.0; sample_count];
    let responses = (0..7)
        .map(|index| {
            let json = match index {
                0 => br#"{"text":"first"}"#.as_slice(),
                6 => br#"{"text":"last"}"#.as_slice(),
                _ => br#"{"text":"  "}"#.as_slice(),
            };
            ("200 OK", json.to_vec())
        })
        .collect();
    let (url, received) = serve_responses(responses).await;
    let transcript = transcribe_samples(&url, "local", "", &samples, None)
        .await
        .unwrap();
    assert_eq!(transcript, "first last");

    let mut total = 0;
    for request in received.await.unwrap() {
        let wav_start = request.windows(4).position(|part| part == b"RIFF").unwrap();
        let wave = hound::WavReader::new(Cursor::new(&request[wav_start..])).unwrap();
        let count = wave.duration() as usize;
        assert!(count * 2 + 44 <= MAX_AUDIO_BYTES);
        total += count;
    }
    assert_eq!(total, sample_count);
}

#[tokio::test]
async fn provider_errors_do_not_echo_response_or_key() {
    let (url, server) = serve_once(
        "401 Unauthorized",
        br#"{"error":"private recording secret"}"#.to_vec(),
    )
    .await;
    let error = transcribe_wav(&url, "whisper-1", "test-key", sample_wav(), None)
        .await
        .unwrap_err()
        .to_string();
    server.await.unwrap();
    assert!(error.contains("refused your API key"));
    assert!(!error.contains("private recording secret"));
    assert!(!error.contains("test-key"));
}

#[tokio::test]
async fn local_server_can_run_without_a_key() {
    let (url, server) = serve_once("200 OK", br#"{"text":"local result"}"#.to_vec()).await;
    let transcript = transcribe_wav(&url, "local-whisper", "", sample_wav(), None)
        .await
        .unwrap();
    assert_eq!(transcript, "local result");
    let request = server.await.unwrap();
    let headers_end = request
        .windows(4)
        .position(|bytes| bytes == b"\r\n\r\n")
        .unwrap();
    let headers = String::from_utf8_lossy(&request[..headers_end]);
    assert!(!headers.to_ascii_lowercase().contains("authorization:"));
}

#[tokio::test]
async fn refuses_oversized_responses() {
    let (url, server) = serve_once("200 OK", vec![b'x'; MAX_RESPONSE_BYTES + 1]).await;
    let error = transcribe_wav(&url, "whisper-1", "", sample_wav(), None)
        .await
        .unwrap_err()
        .to_string();
    server.await.unwrap();
    assert!(error.contains("far too much data"));
}
