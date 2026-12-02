//! A SIEM reading the platform's monitor: the event feed with its own token, and the JSON
//! lines file a Wazuh agent or Filebeat reads.

use std::path::PathBuf;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kymo_server::siem::{FileSink, RequestMode};
use kymo_server::{AppState, db, router, siem};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery";

struct World {
    app: Router,
    state: AppState,
    pool: SqlitePool,
    admin: String,
}

impl World {
    async fn new() -> World {
        let pool = db::connect("sqlite::memory:").await.unwrap();
        let state = AppState::new(pool.clone(), PASSWORD).unwrap();
        let mut w = World {
            app: router(state.clone()),
            state,
            pool,
            admin: String::new(),
        };
        let (status, body) = w
            .call(
                "POST",
                "/auth/login",
                None,
                Some(json!({ "password": PASSWORD })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        w.admin = body["token"].as_str().unwrap().to_owned();
        w
    }

    async fn call(
        &self,
        method: &str,
        uri: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{uri}"));
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        let bytes = match &body {
            Some(v) => {
                req = req.header("content-type", "application/json");
                v.to_string().into_bytes()
            }
            None => Vec::new(),
        };
        let res = self
            .app
            .clone()
            .oneshot(req.body(Body::from(bytes)).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let raw = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&raw).unwrap_or(Value::Null))
    }

    async fn admin_call(
        &self,
        method: &str,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.call(method, uri, Some(&self.admin.clone()), body)
            .await
    }

    async fn ban(&self, ip: &str) {
        let (status, body) = self
            .admin_call(
                "POST",
                "/admin/monitor/bans",
                Some(json!({ "kind": "ip", "subject": ip, "reason": "scanning", "duration_secs": 600 })),
            )
            .await;
        assert!(status.is_success(), "{status} {body}");
    }

    /// Two requests straight into the log (the monitor writes it in batches): one 200, one 401.
    async fn requests(&self, ip: &str) {
        for (status, path) in [(200, "/api/v1/events"), (401, "/api/v1/auth/login")] {
            sqlx::query("INSERT INTO request_log (at, method, route, path, status, ip, user_id, ms, query, ua, staff) VALUES (?, 'POST', ?, ?, ?, ?, NULL, 12, '', 'curl/8', 0)")
                .bind(self.state.now())
                .bind(format!("POST {path}"))
                .bind(path)
                .bind(status)
                .bind(ip)
                .execute(&self.pool)
                .await
                .unwrap();
        }
    }
}

/// The requests from one address in a page of events.
fn requests_from(events: &Value, ip: &str) -> Vec<i64> {
    events
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"]["action"] == "http_request" && e["source"]["ip"] == ip)
        .map(|e| e["http"]["response"]["status_code"].as_i64().unwrap())
        .collect()
}

fn actions(events: &Value) -> Vec<String> {
    events
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["event"]["action"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn a_siem_polls_the_feed_with_its_own_token_and_nothing_else() {
    let w = World::new().await;
    w.ban("203.0.113.7").await;
    w.requests("203.0.113.7").await;

    // No token yet: the feed is closed, also to an admin session.
    let (status, _) = w.call("GET", "/siem/events", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = w.admin_call("GET", "/siem/events", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body) = w.admin_call("POST", "/admin/siem/token", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let token = body["token"].as_str().unwrap().to_owned();
    assert!(token.starts_with("kymo_siem_"));
    // The token reads the feed and opens nothing else.
    let (status, _) = w
        .call("GET", "/admin/monitor/bans", Some(&token), None)
        .await;
    assert!(
        matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN),
        "{status}"
    );
    let (status, _) = w.call("GET", "/admin/siem", Some(&token), None).await;
    assert!(
        matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN),
        "{status}"
    );

    let (status, page) = w.call("GET", "/siem/events", Some(&token), None).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let seen = actions(&page["events"]);
    assert!(seen.contains(&"ban_created".to_owned()), "{seen:?}");
    // Requests: only the failed one by default. The 401s the feed itself answered above are
    // in the log too, from the test's own address.
    assert_eq!(requests_from(&page["events"], "203.0.113.7"), [401]);
    let ban = page["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["event"]["action"] == "ban_created")
        .unwrap();
    assert_eq!(ban["source"]["ip"], "203.0.113.7");
    assert_eq!(ban["event"]["dataset"], "kymo.ban");
    assert_eq!(ban["observer"]["product"], "kymo");
    assert_eq!(ban["kymo"]["ban"]["reason"], "scanning");
    assert!(ban["@timestamp"].as_str().unwrap().ends_with('Z'));
    let failed = page["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["event"]["action"] == "http_request" && e["source"]["ip"] == "203.0.113.7")
        .unwrap();
    assert_eq!(failed["http"]["response"]["status_code"], 401);
    assert_eq!(failed["event"]["outcome"], "failure");

    // Asking from `next` gives only what is new.
    let next = page["next"].as_str().unwrap().to_owned();
    let (_, again) = w
        .call(
            "GET",
            &format!("/siem/events?after={next}"),
            Some(&token),
            None,
        )
        .await;
    assert_eq!(again["events"], json!([]), "{again}");
    w.ban("203.0.113.8").await;
    let (_, again) = w
        .call(
            "GET",
            &format!("/siem/events?after={next}"),
            Some(&token),
            None,
        )
        .await;
    let fresh = actions(&again["events"]);
    assert!(fresh.contains(&"ban_created".to_owned()), "{fresh:?}");
    assert!(again.to_string().contains("203.0.113.8"));
    assert!(!again.to_string().contains("203.0.113.7\""), "{again}");

    // All requests on demand; a malformed cursor is refused.
    let (_, all) = w
        .call("GET", "/siem/events?requests=all", Some(&token), None)
        .await;
    assert_eq!(requests_from(&all["events"], "203.0.113.7"), [200, 401]);
    let (status, _) = w
        .call("GET", "/siem/events?after=1.2.x.4", Some(&token), None)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // A new token replaces the old one; revoking closes the feed.
    let (_, body) = w.admin_call("POST", "/admin/siem/token", None).await;
    let second = body["token"].as_str().unwrap().to_owned();
    assert_eq!(
        w.call("GET", "/siem/events", Some(&token), None).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        w.call("GET", "/siem/events", Some(&second), None).await.0,
        StatusCode::OK
    );
    let (status, _) = w.admin_call("DELETE", "/admin/siem/token", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        w.call("GET", "/siem/events", Some(&second), None).await.0,
        StatusCode::UNAUTHORIZED
    );

    let (_, log) = w
        .admin_call("GET", "/admin/monitor/audit?q=siem", None)
        .await;
    let text = log.to_string();
    assert!(
        text.contains("siem_token_issued") && text.contains("siem_token_revoked"),
        "{text}"
    );
}

#[tokio::test]
async fn a_page_stops_at_the_limit_and_the_next_one_carries_on() {
    let w = World::new().await;
    for i in 0..5 {
        w.ban(&format!("198.51.100.{i}")).await;
    }
    let (_, body) = w.admin_call("POST", "/admin/siem/token", None).await;
    let token = body["token"].as_str().unwrap().to_owned();
    let mut after = String::new();
    let mut bans = Vec::new();
    for _ in 0..10 {
        let (status, page) = w
            .call(
                "GET",
                &format!("/siem/events?limit=2&requests=off&after={after}"),
                Some(&token),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{page}");
        for e in page["events"].as_array().unwrap() {
            if e["event"]["action"] == "ban_created" {
                bans.push(e["source"]["ip"].as_str().unwrap().to_owned());
            }
        }
        after = page["next"].as_str().unwrap().to_owned();
        if page["events"].as_array().unwrap().is_empty() {
            break;
        }
    }
    let expected: Vec<String> = (0..5).map(|i| format!("198.51.100.{i}")).collect();
    assert_eq!(bans, expected, "each ban once, in order");
}

fn sink(path: PathBuf, max_bytes: u64) -> FileSink {
    FileSink {
        path,
        requests: RequestMode::Errors,
        max_bytes,
    }
}

#[tokio::test]
async fn the_file_gets_each_event_once_and_catches_up_after_a_failure() {
    let w = World::new().await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kymo-siem.json");
    w.ban("192.0.2.44").await;
    w.requests("192.0.2.44").await;

    let written = siem::write_file(&w.state, &sink(path.clone(), 10 << 20))
        .await
        .unwrap();
    assert!(
        written >= 3,
        "the ban, its audit entry and the failed request: {written}"
    );
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.lines().count() as u64, written);
    for line in text.lines() {
        let doc: Value = serde_json::from_str(line).unwrap();
        assert_eq!(doc["observer"]["product"], "kymo");
        assert!(doc["event"]["id"].as_str().is_some());
    }
    assert!(
        !text.contains("\"status_code\":200"),
        "only failed requests by default"
    );
    // Nothing new, nothing written.
    assert_eq!(
        siem::write_file(&w.state, &sink(path.clone(), 10 << 20))
            .await
            .unwrap(),
        0
    );

    // The folder is gone: nothing is lost, the console says why, and it catches up later.
    w.ban("192.0.2.45").await;
    let missing = dir.path().join("gone").join("kymo-siem.json");
    assert_eq!(
        siem::write_file(&w.state, &sink(missing, 10 << 20))
            .await
            .unwrap(),
        0
    );
    let (_, view) = w.admin_call("GET", "/admin/siem", None).await;
    assert!(view["status"]["last_error"].as_str().is_some(), "{view}");
    assert!(
        siem::write_file(&w.state, &sink(path.clone(), 10 << 20))
            .await
            .unwrap()
            >= 1
    );
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("192.0.2.45")
    );
    let (_, view) = w.admin_call("GET", "/admin/siem", None).await;
    assert_eq!(view["status"]["last_error"], Value::Null, "{view}");
}

#[tokio::test]
async fn the_file_moves_aside_once_it_is_full() {
    let w = World::new().await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kymo-siem.json");
    w.ban("192.0.2.1").await;
    siem::write_file(&w.state, &sink(path.clone(), 1))
        .await
        .unwrap();
    w.ban("192.0.2.2").await;
    siem::write_file(&w.state, &sink(path.clone(), 1))
        .await
        .unwrap();
    // Past its size the file moves to `.1` before the next write, so it never grows without end.
    let old = std::fs::read_to_string(dir.path().join("kymo-siem.json.1")).unwrap();
    let new = std::fs::read_to_string(&path).unwrap();
    assert_eq!(old.lines().count(), 1, "{old}");
    assert_eq!(new.lines().count(), 1, "{new}");
    assert!(
        new.contains("192.0.2.2"),
        "the newest event is in the file: {new}"
    );
}

#[tokio::test]
async fn the_console_shows_the_feed_and_staff_preview_it() {
    let w = World::new().await;
    let (status, view) = w.admin_call("GET", "/admin/siem", None).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["token_created_at"], Value::Null);
    w.admin_call("POST", "/admin/siem/token", None).await;
    let (_, view) = w.admin_call("GET", "/admin/siem", None).await;
    assert!(view["token_created_at"].as_i64().is_some(), "{view}");
    assert!(
        !view.to_string().contains("kymo_siem_"),
        "the secret is never shown again"
    );

    w.ban("192.0.2.9").await;
    let (status, preview) = w.admin_call("GET", "/admin/siem/preview", None).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert!(preview.to_string().contains("192.0.2.9"), "{preview}");
    let (status, _) = w.call("GET", "/admin/siem/preview", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
