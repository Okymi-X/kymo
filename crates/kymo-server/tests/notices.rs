//! Notices: the one producer (recipients, team fan out, dedupe), the inbox routes (own notices
//! only), the live stream and its resume, banners, and organizer announcements.

use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kymo_core::Permission;
use kymo_server::notify::{self, NoticeSpec, Recipients, Severity};
use kymo_server::{AppState, db, router};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery";
const PLAYER_PASSWORD: &str = "a long player password";

async fn setup() -> (SqlitePool, AppState, Router) {
    let pool = db::connect("sqlite::memory:").await.unwrap();
    let state = AppState::new(pool.clone(), PASSWORD).unwrap();
    let app = router(state.clone());
    (pool, state, app)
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

async fn event(app: &Router, admin: &str, mode: &str) -> (i64, String) {
    let (status, e) = call(
        app,
        "POST",
        "/admin/events",
        Some(admin),
        Some(json!({ "name": format!("{mode} Cup"), "kind": "jeopardy", "mode": mode })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{e}");
    (
        e["id"].as_i64().unwrap(),
        e["slug"].as_str().unwrap().to_owned(),
    )
}

async fn add_participant(app: &Router, admin: &str, event_id: i64, body: Value) {
    let (status, out) = call(
        app,
        "POST",
        &format!("/admin/events/{event_id}/participants"),
        Some(admin),
        Some(body),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{out}");
}

async fn inbox(app: &Router, token: &str) -> Vec<Value> {
    let (status, body) = call(app, "GET", "/me/notices", Some(token), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["notices"].as_array().unwrap().clone()
}

fn kinds(notices: &[Value]) -> Vec<&str> {
    notices
        .iter()
        .map(|n| n["kind"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn one_producer_resolves_recipients_fans_out_teams_and_dedupes() {
    let (pool, state, app) = setup().await;
    let admin = admin_token(&app).await;
    let (alice, alice_id) = player(&app, "alice").await;
    let (bob, bob_id) = player(&app, "bob").await;
    let (carol, carol_id) = player(&app, "carol").await;

    // A team: alice creates it, bob joins. Alice hears about the new member, bob does not.
    let (status, team) = call(
        &app,
        "POST",
        "/teams",
        Some(&alice),
        Some(json!({ "name": "Red" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{team}");
    let team_id = team["id"].as_i64().unwrap();
    let code = team["invite_code"].as_str().unwrap().to_owned();
    let (status, _) = call(
        &app,
        "POST",
        "/teams/join",
        Some(&bob),
        Some(json!({ "invite_code": code })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(kinds(&inbox(&app, &alice).await), ["team_joined"]);
    assert!(inbox(&app, &bob).await.is_empty());

    // A team notice writes one row per member.
    let spec = || {
        NoticeSpec::new("solve_revoked", Severity::Warning)
            .param("event", "Cup")
            .dedupe("revoke:1")
    };
    let first = notify::deliver(&state, Recipients::Team(team_id), spec())
        .await
        .unwrap();
    assert_eq!(first.len(), 2);
    // A burst on the same cause stays one unread notice per member, with a count.
    notify::deliver(&state, Recipients::Team(team_id), spec())
        .await
        .unwrap();
    notify::deliver(
        &state,
        Recipients::Team(team_id),
        spec().data(json!({ "count": 8 })),
    )
    .await
    .unwrap();
    for token in [&alice, &bob] {
        let list = inbox(&app, token).await;
        let revoked: Vec<&Value> = list
            .iter()
            .filter(|n| n["kind"] == "solve_revoked")
            .collect();
        assert_eq!(revoked.len(), 1, "{list:?}");
        assert_eq!(revoked[0]["data"]["count"], 10);
        assert!(
            revoked[0]["body"]
                .as_str()
                .unwrap()
                .contains("10 of your solves"),
            "{}",
            revoked[0]["body"]
        );
    }
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM notice WHERE kind = 'solve_revoked'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 2);

    // Once read, the same cause starts a new notice.
    let (status, _) = call(&app, "POST", "/me/notices/read-all", Some(&alice), None).await;
    assert_eq!(status, StatusCode::OK);
    notify::deliver(&state, Recipients::User(alice_id), spec())
        .await
        .unwrap();
    let list = inbox(&app, &alice).await;
    let revoked: Vec<&Value> = list
        .iter()
        .filter(|n| n["kind"] == "solve_revoked")
        .collect();
    assert_eq!(revoked.len(), 2);
    assert_eq!(revoked[0]["data"]["count"], 1);

    // A set of users skips unknown ids and duplicates; Except removes one member.
    let ids = notify::deliver(
        &state,
        Recipients::Users(vec![carol_id, alice_id, carol_id, 999_999]),
        NoticeSpec::new("rules_changed", Severity::Info).param("event", "Cup"),
    )
    .await
    .unwrap();
    assert_eq!(ids.len(), 2);
    let ids = notify::deliver(
        &state,
        Recipients::Team(team_id).except(bob_id),
        NoticeSpec::new("team_captain_changed", Severity::Info).param("team", "Red"),
    )
    .await
    .unwrap();
    assert_eq!(ids.len(), 1);
    assert!(
        !kinds(&inbox(&app, &bob).await).contains(&"team_captain_changed"),
        "bob was excluded"
    );

    // Every account holding a permission: the admin account here, and the built-in account that
    // holds the server-password organizer's notices.
    let (status, created) = call(
        &app,
        "POST",
        "/admin/users",
        Some(&admin),
        Some(json!({ "username": "olga", "role": "admin", "password": PLAYER_PASSWORD })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let ids = notify::deliver(
        &state,
        Recipients::Permission(Permission::Monitor),
        NoticeSpec::new("lab_host_down", Severity::Error)
            .param("host", "lab-1")
            .banner(),
    )
    .await
    .unwrap();
    assert_eq!(ids.len(), 2);
    assert!(
        kinds(&inbox(&app, &admin).await).contains(&"lab_host_down"),
        "the password organizer reads it"
    );
    assert!(
        !kinds(&inbox(&app, &carol).await).contains(&"lab_host_down"),
        "players are not staff"
    );

    // A live-only notice gets a negative id and is never stored.
    let before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM notice")
        .fetch_one(&pool)
        .await
        .unwrap();
    let ids = notify::deliver(
        &state,
        Recipients::User(carol_id),
        NoticeSpec::new("rate_limited", Severity::Warning)
            .param("seconds", 5)
            .persist(false),
    )
    .await
    .unwrap();
    assert!(ids[0] < 0);
    let after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM notice")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(before, after);

    // Only kinds from the text table exist, and links stay on this site.
    assert!(
        notify::deliver(
            &state,
            Recipients::User(carol_id),
            NoticeSpec::new("made_up", Severity::Info)
        )
        .await
        .is_err()
    );
    notify::deliver(
        &state,
        Recipients::User(carol_id),
        NoticeSpec::new("rules_changed", Severity::Info).link("https://evil.example/"),
    )
    .await
    .unwrap();
    let list = inbox(&app, &carol).await;
    assert!(list[0]["link"].is_null());
}

#[tokio::test]
async fn players_only_ever_see_their_own_notices() {
    let (_, state, app) = setup().await;
    let admin = admin_token(&app).await;
    let (alice, alice_id) = player(&app, "alice").await;
    let (bob, _) = player(&app, "bob").await;
    let ids = notify::deliver(
        &state,
        Recipients::User(alice_id),
        NoticeSpec::new("account_role_changed", Severity::Info).param("role", "monitor"),
    )
    .await
    .unwrap();
    let id = ids[0];

    assert!(inbox(&app, &bob).await.is_empty());
    for (method, uri) in [
        ("POST", format!("/me/notices/{id}/read")),
        ("DELETE", format!("/me/notices/{id}")),
    ] {
        let (status, _) = call(&app, method, &uri, Some(&bob), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri}");
    }
    let (_, count) = call(&app, "GET", "/me/notices/unread-count", Some(&alice), None).await;
    assert_eq!(count["count"], 1);
    let (status, _) = call(&app, "GET", "/me/notices", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // French on request, English by default.
    let (_, fr) = call(&app, "GET", "/me/notices?lang=fr", Some(&alice), None).await;
    assert_eq!(fr["notices"][0]["title"], "Votre rôle a changé");
    let list = inbox(&app, &alice).await;
    assert_eq!(list[0]["title"], "Your role changed");
    assert_eq!(list[0]["severity"], "info");

    let (status, _) = call(
        &app,
        "POST",
        &format!("/me/notices/{id}/read"),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, count) = call(&app, "GET", "/me/notices/unread-count", Some(&alice), None).await;
    assert_eq!(count["count"], 0);
    let (_, unread) = call(&app, "GET", "/me/notices?unread=true", Some(&alice), None).await;
    assert!(unread["notices"].as_array().unwrap().is_empty());
    // Polling with since returns only newer notices.
    let (_, newer) = call(
        &app,
        "GET",
        &format!("/me/notices?since={id}"),
        Some(&alice),
        None,
    )
    .await;
    assert!(newer["notices"].as_array().unwrap().is_empty());
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/me/notices/{id}"),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(inbox(&app, &alice).await.is_empty());

    // The organizer password session has no account: an empty inbox, not an error.
    assert!(inbox(&app, &admin).await.is_empty());
    let (status, count) = call(&app, "GET", "/me/notices/unread-count", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(count["count"], 0);
    let (status, banners) = call(&app, "GET", "/me/banners", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(banners["banners"], json!([]));
}

/// Reads SSE frames until `want` `notice` messages arrived, and returns their ids.
async fn notice_ids(body: &mut Body, want: usize) -> Vec<i64> {
    let mut ids = Vec::new();
    let mut text = String::new();
    while ids.len() < want {
        let frame = tokio::time::timeout(Duration::from_secs(5), body.frame())
            .await
            .expect("a message in time")
            .expect("the stream is open")
            .unwrap();
        let Ok(data) = frame.into_data() else {
            continue;
        };
        text.push_str(std::str::from_utf8(&data).unwrap());
        while let Some(end) = text.find("\n\n") {
            let message: String = text.drain(..end + 2).collect();
            if message.lines().any(|l| l == "event: notice") {
                let id = message
                    .lines()
                    .find_map(|l| l.strip_prefix("id: "))
                    .unwrap()
                    .parse()
                    .unwrap();
                ids.push(id);
            }
        }
    }
    ids
}

#[tokio::test]
async fn the_stream_resumes_from_last_event_id_and_pushes_live() {
    let (_, state, app) = setup().await;
    let (alice, alice_id) = player(&app, "alice").await;
    let (_, bob_id) = player(&app, "bob").await;
    let mut ids = Vec::new();
    for n in 0..3 {
        ids.extend(
            notify::deliver(
                &state,
                Recipients::User(alice_id),
                NoticeSpec::new("rules_changed", Severity::Info).param("event", format!("E{n}")),
            )
            .await
            .unwrap(),
        );
    }
    let req = Request::builder()
        .uri("/api/v1/me/notices/stream")
        .header("authorization", format!("Bearer {alice}"))
        .header("last-event-id", ids[0].to_string())
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let mut body = res.into_body();
    // Missed while away: the two after the last one seen, oldest first.
    assert_eq!(notice_ids(&mut body, 2).await, vec![ids[1], ids[2]]);

    // Someone else's notice is not sent; a live-only one has a negative id; a stored one its row.
    notify::deliver(
        &state,
        Recipients::User(bob_id),
        NoticeSpec::new("rules_changed", Severity::Info),
    )
    .await
    .unwrap();
    notify::deliver(
        &state,
        Recipients::User(alice_id),
        NoticeSpec::new("rate_limited", Severity::Warning).persist(false),
    )
    .await
    .unwrap();
    let stored = notify::deliver(
        &state,
        Recipients::User(alice_id),
        NoticeSpec::new("team_kicked", Severity::Warning).param("team", "Red"),
    )
    .await
    .unwrap();
    let live = notice_ids(&mut body, 2).await;
    assert!(live[0] < 0, "{live:?}");
    assert_eq!(live[1], stored[0]);
}

#[tokio::test]
async fn blocking_states_show_as_banners() {
    let (pool, _, app) = setup().await;
    let admin = admin_token(&app).await;
    let (alice, alice_id) = player(&app, "alice").await;
    let (bob, bob_id) = player(&app, "bob").await;
    let (event_id, _) = event(&app, &admin, "solo").await;
    add_participant(&app, &admin, event_id, json!({ "user_id": alice_id })).await;
    add_participant(&app, &admin, event_id, json!({ "user_id": bob_id })).await;
    let (_, banners) = call(&app, "GET", "/me/banners", Some(&alice), None).await;
    assert_eq!(banners["banners"], json!([]));

    // Starting and pausing tell every participant; a pause is also a banner while it lasts.
    for next in ["live", "paused"] {
        let (status, out) = call(
            &app,
            "POST",
            &format!("/admin/events/{event_id}/state"),
            Some(&admin),
            Some(json!({ "state": next })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{out}");
    }
    // The pause replaced the unread "started" notice: one per cause.
    assert_eq!(kinds(&inbox(&app, &alice).await), ["event_paused"]);
    let (_, banners) = call(&app, "GET", "/me/banners?lang=fr", Some(&alice), None).await;
    assert_eq!(banners["banners"][0]["kind"], "event_paused");
    assert_eq!(banners["banners"][0]["title"], "solo Cup est en pause");

    // Disqualifying bob is a banner for bob only.
    let (status, _) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/disqualify"),
        Some(&admin),
        Some(json!({ "user_id": bob_id, "reason": "shared flags" })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, banners) = call(&app, "GET", "/me/banners", Some(&bob), None).await;
    assert_eq!(banners["banners"][0]["kind"], "account_disqualified");
    assert!(kinds(&inbox(&app, &bob).await).contains(&"account_disqualified"));

    // A banned account that still holds a session is told so on every page.
    sqlx::query("UPDATE user SET banned = 1 WHERE id = ?")
        .bind(alice_id)
        .execute(&pool)
        .await
        .unwrap();
    let (status, banners) = call(&app, "GET", "/me/banners", Some(&alice), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(banners["banners"][0]["kind"], "account_banned");
    assert_eq!(banners["banners"][0]["severity"], "error");
    let (status, _) = call(&app, "GET", "/me/notices", Some(&alice), None).await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "the rest of the API stays shut, and says why"
    );
    sqlx::query("UPDATE user SET banned = 0 WHERE id = ?")
        .bind(alice_id)
        .execute(&pool)
        .await
        .unwrap();

    // An organizer's ban writes a banner notice (the session itself ends); lifting it replaces it.
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/admin/users/{alice_id}"),
        Some(&admin),
        Some(json!({ "banned": true })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let banned: Vec<(String, String)> = sqlx::query_as(
        "SELECT kind, data FROM notice WHERE user_id = ? AND read_at IS NULL AND json_extract(data, '$.banner') = 1",
    )
    .bind(alice_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(banned.len(), 1);
    assert_eq!(banned[0].0, "account_banned");
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/admin/users/{alice_id}"),
        Some(&admin),
        Some(json!({ "banned": false })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let left: Vec<String> = sqlx::query_scalar(
        "SELECT kind FROM notice WHERE user_id = ? AND kind IN ('account_banned', 'account_unbanned')",
    )
    .bind(alice_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(left, ["account_unbanned"]);
}

#[tokio::test]
async fn organizers_announce_to_an_event_a_team_or_a_player() {
    let (pool, _, app) = setup().await;
    let admin = admin_token(&app).await;
    let (alice, alice_id) = player(&app, "alice").await;
    let (bob, bob_id) = player(&app, "bob").await;
    let (carol, carol_id) = player(&app, "carol").await;
    let (event_id, _) = event(&app, &admin, "solo").await;
    add_participant(&app, &admin, event_id, json!({ "user_id": alice_id })).await;
    add_participant(&app, &admin, event_id, json!({ "user_id": bob_id })).await;

    let announce = |to: Value| json!({ "title": "Doors open", "body": "Lunch at noon.\nBring water.", "to": to });
    let (status, out) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/notices"),
        Some(&admin),
        Some(announce(json!({ "kind": "event" }))),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{out}");
    assert_eq!(out["sent"], 2);
    for token in [&alice, &bob] {
        let list = inbox(&app, token).await;
        assert_eq!(list[0]["kind"], "announcement");
        assert_eq!(list[0]["title"], "Doors open");
        assert_eq!(list[0]["body"], "Lunch at noon.\nBring water.");
    }
    assert!(inbox(&app, &carol).await.is_empty());

    // Only registered players and teams can be addressed.
    let (status, _) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/notices"),
        Some(&admin),
        Some(announce(json!({ "kind": "user", "user_id": carol_id }))),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/notices"),
        Some(&admin),
        Some(json!({ "title": "", "body": "x", "to": { "kind": "event" } })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Players cannot announce.
    let (status, _) = call(
        &app,
        "POST",
        &format!("/admin/events/{event_id}/notices"),
        Some(&alice),
        Some(announce(json!({ "kind": "event" }))),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let audited: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM audit WHERE action = 'notice_announce'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(audited, 1);

    // A handful a minute, then a pause.
    let mut last = StatusCode::CREATED;
    for _ in 0..6 {
        last = call(
            &app,
            "POST",
            &format!("/admin/events/{event_id}/notices"),
            Some(&admin),
            Some(announce(json!({ "kind": "user", "user_id": alice_id }))),
        )
        .await
        .0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn cleanup_removes_notices_past_retention() {
    let (pool, state, app) = setup().await;
    let (_, alice_id) = player(&app, "alice").await;
    notify::deliver(
        &state,
        Recipients::User(alice_id),
        NoticeSpec::new("rules_changed", Severity::Info),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE notice SET created_at = created_at - ?")
        .bind(notify::RETENTION_SECS + 1)
        .execute(&pool)
        .await
        .unwrap();
    notify::deliver(
        &state,
        Recipients::User(alice_id),
        NoticeSpec::new("rules_changed", Severity::Info),
    )
    .await
    .unwrap();
    assert_eq!(notify::prune(&state).await.unwrap(), 1);
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM notice")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 1);
}

/// A message to the whole platform or to one event: everyone gets it, a banner one shows on every
/// page until read, the sender sees how many read it, and withdrawing it takes it back everywhere.
#[tokio::test]
async fn organizers_message_everyone_or_one_event_and_can_withdraw_it() {
    let (_, _, app) = setup().await;
    let admin = admin_token(&app).await;
    let (alice, alice_id) = player(&app, "alice").await;
    let (bob, _) = player(&app, "bob").await;
    player(&app, "carol").await;
    let (event_id, _) = event(&app, &admin, "solo").await;
    add_participant(&app, &admin, event_id, json!({ "user_id": alice_id })).await;

    let (status, _) = call(
        &app,
        "POST",
        "/admin/broadcasts",
        Some(&alice),
        Some(json!({ "title": "x", "to": { "kind": "everyone" } })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "players cannot broadcast");
    let (status, _) = call(
        &app,
        "POST",
        "/admin/broadcasts",
        Some(&admin),
        Some(json!({ "title": " ", "to": { "kind": "everyone" } })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, sent) = call(
        &app,
        "POST",
        "/admin/broadcasts",
        Some(&admin),
        Some(json!({
            "title": "Maintenance at 18:00",
            "body": "The platform restarts for an update. Save your notes.",
            "severity": "warning",
            "banner": true,
            "expires_in_minutes": 120,
            "to": { "kind": "everyone" },
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{sent}");
    assert_eq!(sent["sent"], 3);
    let id = sent["id"].as_i64().unwrap();
    let list = inbox(&app, &bob).await;
    assert_eq!(list[0]["kind"], "announcement");
    assert_eq!(list[0]["title"], "Maintenance at 18:00");
    assert_eq!(list[0]["severity"], "warning");
    let (_, banners) = call(&app, "GET", "/me/banners", Some(&bob), None).await;
    assert!(
        banners.to_string().contains("Maintenance at 18:00"),
        "{banners}"
    );

    // Bob reads it: the banner goes for him, and the sender sees one read.
    let notice = list[0]["id"].as_i64().unwrap();
    call(
        &app,
        "POST",
        &format!("/me/notices/{notice}/read"),
        Some(&bob),
        None,
    )
    .await;
    let (_, banners) = call(&app, "GET", "/me/banners", Some(&bob), None).await;
    assert!(!banners.to_string().contains("Maintenance"), "{banners}");
    let (status, history) = call(&app, "GET", "/admin/broadcasts", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(history["broadcasts"][0]["recipients"], 3);
    assert_eq!(history["broadcasts"][0]["read"], 1);

    // One event only.
    let (_, sent) = call(
        &app,
        "POST",
        "/admin/broadcasts",
        Some(&admin),
        Some(
            json!({ "title": "Round 2 at 15:00", "to": { "kind": "event", "event_id": event_id } }),
        ),
    )
    .await;
    assert_eq!(sent["sent"], 1);
    assert!(
        inbox(&app, &bob)
            .await
            .iter()
            .all(|n| n["title"] != "Round 2 at 15:00")
    );
    assert_eq!(inbox(&app, &alice).await[0]["title"], "Round 2 at 15:00");

    // Withdrawn: gone from Alice's banners and inbox.
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/admin/broadcasts/{id}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, banners) = call(&app, "GET", "/me/banners", Some(&alice), None).await;
    assert!(!banners.to_string().contains("Maintenance"), "{banners}");
    assert!(
        inbox(&app, &alice)
            .await
            .iter()
            .all(|n| n["title"] != "Maintenance at 18:00")
    );
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/admin/broadcasts/{id}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
