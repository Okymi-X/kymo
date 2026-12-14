//! Who solved a challenge and when: for organizers and referees only, in solve order, one row per
//! participant that completed every part of it.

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

fn app_over(pool: &SqlitePool) -> Router {
    router(AppState::new(pool.clone(), PASSWORD).unwrap())
}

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

async fn admin_token(app: &Router) -> String {
    let (status, body) = call(
        app,
        "POST",
        "/auth/login",
        None,
        Some(json!({ "password": PASSWORD })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    body["token"].as_str().unwrap().to_owned()
}

async fn player(app: &Router, name: &str) -> (String, i64) {
    let (status, body) = call(
        app,
        "POST",
        "/auth/register",
        None,
        Some(json!({ "username": name, "password": PLAYER_PASSWORD })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    (
        body["token"].as_str().unwrap().to_owned(),
        body["user"]["id"].as_i64().unwrap(),
    )
}

#[tokio::test]
async fn staff_see_who_solved_a_challenge_in_order_and_players_do_not() {
    let pool = db::connect("sqlite::memory:").await.unwrap();
    let app = app_over(&pool);
    let admin = admin_token(&app).await;
    let (alice, alice_id) = player(&app, "alice").await;
    let (bob, bob_id) = player(&app, "bobby").await;
    let (_carol, carol_id) = player(&app, "carol").await;
    let (referee, referee_id) = player(&app, "ref").await;
    let (monitor, monitor_id) = player(&app, "mona").await;
    for (id, role) in [(referee_id, "referee"), (monitor_id, "monitor")] {
        let (status, body) = call(
            &app,
            "PUT",
            &format!("/admin/users/{id}"),
            Some(&admin),
            Some(json!({ "role": role })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let (status, e) = call(&app, "POST", "/admin/events", Some(&admin), Some(json!({ "name": "Solvers", "kind": "jeopardy", "mode": "solo", "scoreboard_public": false }))).await;
    assert_eq!(status, StatusCode::CREATED, "{e}");
    let (id, slug) = (
        e["id"].as_i64().unwrap(),
        e["slug"].as_str().unwrap().to_owned(),
    );
    let (_, cat) = call(
        &app,
        "POST",
        &format!("/admin/events/{id}/categories"),
        Some(&admin),
        Some(json!({ "name": "Misc" })),
    )
    .await;
    let (status, warm) = call(
        &app,
        "POST",
        &format!("/admin/events/{id}/challenges"),
        Some(&admin),
        Some(json!({ "category_id": cat["id"], "title": "Warmup", "kind": "flag", "scoring": { "kind": "static", "points": 10 }, "flag": { "kind": "static", "value": "NDH{one}" } })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{warm}");
    let warm = warm["id"].as_i64().unwrap();
    let (_, disk) = call(
        &app,
        "POST",
        &format!("/admin/events/{id}/challenges"),
        Some(&admin),
        Some(json!({ "category_id": cat["id"], "title": "Disk", "kind": "dfir", "scoring": { "kind": "static", "points": 30 } })),
    )
    .await;
    let disk = disk["id"].as_i64().unwrap();
    let (status, items) = call(
        &app,
        "PUT",
        &format!("/admin/challenges/{disk}/items"),
        Some(&admin),
        Some(json!({ "items": [
            { "question": "Which user?", "answer": { "kind": "static", "value": "mallory" }, "points": 10 },
            { "question": "Which host?", "answer": { "kind": "static", "value": "srv1" }, "points": 20 },
        ]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{items}");
    let (q1, q2) = (
        items[0]["id"].as_i64().unwrap(),
        items[1]["id"].as_i64().unwrap(),
    );
    for cid in [warm, disk] {
        call(
            &app,
            "POST",
            &format!("/admin/challenges/{cid}/publish"),
            Some(&admin),
            None,
        )
        .await;
    }
    for user in [alice_id, bob_id, carol_id] {
        call(
            &app,
            "POST",
            &format!("/admin/events/{id}/participants"),
            Some(&admin),
            Some(json!({ "user_id": user })),
        )
        .await;
    }
    sqlx::query("UPDATE event SET state = 'live' WHERE id = ?")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();

    // Alice then Bob solve the warmup; Carol does not. Alice answers both questions, Bob one.
    let flag = |token: &str, value: &str| {
        let (app, token, slug, value) = (
            app.clone(),
            token.to_owned(),
            slug.clone(),
            value.to_owned(),
        );
        async move {
            call(
                &app,
                "POST",
                &format!("/events/{slug}/challenges/{warm}/submit"),
                Some(&token),
                Some(json!({ "flag": value })),
            )
            .await
        }
    };
    let answer = |token: &str, item: i64, value: &str| {
        let (app, token, slug, value) = (
            app.clone(),
            token.to_owned(),
            slug.clone(),
            value.to_owned(),
        );
        async move {
            call(
                &app,
                "POST",
                &format!("/events/{slug}/challenges/{disk}/items/{item}/submit"),
                Some(&token),
                Some(json!({ "flag": value })),
            )
            .await
        }
    };
    assert_eq!(flag(&alice, "NDH{one}").await.0, StatusCode::OK);
    assert_eq!(flag(&bob, "NDH{one}").await.0, StatusCode::OK);
    for (token, item, value) in [
        (&alice, q1, "mallory"),
        (&alice, q2, "srv1"),
        (&bob, q1, "mallory"),
    ] {
        assert_eq!(answer(token, item, value).await.0, StatusCode::OK);
    }
    // Make the order and the times certain: Alice at 1000, Bob at 2000.
    sqlx::query("UPDATE solve SET at = CASE participant_id WHEN ? THEN 1000 ELSE 2000 END WHERE challenge_id = ?").bind(alice_id).bind(warm).execute(&pool).await.unwrap();
    sqlx::query("UPDATE item_solve SET at = CASE item_id WHEN ? THEN 1500 ELSE 1200 END")
        .bind(q2)
        .execute(&pool)
        .await
        .unwrap();

    for staff in [&referee, &monitor, &admin] {
        let (status, list) = call(
            &app,
            "GET",
            &format!("/admin/challenges/{warm}/solvers"),
            Some(staff),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{list}");
        assert_eq!(list["total"], 2);
        assert_eq!(list["items"][0]["name"], "alice");
        assert_eq!(list["items"][0]["position"], 1);
        assert_eq!(list["items"][1]["name"], "bobby");
    }
    let (_, list) = call(
        &app,
        "GET",
        &format!("/admin/challenges/{warm}/solvers"),
        Some(&referee),
        None,
    )
    .await;
    assert_eq!(list["items"][0]["at"], 1000);
    assert_eq!(list["items"][1]["at"], 2000);

    // A DFIR challenge counts only who answered every question, at the time of the last one.
    let (_, list) = call(
        &app,
        "GET",
        &format!("/admin/challenges/{disk}/solvers"),
        Some(&referee),
        None,
    )
    .await;
    assert_eq!(list["total"], 1);
    assert_eq!(list["items"][0]["name"], "alice");
    assert_eq!(list["items"][0]["at"], 1500);

    // Paging is bounded, and a page past the end is empty.
    let (_, list) = call(
        &app,
        "GET",
        &format!("/admin/challenges/{warm}/solvers?per_page=1&page=2"),
        Some(&referee),
        None,
    )
    .await;
    assert_eq!(
        (
            list["total"].as_i64(),
            list["items"].as_array().map(Vec::len),
            list["items"][0]["name"].as_str()
        ),
        (Some(2), Some(1), Some("bobby"))
    );
    let (_, list) = call(
        &app,
        "GET",
        &format!("/admin/challenges/{warm}/solvers?page=9"),
        Some(&referee),
        None,
    )
    .await;
    assert_eq!(list["items"].as_array().map(Vec::len), Some(0));

    // Players and visitors cannot see it, whoever they are.
    for token in [Some(alice.as_str()), Some(bob.as_str())] {
        let (status, _) = call(
            &app,
            "GET",
            &format!("/admin/challenges/{warm}/solvers"),
            token,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    let (status, _) = call(
        &app,
        "GET",
        &format!("/admin/challenges/{warm}/solvers"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // A challenge that does not exist is not found.
    let (status, _) = call(
        &app,
        "GET",
        "/admin/challenges/99999/solvers",
        Some(&referee),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // The player's own list never carries solver names.
    let (_, board) = call(
        &app,
        "GET",
        &format!("/events/{slug}/challenges"),
        Some(&alice),
        None,
    )
    .await;
    assert!(!board.to_string().contains("bobby"));

    // Players only get the list when the organizer ticks the setting, and then only for this
    // event's published challenges.
    let player_url = format!("/events/{slug}/challenges/{warm}/solvers");
    let (status, _) = call(&app, "GET", &player_url, Some(&alice), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_, settings) = call(
        &app,
        "GET",
        &format!("/admin/events/{id}/jeopardy"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(settings["show_solvers"], false);
    let mut on = settings.clone();
    on["show_solvers"] = json!(true);
    let (status, saved) = call(
        &app,
        "PUT",
        &format!("/admin/events/{id}/jeopardy"),
        Some(&admin),
        Some(on),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["show_solvers"], true);
    let (status, list) = call(&app, "GET", &player_url, Some(&alice), None).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(list["total"], 2);
    assert_eq!(list["items"][0]["name"], "alice");
    assert_eq!(list["items"][1]["at"], 2000);
    let (_, board) = call(
        &app,
        "GET",
        &format!("/events/{slug}/challenges"),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(board["event"]["show_solvers"], true);
    // A visitor and a challenge that does not exist stay refused.
    let (status, _) = call(&app, "GET", &player_url, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &app,
        "GET",
        &format!("/events/{slug}/challenges/99999/solvers"),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // A challenge scheduled for later stays hidden, as it is on the board.
    let (status, later) = call(
        &app,
        "POST",
        &format!("/admin/events/{id}/challenges"),
        Some(&admin),
        Some(json!({ "category_id": cat["id"], "title": "Later", "kind": "flag", "release_at": 4_000_000_000_i64, "scoring": { "kind": "static", "points": 10 }, "flag": { "kind": "static", "value": "NDH{later}" } })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{later}");
    let (status, _) = call(
        &app,
        "POST",
        &format!("/admin/challenges/{}/publish", later["id"]),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &app,
        "GET",
        &format!("/events/{slug}/challenges/{}/solvers", later["id"]),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
