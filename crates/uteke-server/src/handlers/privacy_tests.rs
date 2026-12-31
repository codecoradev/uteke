//! The privacy filter over HTTP (#1464): `redacted` on the remember responses,
//! and a strict-mode rejection as `400 secret_detected` with the kinds and
//! never the value.

use super::*;
use serde_json::{Value, json};
use tiny_http::TestRequest;
use uteke_core::privacy::{PrivacyConfig, PrivacyMode};

struct App {
    uteke: Mutex<Uteke>,
}

impl App {
    fn new(mode: PrivacyMode) -> Self {
        Self::over(
            Uteke::open_with_backend(":memory:", None).expect("open without embedder"),
            mode,
        )
    }

    /// Documents are embedded when they are written, so they need an embedder.
    fn with_embedder(mode: PrivacyMode) -> Self {
        Self::over(uteke_core::test_support::open_keyword(), mode)
    }

    fn over(mut u: Uteke, mode: PrivacyMode) -> Self {
        u.set_privacy_config(PrivacyConfig {
            mode,
            allowlist: Vec::new(),
            ..Default::default()
        });
        Self {
            uteke: Mutex::new(u),
        }
    }

    fn call(&self, method: Method, url: &str, body: Option<Value>) -> (u16, Value, String) {
        let mut req: Request = match body {
            Some(b) => {
                let leaked: &'static str = Box::leak(b.to_string().into_boxed_str());
                TestRequest::new()
                    .with_method(method)
                    .with_path(url)
                    .with_body(leaked)
                    .into()
            }
            None => TestRequest::new().with_method(method).with_path(url).into(),
        };
        let ctx = ReqCtx {
            auth_token_hash: None,
            read_only_token_hash: None,
            cors_origins: Vec::new(),
            recall_config: None,
            extraction_config: None,
            host_guard: Default::default(),
            store_id: String::new(),
            embed_warmer: Default::default(),
            remote_embeds: Default::default(),
        };
        let resp = route(&self.uteke, &ctx, &mut req);
        let status = resp.status_code().0;
        let text = String::from_utf8(resp.into_reader().into_inner()).unwrap();
        (
            status,
            serde_json::from_str(&text).unwrap_or(Value::Null),
            text,
        )
    }

    fn count(&self) -> usize {
        let (_, listed, _) = self.call(Method::Post, "/list", Some(json!({"limit": 50})));
        listed.as_array().map_or(0, Vec::len)
    }
}

fn token() -> String {
    format!("{}{}", "ghp_", "aB3dE5gH7jK9mN1pQ3rS5tU7vW9xY1zA3bC5")
}

#[test]
fn remember_reports_redacted_and_stores_the_masked_text() {
    let app = App::new(PrivacyMode::Redact);
    let (status, body, _) = app.call(
        Method::Post,
        "/remember",
        Some(json!({"content": format!("deploy key {}", token())})),
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["redacted"], true);
    let id = body["id"].as_str().unwrap();
    let (_, memory, raw) = app.call(Method::Get, &format!("/memory?id={id}"), None);
    assert!(
        memory["content"]
            .as_str()
            .unwrap()
            .contains("[REDACTED:github-token]")
    );
    assert!(
        !raw.contains("aB3dE5gH7jK9"),
        "the secret must not come back: {raw}"
    );
    assert_eq!(memory["metadata"]["redacted"], true);

    let (_, clean, _) = app.call(
        Method::Post,
        "/remember",
        Some(json!({"content": "nothing secret here"})),
    );
    assert_eq!(clean["redacted"], false, "{clean}");
}

