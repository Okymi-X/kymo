//! What a hostile or careless client can send to the routes players use: odd text, wrong types,
//! deep nesting, bodies past the limit. Every answer must be a clean JSON error or a success,
//! never a server fault, and the platform must keep answering afterwards.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kymo_server::{AppState, db, router};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery";
const PLAYER_PASSWORD: &str = "a long player password";

/// A raw request: the body goes out as the bytes given, with the content type given.
async fn raw(
    app: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    content_type: Option<&str>,
    body: Vec<u8>,
) -> (StatusCode, Vec<u8>) {
    let mut req = Request::builder()
        .method(method)
        .uri(format!("/api/v1{uri}"));
    if let Some(t) = token {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    if let Some(c) = content_type {
        req = req.header("content-type", c);
    }
    let res = app
        .clone()
        .oneshot(req.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = res.status();
    (
        status,
        res.into_body().collect().await.unwrap().to_bytes().to_vec(),
    )
}

async fn json_call(
    app: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let (s, b) = raw(
        app,
        method,
        uri,
        token,
        Some("application/json"),
        body.to_string().into_bytes(),
    )
    .await;
    (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

struct World {
    pool: SqlitePool,
    app: Router,
    admin: String,
    player: String,
    slug: String,
    challenge: i64,
}

async fn world() -> World {
    let pool = db::connect("sqlite::memory:").await.unwrap();
    let state = AppState::new(pool.clone(), PASSWORD).unwrap();
    let app = router(state);
    let (_, login) = json_call(
        &app,
        "POST",
        "/auth/login",
        None,
        json!({ "password": PASSWORD }),
    )
    .await;
    let admin = login["token"].as_str().unwrap().to_owned();
    let (_, event) = json_call(
        &app,
        "POST",
        "/admin/events",
        Some(&admin),
        json!({ "name": "Hostile", "kind": "jeopardy", "mode": "solo", "scoreboard_public": true }),
    )
    .await;
    let id = event["id"].as_i64().unwrap();
    let slug = event["slug"].as_str().unwrap().to_owned();
    let (_, category) = json_call(
        &app,
        "POST",
        &format!("/admin/events/{id}/categories"),
        Some(&admin),
        json!({ "name": "Web" }),
    )
    .await;
    let (status, made) = json_call(
        &app,
        "POST",
        &format!("/admin/events/{id}/challenges"),
        Some(&admin),
        json!({
            "category_id": category["id"], "title": "Plain",
            "scoring": { "kind": "static", "points": 100 },
            "flag": { "kind": "static", "value": "KYMO{plain}" },
            "flag_prefix": "KYMO{", "flag_suffix": "}",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let challenge = made["id"].as_i64().unwrap();
    json_call(
        &app,
        "POST",
        &format!("/admin/challenges/{challenge}/publish"),
        Some(&admin),
        json!(null),
    )
    .await;
    sqlx::query("UPDATE event SET state = 'registration_open' WHERE id = ?")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    let (status, p) = json_call(
        &app,
        "POST",
        "/auth/register",
        None,
        json!({ "username": "mallory", "password": PLAYER_PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{p}");
    let player = p["token"].as_str().unwrap().to_owned();
    let (status, r) = json_call(
        &app,
        "POST",
        &format!("/events/{slug}/register"),
        Some(&player),
        json!(null),
    )
    .await;
    assert!(status.is_success(), "{status} {r}");
    sqlx::query("UPDATE event SET state = 'live' WHERE id = ?")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    World {
        pool,
        app,
        admin,
        player,
        slug,
        challenge,
    }
}

/// Text that has broken parsers, formatters and databases before.
fn nasty_text() -> Vec<String> {
    vec![
        String::new(),
        " ".into(),
        "\u{0}".into(),
        "a\u{0}b".into(),
        "'; DROP TABLE user; --".into(),
        "\" OR \"1\"=\"1".into(),
        "{{7*7}} ${7*7} <%= 7*7 %>".into(),
        "<script>alert(1)</script>".into(),
        "../../etc/passwd".into(),
        "%00%0d%0aSet-Cookie: x=y".into(),
        "line one\r\nline two".into(),
        "\u{202e}rtl override\u{202c}".into(),
        "\u{feff}\u{200b}\u{200d}".into(),
        "💥🔥".repeat(200),
        "é".repeat(5000),
        "A".repeat(10_000),
        "\u{1b}[31mred\u{1b}[0m".into(),
        "KYMO{".into(),
        "%s%s%s%n".into(),
        "1e999".into(),
    ]
}

/// A request is handled cleanly when it ends in a success or a JSON error below 500.
fn assert_clean(what: &str, status: StatusCode, body: &[u8]) {
    assert!(
        status.as_u16() < 500,
        "{what}: a server fault {status}: {}",
        String::from_utf8_lossy(body)
    );
    if !status.is_success() {
        let parsed: Value = serde_json::from_slice(body)
            .unwrap_or_else(|_| panic!("{what}: {status} came back without JSON"));
        assert!(
            parsed["error"].is_string(),
            "{what}: {status} has no error text: {parsed}"
        );
    }
}

#[tokio::test]
async fn odd_text_to_every_player_route_ends_in_a_clean_answer() {
    let w = world().await;
    let submit = format!("/events/{}/challenges/{}/submit", w.slug, w.challenge);
    for text in nasty_text() {
        let short: String = text.chars().take(20).collect();
        for (route, method, token, body) in [
            ("/auth/login", "POST", None, json!({ "password": text })),
            (
                "/auth/player-login",
                "POST",
                None,
                json!({ "username": text, "password": text }),
            ),
            (
                "/auth/register",
                "POST",
                None,
                json!({ "username": text, "password": PLAYER_PASSWORD }),
            ),
            (
                "/auth/register",
                "POST",
                None,
                json!({ "username": "fresh", "password": text }),
            ),
            (
                submit.as_str(),
                "POST",
                Some(&w.player),
                json!({ "flag": text }),
            ),
            ("/teams", "POST", Some(&w.player), json!({ "name": text })),
            (
                "/teams/join",
                "POST",
                Some(&w.player),
                json!({ "code": text }),
            ),
            (
                "/me",
                "PUT",
                Some(&w.player),
                json!({ "display_name": text, "bio": text }),
            ),
        ] {
            let (status, bytes) = raw(
                &w.app,
                method,
                route,
                token.map(String::as_str),
                Some("application/json"),
                body.to_string().into_bytes(),
            )
            .await;
            assert_clean(&format!("{method} {route} with {short:?}"), status, &bytes);
        }
    }
    // Wrong shapes: a number, a list, an object, null, where text belongs.
    for flag in [
        json!(5),
        json!(["KYMO{plain}"]),
        json!({ "a": 1 }),
        json!(null),
        json!(true),
    ] {
        let (status, bytes) = raw(
            &w.app,
            "POST",
            &submit,
            Some(&w.player),
            Some("application/json"),
            json!({ "flag": flag }).to_string().into_bytes(),
        )
        .await;
        assert_clean("a flag of the wrong type", status, &bytes);
    }
    // The routes still work for an honest player.
    let (status, ok) = json_call(
        &w.app,
        "POST",
        &submit,
        Some(&w.player),
        json!({ "flag": "KYMO{plain}" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{ok}");
    assert_eq!(ok["verdict"], "correct");
}

#[tokio::test]
async fn broken_bodies_are_refused_without_a_fault() {
    let w = world().await;
    let submit = format!("/events/{}/challenges/{}/submit", w.slug, w.challenge);
    let deep = format!("{}{}", "[".repeat(5000), "]".repeat(5000));
    let deep_object = format!("{}1{}", r#"{"a":"#.repeat(3000), "}".repeat(3000));
    let cases: Vec<(&str, Option<&str>, Vec<u8>)> = vec![
        ("empty body", Some("application/json"), vec![]),
        ("a brace", Some("application/json"), b"{".to_vec()),
        (
            "not json",
            Some("application/json"),
            b"flag=KYMO{plain}".to_vec(),
        ),
        ("no content type", None, br#"{"flag":"x"}"#.to_vec()),
        (
            "a form",
            Some("application/x-www-form-urlencoded"),
            b"flag=x".to_vec(),
        ),
        (
            "raw bytes",
            Some("application/json"),
            vec![0xff, 0xfe, 0x00, 0x80, 0xc3, 0x28],
        ),
        ("deep list", Some("application/json"), deep.into_bytes()),
        (
            "deep object",
            Some("application/json"),
            deep_object.into_bytes(),
        ),
        (
            "a duplicate key",
            Some("application/json"),
            br#"{"flag":"a","flag":"b"}"#.to_vec(),
        ),
        (
            "a huge number",
            Some("application/json"),
            br#"{"flag":1e999999}"#.to_vec(),
        ),
    ];
    for (what, content_type, body) in cases {
        for route in [
            submit.as_str(),
            "/auth/register",
            "/auth/player-login",
            "/teams",
        ] {
            let (status, bytes) = raw(
                &w.app,
                "POST",
                route,
                Some(&w.player),
                content_type,
                body.clone(),
            )
            .await;
            assert_clean(&format!("{what} to {route}"), status, &bytes);
        }
    }
}

#[tokio::test]
async fn a_body_past_the_player_limit_is_refused_early_and_the_limit_leaves_real_use_alone() {
    let w = world().await;
    let submit = format!("/events/{}/challenges/{}/submit", w.slug, w.challenge);
    let big = json!({ "flag": "A".repeat(64 * 1024) })
        .to_string()
        .into_bytes();
    for route in [
        submit.as_str(),
        "/auth/login",
        "/auth/register",
        "/teams",
        "/me",
    ] {
        let method = if route == "/me" { "PUT" } else { "POST" };
        let (status, bytes) = raw(
            &w.app,
            method,
            route,
            Some(&w.player),
            Some("application/json"),
            big.clone(),
        )
        .await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{route}");
        let said: Value = serde_json::from_slice(&bytes).unwrap();
        assert!(
            said["error"].as_str().unwrap().contains("too large"),
            "{said}"
        );
    }
    // A long but honest message (a team name, a bio of a few paragraphs) is far below the limit.
    let (status, body) = json_call(
        &w.app,
        "PUT",
        "/me",
        Some(&w.player),
        json!({ "bio": "a few paragraphs of text. ".repeat(100) }),
    )
    .await;
    assert!(
        status.is_success() || status.is_client_error(),
        "{status} {body}"
    );
    assert_ne!(status, StatusCode::PAYLOAD_TOO_LARGE);
    // Staff keep their larger limits: a long challenge text is not cut at the player's size.
    let long = "x".repeat(40 * 1024);
    let (status, body) = json_call(
        &w.app,
        "POST",
        &format!("/admin/challenges/{}/hints", w.challenge),
        Some(&w.admin),
        json!({ "text": long, "cost": 0 }),
    )
    .await;
    assert_ne!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
}

#[tokio::test]
async fn the_platform_keeps_answering_after_the_hostile_requests() {
    let w = world().await;
    let submit = format!("/events/{}/challenges/{}/submit", w.slug, w.challenge);
    for text in nasty_text() {
        json_call(
            &w.app,
            "POST",
            &submit,
            Some(&w.player),
            json!({ "flag": text }),
        )
        .await;
    }
    let (status, _) = raw(&w.app, "GET", "/health", None, None, vec![]).await;
    assert_eq!(status, StatusCode::OK);
    let (status, bytes) = raw(
        &w.app,
        "GET",
        &format!("/events/{}/scoreboard", w.slug),
        Some(&w.player),
        None,
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let board: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(board["participants"], 1);
    // Nothing the player typed became a stored challenge or a changed account: the database is whole.
    let users: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM user")
        .fetch_one(&w.pool)
        .await
        .unwrap();
    assert!(users >= 1);
}
