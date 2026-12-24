use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use connectome_ai::{
    AiConfig, AiProviderKind, AiProviderProfile, ChatMessage, EmbeddingConfig, LlmClient,
    LlmRequest, ModelChoice,
};
use serde_json::json;

/// Answers every connection with the next `(status, body)` and records the raw requests.
fn spawn_server(replies: Vec<(u16, String)>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for (status, body) in replies {
            let Ok((mut stream, _)) = listener.accept() else { return };
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = stream.read(&mut buf).unwrap_or(0);
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw).to_string();
                let done = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                    let len = head
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                        .unwrap_or(0);
                    body.len() >= len
                });
                if n == 0 || done {
                    break;
                }
            }
            log.lock().expect("log").push(String::from_utf8_lossy(&raw).to_string());
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (format!("http://{addr}"), seen)
}

fn profile(kind: AiProviderKind, base_url: String, models: &[&str]) -> AiProviderProfile {
    AiProviderProfile {
        id: "p1".into(),
        name: "Custom".into(),
        kind,
        base_url,
        api_key: Some("secret-key".into()),
        models: models.iter().map(|m| m.to_string()).collect(),
        default_model: String::new(),
    }
}

fn request() -> LlmRequest {
    LlmRequest {
        model: "m1".into(),
        messages: vec![ChatMessage::user("hi")],
        temperature: Some(0.2),
        max_tokens: Some(100),
        json_mode: false,
    }
}

#[tokio::test]
async fn anthropic_and_gemini_addresses_work_without_the_version() {
    let (url, seen) = spawn_server(vec![(200, json!({"content": [{"text": "ok"}]}).to_string())]);
    let client = LlmClient::new(profile(AiProviderKind::Anthropic, format!("{url}/anthropic/"), &[])).expect("client");
    assert_eq!(client.complete(&request()).await.expect("answer").content, "ok");
    let raw = seen.lock().expect("log")[0].clone();
    assert!(raw.starts_with("POST /anthropic/v1/messages "), "{raw}");
    assert!(raw.contains("x-api-key: secret-key"));

    let (url, seen) = spawn_server(vec![(200, json!({"models": [{"name": "models/g1"}]}).to_string())]);
    let client = LlmClient::new(profile(AiProviderKind::Gemini, url, &[])).expect("client");
    assert_eq!(client.list_models().await.expect("models"), vec!["g1"]);
    let raw = seen.lock().expect("log")[0].clone();
    assert!(raw.starts_with("GET /v1beta/models?pageSize=1000 "), "{raw}");
    assert!(raw.contains("x-goog-api-key: secret-key"));
}

#[tokio::test]
async fn a_version_in_the_address_is_kept_and_the_key_is_optional() {
    let (url, seen) = spawn_server(vec![(200, json!({"data": [{"id": "b"}, {"id": "a"}]}).to_string())]);
    let mut p = profile(AiProviderKind::Anthropic, format!("{url}/v1"), &[]);
    p.api_key = None;
    let models = LlmClient::new(p).expect("client").list_models().await.expect("models");
    assert_eq!(models, vec!["a", "b"]);
    let raw = seen.lock().expect("log")[0].clone();
    assert!(raw.starts_with("GET /v1/models?limit=1000 "), "{raw}");
    assert!(!raw.contains("x-api-key"));
}

#[tokio::test]
async fn refused_parameters_are_dropped_and_other_errors_are_reported() {
    let (url, seen) = spawn_server(vec![
        (400, "Use 'max_completion_tokens' instead of 'max_tokens'".into()),
        (400, "`temperature` is not supported by this model".into()),
        (200, json!({"choices": [{"message": {"content": "ok"}}]}).to_string()),
        (400, "`temperature` is fine, the prompt is not".into()),
        (400, "bad prompt".into()),
    ]);
    let client = LlmClient::new(profile(AiProviderKind::OpenAiCompatible, format!("{url}/v1"), &[])).expect("client");
    assert_eq!(client.complete(&request()).await.expect("answer").content, "ok");
    let last = seen.lock().expect("log")[2].clone();
    assert!(last.contains("\"max_completion_tokens\":100"));
    assert!(!last.contains("temperature"));

    let err = client.complete(&request()).await.expect_err("refused").to_string();
    assert!(err.contains("bad prompt"), "{err}");
}

#[test]
fn old_configs_gain_a_model_list_and_lose_dead_references() {
    let old = json!({
        "profiles": [
            {"id": "a", "name": "A", "kind": "gemini", "base_url": "http://x", "default_model": "m", "embedding_model": "e"},
            {"id": "b", "name": "B", "kind": "anthropic", "base_url": "http://y", "models": ["x", " x ", "y"], "default_model": "gone"}
        ],
        "roles": {
            "chat_profile_id": "b", "chat_model": "y",
            "fast_profile_id": "removed", "fast_model": "z",
            "embeddings": {"mode": "http", "profile_id": "removed", "model": "e"}
        }
    });
    let incoming: AiConfig = serde_json::from_value(old).expect("config");
    let cfg = AiConfig::merge_from_client(&AiConfig::default(), incoming);
    assert_eq!(cfg.profiles[0].models, vec!["m"]);
    assert_eq!(cfg.profiles[1].models, vec!["x", "y"]);
    assert_eq!(cfg.profiles[1].default_model, "x");
    assert_eq!(cfg.roles.fast_profile_id, None);
    assert_eq!(cfg.roles.embeddings, EmbeddingConfig::Off);
    assert_eq!(cfg.resolve_chat_target().expect("chat").1, "y");
    // Without its own model the fast role follows the main one.
    assert_eq!(cfg.resolve_fast_target().expect("fast").1, "y");

    let choice = ModelChoice { profile_id: "a".into(), model: "m".into() };
    let picked = cfg.with_model(Some(&choice));
    let (p, model) = picked.resolve_chat_target().expect("picked");
    assert_eq!((p.id.as_str(), model.as_str()), ("a", "m"));
}