#[test]
fn strict_mode_rejects_with_400_secret_detected_and_stores_nothing() {
    let app = App::new(PrivacyMode::Strict);
    let (status, body, raw) = app.call(
        Method::Post,
        "/remember",
        Some(json!({"content": format!("deploy key {}", token())})),
    );
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"], "secret_detected");
    assert_eq!(body["kinds"], json!(["github-token"]));
    assert!(body["message"].as_str().unwrap().contains("github-token"));
    assert!(
        !raw.contains("aB3dE5gH7jK9"),
        "the value must not be echoed: {raw}"
    );
    assert_eq!(app.count(), 0);

    // Room remember and update answer the same way.
    let (status, body, _) = app.call(
        Method::Post,
        "/room/remember",
        Some(json!({"room_id": "r1", "content": format!("key {}", token())})),
    );
    assert_eq!((status, &body["error"]), (400, &json!("secret_detected")));
    let (_, ok, _) = app.call(Method::Post, "/remember", Some(json!({"content": "plain"})));
    let id = ok["id"].as_str().unwrap();
    let (status, body, _) = app.call(
        Method::Put,
        "/memory",
        Some(json!({"id": id, "content": format!("now {}", token())})),
    );
    assert_eq!((status, &body["error"]), (400, &json!("secret_detected")));
    assert_eq!(app.count(), 1, "only the plain memory exists");
}

#[test]
fn room_remember_reports_redacted() {
    let app = App::new(PrivacyMode::Redact);
    let (status, body, _) = app.call(
        Method::Post,
        "/room/remember",
        Some(json!({"room_id": "r1", "content": format!("key {}", token())})),
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["redacted"], true);
}

#[test]
fn put_memory_reports_redacted_and_strict_covers_source_and_metadata() {
    let app = App::new(PrivacyMode::Redact);
    let (_, ok, _) = app.call(Method::Post, "/remember", Some(json!({"content": "plain"})));
    let id = ok["id"].as_str().unwrap().to_string();
    let (status, body, _) = app.call(
        Method::Put,
        "/memory",
        Some(json!({"id": id, "metadata": {"note": format!("k {}", token())}})),
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["redacted"], true);
    let (_, body, _) = app.call(
        Method::Put,
        "/memory",
        Some(json!({"id": id, "importance": 0.8})),
    );
    assert_eq!(body["redacted"], false, "{body}");

    let strict = App::new(PrivacyMode::Strict);
    let (status, body, raw) = strict.call(
        Method::Post,
        "/remember",
        Some(json!({"content": "plain", "source": token()})),
    );
    assert_eq!((status, &body["error"]), (400, &json!("secret_detected")));
    assert!(!raw.contains("aB3dE5gH7jK9"), "{raw}");
    assert_eq!(
        strict.count(),
        0,
        "nothing is stored before the source check"
    );
    let (status, body, _) = strict.call(
        Method::Post,
        "/remember",
        Some(json!({"content": "plain", "metadata": {"k": token()}})),
    );
    assert_eq!((status, &body["error"]), (400, &json!("secret_detected")));
}

/// Documents pass the same filter (#1880), and the answers keep their shape.
#[test]
fn documents_are_masked_and_strict_refuses_them() {
    let app = App::with_embedder(PrivacyMode::Redact);
    let post = |app: &App, url: &str, body: Value| app.call(Method::Post, url, Some(body));
    let (status, made, _) = post(
        &app,
        "/doc/create",
        json!({"slug": "d", "title": "D", "content": format!("key {}", token())}),
    );
    assert_eq!(status, 200, "{made}");
    let mut keys: Vec<&String> = made.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["id", "slug"]);
    let (_, doc, raw) = post(&app, "/doc/get", json!({"id": "d"}));
    assert!(!raw.contains(&token()), "{raw}");
    assert_eq!(doc["metadata"]["redacted"], true);
    let (status, doc, raw) = post(&app, "/doc/update", json!({"id": "d", "title": token()}));
    assert_eq!(status, 200, "{raw}");
    assert!(
        doc["title"].as_str().unwrap().contains("[REDACTED:") && !raw.contains(&token()),
        "{raw}"
    );

    let strict = App::with_embedder(PrivacyMode::Strict);
    post(
        &strict,
        "/doc/create",
        json!({"slug": "d", "content": "clean"}),
    );
    for (url, body) in [
        ("/doc/create", json!({"slug": "e", "content": token()})),
        ("/doc/update", json!({"id": "d", "content": token()})),
    ] {
        let (status, body, raw) = post(&strict, url, body);
        assert_eq!((status, &body["error"]), (400, &json!("secret_detected")));
        assert_eq!(body["kinds"], json!(["github-token"]));
        assert!(!raw.contains(&token()));
    }
}
