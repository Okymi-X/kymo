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
    // Requests: every one by default, the answered and the refused. The 401s the feed itself
    // answered above are in the log too, from the test's own address.
    assert_eq!(requests_from(&page["events"], "203.0.113.7"), [200, 401]);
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
        .find(|e| {
            e["event"]["action"] == "http_request"
                && e["source"]["ip"] == "203.0.113.7"
                && e["http"]["response"]["status_code"] == 401
        })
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

    // All requests by default, only the failed ones on demand; a malformed cursor is refused.
    let (_, all) = w
        .call("GET", "/siem/events?requests=all", Some(&token), None)
        .await;
    assert_eq!(requests_from(&all["events"], "203.0.113.7"), [200, 401]);
    let (_, errors) = w
        .call("GET", "/siem/events?requests=errors", Some(&token), None)
        .await;
    assert_eq!(requests_from(&errors["events"], "203.0.113.7"), [401]);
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

#[tokio::test]
async fn lab_host_samples_submissions_and_a_heartbeat_reach_the_feed_and_never_the_flag() {
    let w = World::new().await;
    // The pool of an in memory database is one connection, so this holds for the inserts below.
    sqlx::query("PRAGMA foreign_keys = OFF")
        .execute(&w.pool)
        .await
        .unwrap();
    let now = w.state.now();
    sqlx::query("INSERT INTO lab_host (id, name, api_url, token, public_host, created_at) VALUES (1, 'NDH Africa', 'https://10.0.0.1:7400', 't', '10.0.0.1', 0)")
        .execute(&w.pool)
        .await
        .unwrap();
    // One sample while it answers, one while it does not, and an averaged one that is not sent.
    for (at, step, reachable, cpu, running) in [
        (now - 120, 0, 1, Some(42), Some(60)),
        (now - 90, 0, 0, None, None),
        (now - 600, 300, 1, Some(10), Some(5)),
    ] {
        sqlx::query("INSERT INTO lab_host_sample (lab_host_id, at, step, reachable, mem_used_mb, mem_total_mb, cpu_pct, disk_free_mb, disk_total_mb, running, starting, fullness, guard_active) VALUES (1, ?, ?, ?, 3500, 126000, ?, 900000, 3600000, ?, 2, 20, 0)")
            .bind(at)
            .bind(step)
            .bind(reachable)
            .bind(cpu)
            .bind(running)
            .execute(&w.pool)
            .await
            .unwrap();
    }
    for (action, detail) in [
        ("create", "610towerhacking (vm)"),
        ("inject-failed", "the guest refused the login"),
    ] {
        sqlx::query("INSERT INTO lab_host_log (lab_host_id, at, action, name, detail) VALUES (1, ?, ?, 'kymo-c50-u2-aaaaaa', ?)")
            .bind(now - 60)
            .bind(action)
            .bind(detail)
            .execute(&w.pool)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO submission (event_id, challenge_id, participant_kind, participant_id, user_id, ip, value, verdict, at) VALUES (1, 7, 'user', 3, 3, '203.0.113.9', 'NDH{the_secret_flag_value}', 'incorrect', ?)")
        .bind(now)
        .execute(&w.pool)
        .await
        .unwrap();
    // A closed minute of traffic: a success and a server error.
    let minute = now.div_euclid(60) - 1;
    for (status, ms) in [(200, 10), (500, 3000)] {
        sqlx::query("INSERT INTO request_log (at, method, route, path, status, ip, user_id, ms, query, ua, staff) VALUES (?, 'GET', '/x', '/x', ?, '203.0.113.5', NULL, ?, '', 'curl/8', 0)")
            .bind(minute * 60 + 5)
            .bind(status)
            .bind(ms)
            .execute(&w.pool)
            .await
            .unwrap();
    }

    let (_, body) = w.admin_call("POST", "/admin/siem/token", None).await;
    let token = body["token"].as_str().unwrap().to_owned();
    let (status, page) = w.call("GET", "/siem/events", Some(&token), None).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let events = page["events"].as_array().unwrap();
    let of = |dataset: &str| -> Vec<&Value> {
        events
            .iter()
            .filter(|e| e["event"]["dataset"] == dataset)
            .collect()
    };

    // The lab host: the raw samples only, and the one it missed is loud.
    let lab = of("kymo.lab");
    assert_eq!(lab.len(), 2, "{lab:?}");
    let up = lab
        .iter()
        .find(|e| e["event"]["action"] == "lab_host_sample")
        .unwrap();
    assert_eq!(up["kymo"]["lab_host"]["running"], 60);
    assert_eq!(up["kymo"]["lab_host"]["cpu_pct"], 42);
    assert_eq!(up["host"]["name"], "NDH Africa");
    let down = lab
        .iter()
        .find(|e| e["event"]["action"] == "lab_host_unreachable")
        .unwrap();
    assert_eq!(down["event"]["severity"], 7);
    assert_eq!(down["event"]["outcome"], "failure");

    // Submissions say who tried and the verdict, and never what was typed.
    let submissions = of("kymo.submission");
    assert_eq!(submissions.len(), 1);
    assert_eq!(submissions[0]["kymo"]["submission"]["verdict"], "incorrect");
    assert_eq!(submissions[0]["source"]["ip"], "203.0.113.9");
    assert!(
        !page.to_string().contains("the_secret_flag_value"),
        "the flag must not leave the platform"
    );

    // What the lab host said it did, copied by the platform: failures are marked.
    let lablog = of("kymo.lablog");
    assert_eq!(lablog.len(), 2, "{lablog:?}");
    let failed_line = lablog
        .iter()
        .find(|e| e["event"]["action"] == "inject-failed")
        .unwrap();
    assert_eq!(failed_line["event"]["outcome"], "failure");
    assert_eq!(failed_line["event"]["severity"], 5);
    assert_eq!(
        failed_line["kymo"]["lab_log"]["instance"],
        "kymo-c50-u2-aaaaaa"
    );
    assert_eq!(failed_line["host"]["name"], "NDH Africa");

    // The heartbeat of the last closed minute counts that minute's traffic.
    let beats = of("kymo.health");
    let beat = beats
        .iter()
        .find(|e| e["kymo"]["platform"]["requests"] == 2)
        .expect("the minute with traffic");
    assert_eq!(beat["event"]["action"], "platform_heartbeat");
    assert_eq!(beat["kymo"]["platform"]["server_errors"], 1);
    assert_eq!(beat["event"]["severity"], 5);
    let latest = beats.last().unwrap();
    assert!(
        latest["kymo"]["platform"]["lab_hosts"].is_number(),
        "the latest minute reports lab hosts"
    );
    // Older minutes written after a stop do not carry today's instance counts.
    assert!(beats[0]["kymo"]["platform"]["lab_hosts"].is_null());

    // A cursor from before these streams (four numbers) is still accepted, and the new one has eight.
    let (status, _) = w
        .call("GET", "/siem/events?after=0.0.0.0", Some(&token), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["next"].as_str().unwrap().split('.').count(), 8);
}
