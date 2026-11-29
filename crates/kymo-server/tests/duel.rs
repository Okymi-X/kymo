//! Tournament matches decided by challenges: assignment, answers, partial DFIR credit, one
//! result per side and the bracket result.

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

/// Registers a player and returns (token, user id).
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
async fn challenges_decide_a_solo_match() {
    let pool = db::connect("sqlite::memory:").await.unwrap();
    let app = app_over(&pool);
    let admin = admin_token(&app).await;
    let (alice, _) = player(&app, "alice").await;
    let (bob, _) = player(&app, "bob").await;

    let (status, t) = call(
        &app,
        "POST",
        "/tournaments",
        Some(&admin),
        Some(json!({ "name": "Duel Cup", "format": "single_elimination" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{t}");
    let (tid, event_id, slug) = (
        t["id"].as_i64().unwrap(),
        t["event_id"].as_i64().unwrap(),
        t["slug"].as_str().unwrap().to_owned(),
    );
    sqlx::query("UPDATE event SET mode = 'solo', state = 'registration_open' WHERE id = ?")
        .bind(event_id)
        .execute(&pool)
        .await
        .unwrap();
    for token in [&alice, &bob] {
        let (status, body) = call(
            &app,
            "POST",
            &format!("/events/{slug}/register"),
            Some(token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }

    // Two fixed-point challenges: a flag, and a DFIR challenge with two questions.
    let (_, cat) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/categories"),
        Some(&admin),
        Some(json!({ "name": "Forensics" })),
    )
    .await;
    let cat_id = cat["id"].as_i64().unwrap();
    let make = |title: &str, kind: &str, points: i64, flag: Option<&str>| {
        let mut body = json!({
            "category_id": cat_id, "title": title, "kind": kind,
            "scoring": { "kind": "static", "points": points },
        });
        if let Some(f) = flag {
            body["flag"] = json!({ "kind": "static", "value": f });
        }
        body
    };
    let (status, flag_ch) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/challenges"),
        Some(&admin),
        Some(make("Warmup", "flag", 10, Some("alpha"))),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{flag_ch}");
    let (status, dfir) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/challenges"),
        Some(&admin),
        Some(make("Disk image", "dfir", 30, None)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{dfir}");
    let (flag_id, dfir_id) = (
        flag_ch["id"].as_i64().unwrap(),
        dfir["id"].as_i64().unwrap(),
    );

    // Dynamic points are refused for tournament challenges, and the questions must add up.
    let mut dynamic = make("Dynamic", "flag", 10, Some("x"));
    dynamic["scoring"] =
        json!({ "kind": "dynamic", "initial": 100, "minimum": 10, "decay": 5, "curve": "linear" });
    let (status, _) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/challenges"),
        Some(&admin),
        Some(dynamic),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let items = |second: i64| {
        json!({ "items": [
            { "question": "Which user?", "answer": { "kind": "static", "value": "mallory" }, "points": 10 },
            { "question": "Which hash?", "answer": { "kind": "static", "value": "abc123" }, "points": second },
        ]})
    };
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/admin/challenges/{dfir_id}/items"),
        Some(&admin),
        Some(items(5)),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "items that do not add up to 30 are refused"
    );
    let (status, saved) = call(
        &app,
        "PUT",
        &format!("/admin/challenges/{dfir_id}/items"),
        Some(&admin),
        Some(items(20)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let item_ids: Vec<i64> = saved
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_i64().unwrap())
        .collect();
    for id in [flag_id, dfir_id] {
        let (status, body) = call(
            &app,
            "POST",
            &format!("/admin/challenges/{id}/publish"),
            Some(&admin),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    // Settings, roster from registrations, start.
    let (status, body) = call(
        &app,
        "PUT",
        &format!("/admin/tournaments/{tid}/challenge-settings"),
        Some(&admin),
        Some(json!({ "assignment": "per_match", "solo": 2, "team": 3, "seed": 7, "time_limit": null })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, roster) = call(
        &app,
        "POST",
        &format!("/admin/tournaments/{tid}/roster/from-registrations"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{roster}");
    assert_eq!(roster["teams"].as_array().unwrap().len(), 2);
    assert!(roster["teams"][0]["user_id"].is_i64());
    let (status, started) = call(
        &app,
        "POST",
        &format!("/admin/tournaments/{tid}/start"),
        Some(&admin),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{started}");
    assert!(
        started["teams"][0]["user_id"].is_i64(),
        "links survive the start"
    );

    // The players see their match, with both challenges drawn.
    let (_, mine) = call(
        &app,
        "GET",
        &format!("/tournaments/{slug}/play/mine"),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(mine["matches"], json!([0]));
    let (status, view) = call(
        &app,
        "GET",
        &format!("/tournaments/{slug}/matches/0/play"),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["status"], "open");
    assert_eq!(view["challenges"].as_array().unwrap().len(), 2);
    // Questions are shown, answers never.
    assert!(!view.to_string().contains("mallory"));

    let submit = |token: &str, challenge: i64, value: &str, item: Option<i64>| {
        let uri = format!("/tournaments/{slug}/matches/0/challenges/{challenge}/submit");
        let body = json!({ "value": value, "item_id": item });
        (token.to_owned(), uri, body)
    };
    let send = |req: (String, String, Value)| {
        let app = app.clone();
        async move { call(&app, "POST", &req.1, Some(&req.0), Some(req.2)).await }
    };
    let (status, r) = send(submit(&alice, flag_id, "alpha", None)).await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(
        (r["correct"].as_bool(), r["points"].as_u64()),
        (Some(true), Some(10))
    );
    let (status, _) = send(submit(&alice, flag_id, "alpha", None)).await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a second correct answer never scores twice"
    );
    let (_, r) = send(submit(&alice, dfir_id, "mallory", Some(item_ids[0]))).await;
    assert_eq!(r["points"], 10);
    let (_, r) = send(submit(&alice, dfir_id, "wrong", Some(item_ids[1]))).await;
    assert_eq!(r["correct"], false);
    // A question that is not part of the challenge is refused.
    let (status, _) = send(submit(&alice, dfir_id, "x", Some(999_999))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Someone who is not playing cannot answer or look.
    let (carol, _) = player(&app, "carol").await;
    let (status, _) = call(
        &app,
        "GET",
        &format!("/tournaments/{slug}/matches/0/play"),
        Some(&carol),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Bob answers one flag question wrongly; the match is not over yet.
    let (_, r) = send(submit(&bob, flag_id, "nope", None)).await;
    assert_eq!(r["correct"], false);
    let (_, t) = call(
        &app,
        "GET",
        &format!("/tournaments/{slug}"),
        Some(&admin),
        None,
    )
    .await;
    assert!(t["bracket"]["matches"][0]["score"].is_null());

    // An organizer closes it with what was earned: 20 to 0, alice advances, the series is won.
    let (status, done) = call(
        &app,
        "POST",
        &format!("/admin/tournaments/{tid}/matches/0/finalize"),
        Some(&admin),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done["status"], "final");
    let (_, t) = call(
        &app,
        "GET",
        &format!("/tournaments/{slug}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(t["bracket"]["matches"][0]["score"], json!([20, 0]));
    assert_eq!(t["bracket"]["matches"][0]["winner"], "A");
    assert_eq!(t["status"], "done");
    let (status, _) = send(submit(&bob, flag_id, "alpha", None)).await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a decided match takes no more answers"
    );

    // Every judged answer is kept, with who sent it.
    let (_, staff) = call(
        &app,
        "GET",
        &format!("/admin/tournaments/{tid}/matches/0/duel"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(staff["answers"].as_array().unwrap().len(), 4);
}

/// A full pwn box in a match: two flags, each worth its own points, found once per side.
#[tokio::test]
async fn several_flags_score_one_by_one_in_a_match() {
    let pool = db::connect("sqlite::memory:").await.unwrap();
    let app = app_over(&pool);
    let admin = admin_token(&app).await;
    let (alice, _) = player(&app, "alice").await;
    let (bob, _) = player(&app, "bob").await;
    let (_, t) = call(
        &app,
        "POST",
        "/tournaments",
        Some(&admin),
        Some(json!({ "name": "Pwn Cup", "format": "single_elimination" })),
    )
    .await;
    let (tid, event_id, slug) = (
        t["id"].as_i64().unwrap(),
        t["event_id"].as_i64().unwrap(),
        t["slug"].as_str().unwrap().to_owned(),
    );
    sqlx::query("UPDATE event SET mode = 'solo', state = 'registration_open' WHERE id = ?")
        .bind(event_id)
        .execute(&pool)
        .await
        .unwrap();
    for token in [&alice, &bob] {
        call(
            &app,
            "POST",
            &format!("/events/{slug}/register"),
            Some(token),
            None,
        )
        .await;
    }
    let (_, cat) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/categories"),
        Some(&admin),
        Some(json!({ "name": "Pwn" })),
    )
    .await;
    let (status, ch) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/challenges"),
        Some(&admin),
        Some(json!({
            "category_id": cat["id"], "title": "Box", "kind": "flag",
            "scoring": { "kind": "static", "points": 4 },
            "flag_mode": "static",
            "flags": [
                { "name": "user", "value": "user_flag", "weight": 1 },
                { "name": "root", "value": "root_flag", "weight": 3 },
            ],
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{ch}");
    let cid = ch["id"].as_i64().unwrap();
    call(
        &app,
        "POST",
        &format!("/admin/challenges/{cid}/publish"),
        Some(&admin),
        None,
    )
    .await;
    call(
        &app,
        "PUT",
        &format!("/admin/tournaments/{tid}/challenge-settings"),
        Some(&admin),
        Some(json!({ "assignment": "per_match", "solo": 1, "team": 1, "seed": 1, "time_limit": null })),
    )
    .await;
    call(
        &app,
        "POST",
        &format!("/admin/tournaments/{tid}/roster/from-registrations"),
        Some(&admin),
        None,
    )
    .await;
    call(
        &app,
        "POST",
        &format!("/admin/tournaments/{tid}/start"),
        Some(&admin),
        Some(json!({})),
    )
    .await;

    let (_, view) = call(
        &app,
        "GET",
        &format!("/tournaments/{slug}/matches/0/play"),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(view["challenges"][0]["points"], 4);
    assert_eq!(view["challenges"][0]["flags"], json!([2, 0]));
    assert!(!view.to_string().contains("root_flag"));

    let submit = |token: &str, value: &str| {
        let app = app.clone();
        let token = token.to_owned();
        let uri = format!("/tournaments/{slug}/matches/0/challenges/{cid}/submit");
        let body = json!({ "value": value });
        async move { call(&app, "POST", &uri, Some(&token), Some(body)).await }
    };
    let (_, r) = submit(&alice, "user_flag").await;
    assert_eq!(
        (r["correct"].as_bool(), r["points"].as_u64()),
        (Some(true), Some(1))
    );
    let (status, _) = submit(&alice, "user_flag").await;
    assert_eq!(status, StatusCode::CONFLICT, "a flag scores once per side");
    let (_, r) = submit(&alice, "root_flag").await;
    assert_eq!(
        (r["correct"].as_bool(), r["points"].as_u64()),
        (Some(true), Some(3))
    );
    let (_, r) = submit(&bob, "user_flag").await;
    assert_eq!(r["points"], 1, "the other side scores the same flag too");
    let (_, r) = submit(&bob, "guess").await;
    assert_eq!(r["correct"], false);

    let (_, view) = call(
        &app,
        "GET",
        &format!("/tournaments/{slug}/matches/0/play"),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(view["challenges"][0]["flags"], json!([2, 2]));
    assert_eq!(view["challenges"][0]["solved"], true);
    let (status, done) = call(
        &app,
        "POST",
        &format!("/admin/tournaments/{tid}/matches/0/finalize"),
        Some(&admin),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{done}");
    let (_, t) = call(
        &app,
        "GET",
        &format!("/tournaments/{slug}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(t["bracket"]["matches"][0]["score"], json!([4, 1]));
}

/// In a match a challenge that requires another one is locked for a side until that side solves
/// the parent. A side that can no longer solve the parent no longer keeps the match waiting for
/// the child either.
#[tokio::test]
async fn a_locked_challenge_opens_in_a_match_once_its_parent_is_solved() {
    let pool = db::connect("sqlite::memory:").await.unwrap();
    let app = app_over(&pool);
    let admin = admin_token(&app).await;
    let (alice, _) = player(&app, "alice").await;
    let (bob, _) = player(&app, "bob").await;
    let (status, t) = call(
        &app,
        "POST",
        "/tournaments",
        Some(&admin),
        Some(json!({ "name": "Chain Cup", "format": "single_elimination" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{t}");
    let (tid, event_id, slug) = (
        t["id"].as_i64().unwrap(),
        t["event_id"].as_i64().unwrap(),
        t["slug"].as_str().unwrap().to_owned(),
    );
    sqlx::query("UPDATE event SET mode = 'solo', state = 'registration_open' WHERE id = ?")
        .bind(event_id)
        .execute(&pool)
        .await
        .unwrap();
    for token in [&alice, &bob] {
        let (status, body) = call(
            &app,
            "POST",
            &format!("/events/{slug}/register"),
            Some(token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let (_, cat) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/categories"),
        Some(&admin),
        Some(json!({ "name": "Pwn" })),
    )
    .await;
    let cat_id = cat["id"].as_i64().unwrap();
    let create = |body: Value| {
        let app = app.clone();
        let admin = admin.clone();
        async move {
            let (status, made) = call(
                &app,
                "POST",
                &format!("/admin/events/{event_id}/challenges"),
                Some(&admin),
                Some(body),
            )
            .await;
            assert_eq!(status, StatusCode::CREATED, "{made}");
            made["id"].as_i64().unwrap()
        }
    };
    let first = create(json!({
        "category_id": cat_id, "title": "Foothold", "description": "get in",
        "scoring": { "kind": "static", "points": 10 },
        "flag": { "kind": "static", "value": "alpha" }, "max_attempts": 1,
    }))
    .await;
    let second = create(json!({
        "category_id": cat_id, "title": "Root", "description": "go further",
        "scoring": { "kind": "static", "points": 20 },
        "flag": { "kind": "static", "value": "beta" }, "requires_challenge_id": first,
    }))
    .await;
    for id in [first, second] {
        let (status, body) = call(
            &app,
            "POST",
            &format!("/admin/challenges/{id}/publish"),
            Some(&admin),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    for (method, uri, body) in [
        (
            "PUT",
            format!("/admin/tournaments/{tid}/challenge-settings"),
            Some(
                json!({ "assignment": "per_match", "solo": 2, "team": 2, "seed": 1, "time_limit": null }),
            ),
        ),
        (
            "POST",
            format!("/admin/tournaments/{tid}/roster/from-registrations"),
            None,
        ),
        (
            "POST",
            format!("/admin/tournaments/{tid}/start"),
            Some(json!({})),
        ),
    ] {
        let (status, reply) = call(&app, method, &uri, Some(&admin), body).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {reply}");
    }

    let view = |token: &str| {
        let app = app.clone();
        let token = token.to_owned();
        let slug = slug.clone();
        async move {
            let (status, v) = call(
                &app,
                "GET",
                &format!("/tournaments/{slug}/matches/0/play"),
                Some(&token),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{v}");
            v
        }
    };
    let challenge = |v: &Value, id: i64| {
        v["challenges"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == id)
            .cloned()
            .unwrap()
    };
    let v = view(&alice).await;
    assert_eq!(v["status"], "open");
    let root = challenge(&v, second);
    assert_eq!(root["locked"], true);
    assert_eq!(root["requires"], "Foothold");
    assert_eq!(root["description"], "", "a locked challenge keeps its text");
    assert_eq!(challenge(&v, first)["locked"], false);

    let submit = |token: &str, id: i64, value: &str| {
        let app = app.clone();
        let token = token.to_owned();
        let value = value.to_owned();
        let uri = format!("/tournaments/{slug}/matches/0/challenges/{id}/submit");
        async move {
            call(
                &app,
                "POST",
                &uri,
                Some(&token),
                Some(json!({ "value": value, "item_id": null })),
            )
            .await
        }
    };
    let (status, r) = submit(&alice, second, "beta").await;
    assert_eq!(status, StatusCode::CONFLICT, "{r}");
    assert!(r["error"].to_string().contains("Foothold"), "{r}");
    let (status, r) = submit(&alice, first, "alpha").await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["correct"], true);
    let v = view(&alice).await;
    assert_eq!(challenge(&v, second)["locked"], false);
    assert_eq!(challenge(&v, second)["description"], "go further");
    // Bob's side has not solved the parent: the child stays locked for him alone.
    assert_eq!(challenge(&view(&bob).await, second)["locked"], true);
    let (status, r) = submit(&alice, second, "beta").await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["finished"], false, "bob can still answer");

    // Bob burns his only attempt on the parent: he can never reach the child, so nothing is
    // left to wait for and the match ends on what was earned.
    let (status, r) = submit(&bob, first, "wrong").await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["correct"], false);
    assert_eq!(r["finished"], true, "{r}");
    let (_, t) = call(
        &app,
        "GET",
        &format!("/tournaments/{slug}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(t["bracket"]["matches"][0]["score"], json!([30, 0]));

    // What was played in a match stays on record: it cannot be deleted, only retired. A challenge
    // no match ever drew can go.
    let spare = create(json!({
        "category_id": cat_id, "title": "Spare", "scoring": { "kind": "static", "points": 5 },
        "flag": { "kind": "static", "value": "gamma" },
    }))
    .await;
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/admin/challenges/{first}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body["error"].to_string().contains("match"), "{body}");
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/admin/challenges/{spare}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

/// Both players count down from the moment the first of them opens the match, not from the
/// first answer.
#[tokio::test]
async fn the_match_clock_starts_when_a_player_opens_it_and_is_the_same_for_both() {
    let pool = db::connect("sqlite::memory:").await.unwrap();
    let app = app_over(&pool);
    let admin = admin_token(&app).await;
    let (alice, _) = player(&app, "alice").await;
    let (bob, _) = player(&app, "bob").await;
    let (_, t) = call(
        &app,
        "POST",
        "/tournaments",
        Some(&admin),
        Some(json!({ "name": "Clock Cup", "format": "single_elimination" })),
    )
    .await;
    let (tid, event_id, slug) = (
        t["id"].as_i64().unwrap(),
        t["event_id"].as_i64().unwrap(),
        t["slug"].as_str().unwrap().to_owned(),
    );
    sqlx::query("UPDATE event SET mode = 'solo', state = 'registration_open' WHERE id = ?")
        .bind(event_id)
        .execute(&pool)
        .await
        .unwrap();
    for token in [&alice, &bob] {
        call(
            &app,
            "POST",
            &format!("/events/{slug}/register"),
            Some(token),
            None,
        )
        .await;
    }
    let (_, cat) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/categories"),
        Some(&admin),
        Some(json!({ "name": "Misc" })),
    )
    .await;
    let (_, ch) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/challenges"),
        Some(&admin),
        Some(json!({
            "category_id": cat["id"], "title": "Flag", "kind": "flag",
            "scoring": { "kind": "static", "points": 10 },
            "flag": { "kind": "static", "value": "alpha" },
        })),
    )
    .await;
    let cid = ch["id"].as_i64().unwrap();
    call(
        &app,
        "POST",
        &format!("/admin/challenges/{cid}/publish"),
        Some(&admin),
        None,
    )
    .await;
    let (status, body) = call(
        &app,
        "PUT",
        &format!("/admin/tournaments/{tid}/challenge-settings"),
        Some(&admin),
        Some(json!({ "assignment": "per_match", "solo": 1, "team": 1, "seed": 1, "time_limit": 600 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    call(
        &app,
        "POST",
        &format!("/admin/tournaments/{tid}/roster/from-registrations"),
        Some(&admin),
        None,
    )
    .await;
    call(
        &app,
        "POST",
        &format!("/admin/tournaments/{tid}/start"),
        Some(&admin),
        Some(json!({})),
    )
    .await;

    let play = format!("/tournaments/{slug}/matches/0/play");
    // Nobody has answered: the clock runs as soon as alice opens the match.
    let (status, a) = call(&app, "GET", &play, Some(&alice), None).await;
    assert_eq!(status, StatusCode::OK, "{a}");
    assert!(a["closes_at"].is_i64(), "{a}");
    // Bob sees the same end, and opening it again does not move it.
    let (_, b) = call(&app, "GET", &play, Some(&bob), None).await;
    assert_eq!(b["closes_at"], a["closes_at"]);
    let (_, again) = call(&app, "GET", &play, Some(&alice), None).await;
    assert_eq!(again["closes_at"], a["closes_at"]);
    // An answer does not restart it either.
    call(
        &app,
        "POST",
        &format!("/tournaments/{slug}/matches/0/challenges/{cid}/submit"),
        Some(&bob),
        Some(json!({ "value": "nope" })),
    )
    .await;
    let (_, after) = call(&app, "GET", &play, Some(&bob), None).await;
    assert_eq!(after["closes_at"], a["closes_at"]);
}

/// Rounds started by hand: nothing to see or answer until an organizer or a referee starts the
/// round, then every side counts down from that moment; in a race the first side to solve
/// everything wins at once.
#[tokio::test]
async fn a_round_started_by_hand_opens_every_match_at_once_and_a_race_ends_at_the_first_capture() {
    let pool = db::connect("sqlite::memory:").await.unwrap();
    let app = app_over(&pool);
    let admin = admin_token(&app).await;
    let (alice, _) = player(&app, "alice").await;
    let (bob, _) = player(&app, "bob").await;
    // An organizer with an account, to hear the organizer notices.
    let (boss, _) = player(&app, "boss").await;
    sqlx::query("UPDATE user SET role = 'admin' WHERE username = 'boss'")
        .execute(&pool)
        .await
        .unwrap();
    let (_, t) = call(
        &app,
        "POST",
        "/tournaments",
        Some(&admin),
        Some(json!({ "name": "Round Cup", "format": "single_elimination" })),
    )
    .await;
    let (tid, event_id, slug) = (
        t["id"].as_i64().unwrap(),
        t["event_id"].as_i64().unwrap(),
        t["slug"].as_str().unwrap().to_owned(),
    );
    sqlx::query("UPDATE event SET mode = 'solo', state = 'registration_open' WHERE id = ?")
        .bind(event_id)
        .execute(&pool)
        .await
        .unwrap();
    for token in [&alice, &bob] {
        call(
            &app,
            "POST",
            &format!("/events/{slug}/register"),
            Some(token),
            None,
        )
        .await;
    }
    let (_, cat) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/categories"),
        Some(&admin),
        Some(json!({ "name": "Misc" })),
    )
    .await;
    let (_, ch) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/challenges"),
        Some(&admin),
        Some(json!({
            "category_id": cat["id"], "title": "Secret title", "kind": "flag",
            "scoring": { "kind": "static", "points": 10 },
            "flag": { "kind": "static", "value": "alpha" },
        })),
    )
    .await;
    let cid = ch["id"].as_i64().unwrap();
    call(
        &app,
        "POST",
        &format!("/admin/challenges/{cid}/publish"),
        Some(&admin),
        None,
    )
    .await;
    let settings = format!("/admin/tournaments/{tid}/challenge-settings");
    let (status, _) = call(
        &app,
        "PUT",
        &settings,
        Some(&admin),
        Some(json!({ "assignment": "per_match", "solo": 1, "team": 1, "time_limit": null, "round_start": "manual" })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "a round started by hand needs a duration"
    );
    let (status, saved) = call(
        &app,
        "PUT",
        &settings,
        Some(&admin),
        Some(json!({ "assignment": "per_match", "solo": 1, "team": 1, "time_limit": 1800, "round_start": "manual", "win": "race" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["challenges"]["round_start"], "manual");
    assert_eq!(saved["challenges"]["win"], "race");
    call(
        &app,
        "POST",
        &format!("/admin/tournaments/{tid}/roster/from-registrations"),
        Some(&admin),
        None,
    )
    .await;
    call(
        &app,
        "POST",
        &format!("/admin/tournaments/{tid}/start"),
        Some(&admin),
        Some(json!({})),
    )
    .await;

    let kinds = |list: &Value| -> Vec<String> {
        list["notices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["kind"].as_str().unwrap().to_owned())
            .collect()
    };
    let (_, inbox) = call(&app, "GET", "/me/notices", Some(&boss), None).await;
    assert!(kinds(&inbox).contains(&"round_ready".to_owned()), "{inbox}");
    // The organizer signed in with the server password has no account and hears it too.
    let (_, inbox) = call(&app, "GET", "/me/notices", Some(&admin), None).await;
    assert!(kinds(&inbox).contains(&"round_ready".to_owned()), "{inbox}");
    let (_, users) = call(&app, "GET", "/admin/users?q=organizer", Some(&admin), None).await;
    assert_eq!(
        users["total"], 0,
        "the built-in organizer account is not listed: {users}"
    );

    // Before the round starts: the duration is known, the challenges and the clock are not.
    let play = format!("/tournaments/{slug}/matches/0/play");
    let (status, v) = call(&app, "GET", &play, Some(&alice), None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["status"], "waiting_round");
    assert_eq!(v["duration"], 1800);
    assert_eq!(v["round"]["number"], 1);
    assert!(v["closes_at"].is_null());
    assert_eq!(v["challenges"], json!([]));
    assert!(!v.to_string().contains("Secret title"));
    let submit = format!("/tournaments/{slug}/matches/0/challenges/{cid}/submit");
    let (status, body) = call(
        &app,
        "POST",
        &submit,
        Some(&alice),
        Some(json!({ "value": "alpha" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body.to_string().contains("has not started"), "{body}");

    // A referee token for this tournament starts the round.
    let (_, minted) = call(
        &app,
        "POST",
        "/admin/tokens",
        Some(&admin),
        Some(json!({ "label": "ref", "tournaments": [tid] })),
    )
    .await;
    let referee = minted["token"].as_str().unwrap().to_owned();
    let start = format!("/admin/tournaments/{tid}/rounds/start");
    let round = json!({ "stage": "winners", "round": 1 });
    let (status, started) = call(&app, "POST", &start, Some(&referee), Some(round.clone())).await;
    assert_eq!(status, StatusCode::OK, "{started}");
    assert_eq!(started["round_starts"][0]["round"], 1);
    let (status, _) = call(&app, "POST", &start, Some(&admin), Some(round)).await;
    assert_eq!(status, StatusCode::CONFLICT, "a round starts once");

    // Both players hear it, as a banner with the time they have.
    for token in [&alice, &bob] {
        let (_, inbox) = call(&app, "GET", "/me/notices", Some(token), None).await;
        let n = &inbox["notices"][0];
        assert_eq!(n["kind"], "round_started", "{inbox}");
        assert!(n["body"].as_str().unwrap().contains("30 minutes"), "{n}");
        let (_, banners) = call(&app, "GET", "/me/banners", Some(token), None).await;
        assert!(
            banners.to_string().contains("Round 1 has started"),
            "{banners}"
        );
    }

    // Both sides now count down to the same end, and see the challenge.
    let (_, a) = call(&app, "GET", &play, Some(&alice), None).await;
    let (_, b) = call(&app, "GET", &play, Some(&bob), None).await;
    assert_eq!(a["status"], "open");
    assert!(a["closes_at"].is_i64());
    assert_eq!(a["closes_at"], b["closes_at"]);
    assert_eq!(
        a["closes_at"].as_i64().unwrap() - a["round"]["started_at"].as_i64().unwrap(),
        1800
    );
    assert_eq!(a["challenges"].as_array().unwrap().len(), 1);

    // A race: alice captures the flag first and wins at once, without waiting for bob.
    let (status, r) = call(
        &app,
        "POST",
        &submit,
        Some(&alice),
        Some(json!({ "value": "alpha" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    let (_, t) = call(
        &app,
        "GET",
        &format!("/tournaments/{slug}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(t["bracket"]["matches"][0]["winner"], "A");
    assert_eq!(t["bracket"]["matches"][0]["score"], json!([10, 0]));
    // A match that ends on its own tells both sides the result.
    let (_, inbox) = call(&app, "GET", "/me/notices", Some(&bob), None).await;
    assert!(
        kinds(&inbox).contains(&"match_result".to_owned()),
        "{inbox}"
    );
    // The round banner leaves with the result.
    let (_, banners) = call(&app, "GET", "/me/banners", Some(&bob), None).await;
    assert!(
        !banners.to_string().contains("Round 1 has started"),
        "{banners}"
    );
}

/// Switching a running tournament from automatic rounds to rounds started by hand: the round under
/// way keeps going (same clock, its other matches still open), the next round waits.
#[tokio::test]
async fn switching_to_rounds_started_by_hand_keeps_the_round_under_way_going() {
    let pool = db::connect("sqlite::memory:").await.unwrap();
    let app = app_over(&pool);
    let admin = admin_token(&app).await;
    let mut players = Vec::new();
    for name in ["ann", "ben", "cat", "dan"] {
        players.push(player(&app, name).await.0);
    }
    let (_, t) = call(
        &app,
        "POST",
        "/tournaments",
        Some(&admin),
        Some(json!({ "name": "Switch Cup", "format": "single_elimination" })),
    )
    .await;
    let (tid, event_id, slug) = (
        t["id"].as_i64().unwrap(),
        t["event_id"].as_i64().unwrap(),
        t["slug"].as_str().unwrap().to_owned(),
    );
    sqlx::query("UPDATE event SET mode = 'solo', state = 'registration_open' WHERE id = ?")
        .bind(event_id)
        .execute(&pool)
        .await
        .unwrap();
    for token in &players {
        call(
            &app,
            "POST",
            &format!("/events/{slug}/register"),
            Some(token),
            None,
        )
        .await;
    }
    let (_, cat) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/categories"),
        Some(&admin),
        Some(json!({ "name": "Misc" })),
    )
    .await;
    let (_, ch) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/challenges"),
        Some(&admin),
        Some(json!({
            "category_id": cat["id"], "title": "One", "kind": "flag",
            "scoring": { "kind": "static", "points": 10 },
            "flag": { "kind": "static", "value": "alpha" },
        })),
    )
    .await;
    let cid = ch["id"].as_i64().unwrap();
    call(
        &app,
        "POST",
        &format!("/admin/challenges/{cid}/publish"),
        Some(&admin),
        None,
    )
    .await;
    let settings = format!("/admin/tournaments/{tid}/challenge-settings");
    call(
        &app,
        "PUT",
        &settings,
        Some(&admin),
        Some(json!({ "assignment": "per_match", "solo": 1, "team": 1, "time_limit": 1800 })),
    )
    .await;
    call(
        &app,
        "POST",
        &format!("/admin/tournaments/{tid}/roster/from-registrations"),
        Some(&admin),
        None,
    )
    .await;
    call(
        &app,
        "POST",
        &format!("/admin/tournaments/{tid}/start"),
        Some(&admin),
        Some(json!({})),
    )
    .await;

    // Who plays which first round match.
    let mut seat: Vec<(usize, String)> = Vec::new();
    for token in &players {
        for m in 0..2 {
            let (_, v) = call(
                &app,
                "GET",
                &format!("/tournaments/{slug}/matches/{m}/play"),
                Some(token),
                None,
            )
            .await;
            if !v["you"].is_null() {
                seat.push((m, token.clone()));
                break;
            }
        }
    }
    // Only match 0 has been opened (its two players looked at it above, and so did match 1's).
    let first = seat.iter().find(|(m, _)| *m == 0).unwrap().1.clone();
    let (_, before) = call(
        &app,
        "GET",
        &format!("/tournaments/{slug}/matches/0/play"),
        Some(&first),
        None,
    )
    .await;
    assert_eq!(before["status"], "open");

    let (status, saved) = call(
        &app,
        "PUT",
        &settings,
        Some(&admin),
        Some(json!({ "assignment": "per_match", "solo": 1, "team": 1, "time_limit": 1800, "round_start": "manual", "win": "race" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(
        saved["round_starts"].as_array().unwrap().len(),
        1,
        "round 1 is under way: {saved}"
    );
    // The players of a tournament already under way are told their next match waits for a signal.
    let (_, inbox) = call(&app, "GET", "/me/notices", Some(&first), None).await;
    assert!(
        inbox["notices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["kind"] == "rounds_by_hand"),
        "{inbox}"
    );

    // Round 1 carries on with the same clock.
    let (_, after) = call(
        &app,
        "GET",
        &format!("/tournaments/{slug}/matches/0/play"),
        Some(&first),
        None,
    )
    .await;
    assert_eq!(after["status"], "open");
    assert_eq!(after["closes_at"], before["closes_at"]);

    // Both round 1 matches are won by a capture; the final then waits for the organizer.
    for m in 0..2 {
        let token = &seat.iter().find(|(x, _)| *x == m).unwrap().1;
        let (status, r) = call(
            &app,
            "POST",
            &format!("/tournaments/{slug}/matches/{m}/challenges/{cid}/submit"),
            Some(token),
            Some(json!({ "value": "alpha" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{r}");
    }
    let winner = &seat.iter().find(|(x, _)| *x == 0).unwrap().1;
    let (_, final_view) = call(
        &app,
        "GET",
        &format!("/tournaments/{slug}/matches/2/play"),
        Some(winner),
        None,
    )
    .await;
    assert_eq!(final_view["status"], "waiting_round", "{final_view}");
    assert_eq!(final_view["round"]["number"], 2);
}

/// Starting a round before anyone opened a match draws its challenges then and there. That used to
/// take the write lock a second time inside the start and hang the platform.
#[tokio::test]
async fn a_round_started_before_any_match_was_opened_draws_its_challenges_and_returns() {
    let pool = db::connect("sqlite::memory:").await.unwrap();
    let app = app_over(&pool);
    let admin = admin_token(&app).await;
    let (alice, _) = player(&app, "alice").await;
    let (bob, _) = player(&app, "bob").await;
    let (_, t) = call(
        &app,
        "POST",
        "/tournaments",
        Some(&admin),
        Some(json!({ "name": "Cold Cup", "format": "single_elimination" })),
    )
    .await;
    let (tid, event_id, slug) = (
        t["id"].as_i64().unwrap(),
        t["event_id"].as_i64().unwrap(),
        t["slug"].as_str().unwrap().to_owned(),
    );
    sqlx::query("UPDATE event SET mode = 'solo', state = 'registration_open' WHERE id = ?")
        .bind(event_id)
        .execute(&pool)
        .await
        .unwrap();
    for token in [&alice, &bob] {
        call(
            &app,
            "POST",
            &format!("/events/{slug}/register"),
            Some(token),
            None,
        )
        .await;
    }
    let (_, cat) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/categories"),
        Some(&admin),
        Some(json!({ "name": "Misc" })),
    )
    .await;
    let (_, ch) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/challenges"),
        Some(&admin),
        Some(json!({
            "category_id": cat["id"], "title": "Cold", "kind": "flag",
            "scoring": { "kind": "static", "points": 10 },
            "flag": { "kind": "static", "value": "alpha" },
        })),
    )
    .await;
    let cid = ch["id"].as_i64().unwrap();
    call(
        &app,
        "POST",
        &format!("/admin/challenges/{cid}/publish"),
        Some(&admin),
        None,
    )
    .await;
    {
        let assignment = "per_round";
        let (status, saved) = call(
            &app,
            "PUT",
            &format!("/admin/tournaments/{tid}/challenge-settings"),
            Some(&admin),
            Some(json!({ "assignment": assignment, "solo": 1, "team": 1, "time_limit": 600, "round_start": "manual" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{saved}");
    }
    call(
        &app,
        "POST",
        &format!("/admin/tournaments/{tid}/roster/from-registrations"),
        Some(&admin),
        None,
    )
    .await;
    call(
        &app,
        "POST",
        &format!("/admin/tournaments/{tid}/start"),
        Some(&admin),
        Some(json!({})),
    )
    .await;

    // Nobody has opened match 0, so the start draws its challenges.
    let start = format!("/admin/tournaments/{tid}/rounds/start");
    let body = json!({ "stage": "winners", "round": 1 });
    let (status, out) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        call(&app, "POST", &start, Some(&admin), Some(body.clone())),
    )
    .await
    .expect("starting the round must not hang");
    assert_eq!(status, StatusCode::OK, "{out}");
    // The platform still answers, and a second start is refused rather than repeated.
    let (status, again) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        call(&app, "POST", &start, Some(&admin), Some(body)),
    )
    .await
    .expect("a second start must not hang");
    assert_eq!(status, StatusCode::CONFLICT, "{again}");
    let (status, v) = call(
        &app,
        "GET",
        &format!("/tournaments/{slug}/matches/0/play"),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["challenges"].as_array().map(Vec::len), Some(1), "{v}");
    assert!(
        v["closes_at"].as_i64().is_some(),
        "the round's clock runs: {v}"
    );
    let (_, inbox) = call(&app, "GET", "/me/notices", Some(&bob), None).await;
    assert!(inbox.to_string().contains("round_started"), "{inbox}");
}
