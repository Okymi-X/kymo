//! The scoreboard is read one page at a time: the first page is the top of the ranking, a page
//! past the end is empty, and a player far down still gets their own place with every page.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kymo_server::{AppState, db, router};
use serde_json::{Value, json};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery";
const PLAYER_PASSWORD: &str = "a long player password";

async fn call(
    app: &Router,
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
    let body = match body {
        Some(v) => {
            req = req.header("content-type", "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn the_scoreboard_comes_in_pages_and_a_player_always_sees_their_own_place() {
    let pool = db::connect("sqlite::memory:").await.unwrap();
    let state = AppState::new(pool.clone(), PASSWORD).unwrap();
    let app = router(state.clone());
    let (_, login) = call(
        &app,
        "POST",
        "/auth/login",
        None,
        Some(json!({ "password": PASSWORD })),
    )
    .await;
    let admin = login["token"].as_str().unwrap().to_owned();
    let (status, event) = call(
        &app,
        "POST",
        "/admin/events",
        Some(&admin),
        Some(json!({ "name": "Pages", "kind": "jeopardy", "mode": "solo", "scoreboard_public": true })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{event}");
    let slug = event["slug"].as_str().unwrap().to_owned();
    sqlx::query("UPDATE event SET state = 'registration_open' WHERE id = ?")
        .bind(event["id"].as_i64().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    state.notify(&slug);
    let mut last = String::new();
    for n in 0..5 {
        let (status, body) = call(
            &app,
            "POST",
            "/auth/register",
            None,
            Some(json!({ "username": format!("player{n}"), "password": PLAYER_PASSWORD })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        last = body["token"].as_str().unwrap().to_owned();
        let (status, b) = call(
            &app,
            "POST",
            &format!("/events/{slug}/register"),
            Some(&last),
            None,
        )
        .await;
        assert!(status.is_success(), "{status} {b}");
    }
    let board = |page: i64, per: i64, token: Option<&str>| {
        let app = app.clone();
        let uri = format!("/events/{slug}/scoreboard?page={page}&per_page={per}");
        let token = token.map(str::to_owned);
        async move { call(&app, "GET", &uri, token.as_deref(), None).await }
    };

    let (status, one) = board(1, 2, Some(&admin)).await;
    assert_eq!(status, StatusCode::OK, "{one}");
    assert_eq!(one["rows"].as_array().unwrap().len(), 2);
    assert_eq!(one["participants"], 5);
    assert_eq!(
        (one["page"].clone(), one["per_page"].clone()),
        (json!(1), json!(2))
    );
    let (_, three) = board(3, 2, Some(&admin)).await;
    assert_eq!(three["rows"].as_array().unwrap().len(), 1);
    let (_, past) = board(4, 2, Some(&admin)).await;
    assert_eq!(past["rows"].as_array().unwrap().len(), 0);
    assert_eq!(
        past["participants"], 5,
        "a page past the end still says how many there are"
    );
    // Nobody is signed in as a player here, so there is no own row.
    assert!(one["mine"].is_null());

    // The last player to register is on a later page, and still sees their own place on the first.
    let (_, mine) = board(1, 2, Some(&last)).await;
    assert_eq!(mine["mine"]["name"], "player4");
    assert!(mine["mine"]["rank"].as_u64().unwrap() >= 1);
    let on_first: Vec<&str> = mine["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert!(!on_first.is_empty());

    // The size is capped and a page below 1 reads as the first.
    let (_, wide) = board(0, 100_000, Some(&admin)).await;
    assert_eq!(wide["per_page"], 100);
    assert_eq!(wide["page"], 1);
    assert_eq!(wide["rows"].as_array().unwrap().len(), 5);
}
