use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kymo_server::{AppState, db, router};
use serde_json::{Value, json};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery";
const PLAYER_PASSWORD: &str = "a long player password";
/// 2026-01-01T00:00:00Z
const T0: i64 = 1_767_225_600;
const FLAG: &str = "KYMO{one}";

struct World {
    app: Router,
}

async fn world() -> (World, AppState) {
    let pool = db::connect("sqlite::memory:").await.unwrap();
    let clock = Arc::new(AtomicI64::new(T0));
    let shared = Arc::clone(&clock);
    let state = AppState::new(pool, PASSWORD)
        .unwrap()
        .with_clock(Arc::new(move || shared.load(Ordering::SeqCst)));
    (
        World {
            app: router(state.clone()),
        },
        state,
    )
}

struct Reply {
    status: StatusCode,
    bytes: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes).unwrap_or(Value::Null)
    }
}

async fn send(
    app: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    content_type: Option<&str>,
    body: Vec<u8>,
    ip: Option<&str>,
) -> Reply {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    if let Some(ct) = content_type {
        req = req.header("content-type", ct);
    }
    if let Some(ip) = ip {
        let addr: SocketAddr = format!("{ip}:4000").parse().unwrap();
        req = req.extension(ConnectInfo(addr));
    }
    let res = app
        .clone()
        .oneshot(req.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    Reply { status, bytes }
}

async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let (ct, bytes) = match body {
        Some(v) => (Some("application/json"), v.to_string().into_bytes()),
        None => (None, Vec::new()),
    };
    let r = send(app, method, uri, token, ct, bytes, None).await;
    (r.status, r.json())
}

async fn admin_token(app: &Router) -> String {
    let (status, body) = call(
        app,
        "POST",
        "/api/v1/auth/login",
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
        "/api/v1/auth/register",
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

fn spec(ttl: i64) -> Value {
    json!({
        "image": "registry.example.org/ctf/web-1:1.0",
        "port": 8000,
        "cpu_millis": 500,
        "memory_mb": 256,
        "pids": 128,
        "ttl_secs": ttl,
        "env": [["SECRET_SEED", "do-not-leak"]],
    })
}

struct Ctx {
    w: World,
    state: AppState,
    admin: String,
    event_id: i64,
    slug: String,
    category: i64,
}

impl Ctx {
    async fn new() -> Ctx {
        let (w, state) = world().await;
        Ctx::build(w, state).await
    }

    async fn build(w: World, state: AppState) -> Ctx {
        let admin = admin_token(&w.app).await;
        let (status, event) = call(
            &w.app,
            "POST",
            "/api/v1/admin/events",
            Some(&admin),
            Some(json!({ "name": "Spring CTF", "kind": "jeopardy", "mode": "solo" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{event}");
        let event_id = event["id"].as_i64().unwrap();
        let (status, category) = call(
            &w.app,
            "POST",
            &format!("/api/v1/admin/events/{event_id}/categories"),
            Some(&admin),
            Some(json!({ "name": "Web" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{category}");
        let ctx = Ctx {
            w,
            state,
            admin,
            event_id,
            slug: event["slug"].as_str().unwrap().to_owned(),
            category: category["id"].as_i64().unwrap(),
        };
        ctx.set_state("registration_open").await;
        ctx
    }

    async fn set_state(&self, state: &str) {
        let (status, body) = self
            .admin(
                "POST",
                &format!("/admin/events/{}/state", self.event_id),
                Some(json!({ "state": state })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    async fn admin(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        call(
            &self.w.app,
            method,
            &format!("/api/v1{uri}"),
            Some(&self.admin),
            body,
        )
        .await
    }

    async fn register(&self, token: &str) {
        let (status, body) = call(
            &self.w.app,
            "POST",
            &format!("/api/v1/events/{}/register", self.slug),
            Some(token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
}

fn dynamic_body(extra: Value) -> Value {
    let mut body = json!({
        "flag_prefix": "KYMO{",
        "flag_suffix": "}",
        "flag_mode": "dynamic",
        "flags": [ { "name": "flag", "value": "KYMO{box_", "closing": "}" } ],
    });
    for (k, v) in extra.as_object().unwrap() {
        body[k] = v.clone();
    }
    body
}

impl Ctx {
    /// What a start does on a lab host, without one: the run row and its generated flags.
    async fn seed_run(
        &self,
        user: i64,
        challenge: i64,
        state: &str,
        flags: &[(&str, &str)],
    ) -> i64 {
        let run: i64 = sqlx::query_scalar(
            "INSERT INTO instance (event_id, challenge_id, scorer_kind, scorer_id, user_id, state, started_at, expires_at) VALUES (?, ?, 'user', ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(self.event_id)
        .bind(challenge)
        .bind(user)
        .bind(user)
        .bind(state)
        .bind(T0)
        .bind(T0 + 3600)
        .fetch_one(&self.state.pool)
        .await
        .unwrap();
        for (name, value) in flags {
            sqlx::query(
                "INSERT INTO instance_flag (instance_id, flag_id, value) SELECT ?, id, ? FROM challenge_flag WHERE challenge_id = ? AND name = ?",
            )
            .bind(run)
            .bind(value)
            .bind(challenge)
            .bind(name)
            .execute(&self.state.pool)
            .await
            .unwrap();
        }
        run
    }

    async fn submit(&self, token: &str, challenge: i64, flag: &str) -> (StatusCode, Value) {
        call(
            &self.w.app,
            "POST",
            &format!("/api/v1/events/{}/challenges/{challenge}/submit", self.slug),
            Some(token),
            Some(json!({ "flag": flag })),
        )
        .await
    }

    async fn listed(&self, token: &str, challenge: i64) -> Value {
        let (status, list) = call(
            &self.w.app,
            "GET",
            &format!("/api/v1/events/{}/challenges", self.slug),
            Some(token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{list}");
        list["challenges"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == challenge)
            .cloned()
            .unwrap()
    }

    async fn points_of(&self, name: &str) -> i64 {
        let (status, board) = call(
            &self.w.app,
            "GET",
            &format!("/api/v1/events/{}/scoreboard", self.slug),
            Some(&self.admin),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{board}");
        board["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == name)
            .map(|r| r["points"].as_i64().unwrap())
            .unwrap_or(-1)
    }

    async fn audit_actions(&self) -> Vec<String> {
        let (status, page) = self.admin("GET", "/admin/monitor/audit", None).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        page["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["action"].as_str().unwrap().to_owned())
            .collect()
    }
}

async fn create(c: &Ctx, body: Value) -> (StatusCode, Value) {
    let mut full = json!({
        "category_id": c.category,
        "title": "Box",
        "scoring": { "kind": "static", "points": 100 },
        "flag": { "kind": "static", "value": FLAG },
        "requires_instance": true,
        "instance_config": spec(600),
    });
    for (k, v) in body.as_object().unwrap() {
        full[k] = v.clone();
    }
    c.admin(
        "POST",
        &format!("/admin/events/{}/challenges", c.event_id),
        Some(full),
    )
    .await
}

#[tokio::test]
async fn a_plain_challenge_is_untouched_by_the_new_settings() {
    let c = Ctx::new().await;
    let (status, made) = create(&c, json!({})).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["flag_mode"], "static");
    assert_eq!(made["multi_flag"], false);
    assert_eq!(made["responder"], false);
    assert_eq!(made["flags"], json!([]));
    assert_eq!(made["flag"]["value"], FLAG);
}

#[tokio::test]
async fn dynamic_and_responder_settings_are_validated() {
    let c = Ctx::new().await;
    // A dynamic flag without an instance is valid now: it goes into template files.
    let (status, body) = create(
        &c,
        dynamic_body(json!({ "requires_instance": false, "instance_config": null })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // The prefix must sit inside the accepted prefix, the closing inside the accepted suffix.
    let (status, _) = create(
        &c,
        dynamic_body(json!({ "flags": [ { "name": "flag", "value": "OTHER{", "closing": "}" } ] })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = create(
        &c,
        dynamic_body(
            json!({ "flags": [ { "name": "flag", "value": "KYMO{x_", "closing": ")" } ] }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // The random part is 4 to 32 characters.
    for len in [3, 33] {
        let (status, _) = create(
            &c,
            dynamic_body(json!({ "flags": [ { "name": "flag", "value": "KYMO{x_", "closing": "}", "random_len": len } ] })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{len}");
    }
    // Names are lowercase words and unique.
    let (status, _) = create(
        &c,
        dynamic_body(
            json!({ "flags": [ { "name": "Bad Name", "value": "KYMO{x_", "closing": "}" } ] }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = create(
        &c,
        dynamic_body(json!({ "flags": [
            { "name": "user", "value": "KYMO{u_", "closing": "}" },
            { "name": "user", "value": "KYMO{r_", "closing": "}" } ] })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Several flags need static points, and 1 to 8 flags.
    let two = json!([
        { "name": "user", "value": "KYMO{u_", "closing": "}" },
        { "name": "root", "value": "KYMO{r_", "closing": "}" } ]);
    let (status, _) = create(
        &c,
        dynamic_body(json!({
            "flags": two,
            "scoring": { "kind": "dynamic", "initial": 500, "minimum": 100, "decay": 20, "curve": "parabolic" }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let nine: Vec<Value> = (0..9)
        .map(|i| json!({ "name": format!("f{i}"), "value": "KYMO{x_", "closing": "}" }))
        .collect();
    let (status, _) = create(&c, dynamic_body(json!({ "flags": nine }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // A Responder needs an instance and exactly one flag.
    let (status, _) = create(
        &c,
        json!({ "responder": true, "requires_instance": false, "instance_config": null }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = create(&c, dynamic_body(json!({ "responder": true, "flags": two }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // The good shapes work.
    let (status, made) = create(&c, dynamic_body(json!({}))).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["flag_mode"], "dynamic");
    assert_eq!(made["multi_flag"], false);
    assert_eq!(made["flags"][0]["random_len"], 8);
    let (status, made) = create(&c, dynamic_body(json!({ "responder": true }))).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["responder"], true);
    let (status, made) = create(&c, json!({ "responder": true })).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let (status, made) = create(&c, dynamic_body(json!({ "flags": two }))).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["multi_flag"], true);
}

#[tokio::test]
async fn a_dynamic_flag_is_valid_for_its_owner_only_and_sharing_leaves_a_note() {
    let c = Ctx::new().await;
    let (_, made) = create(&c, dynamic_body(json!({}))).await;
    let id = made["id"].as_i64().unwrap();
    c.admin("POST", &format!("/admin/challenges/{id}/publish"), None)
        .await;
    let (alice, alice_id) = player(&c.w.app, "alice").await;
    let (bob, bob_id) = player(&c.w.app, "bob").await;
    c.register(&alice).await;
    c.register(&bob).await;
    c.set_state("live").await;
    c.seed_run(alice_id, id, "running", &[("flag", "KYMO{box_aaaa1111}")])
        .await;
    c.seed_run(bob_id, id, "running", &[("flag", "KYMO{box_bbbb2222}")])
        .await;

    // A flag that does not match the accepted shape is not even an attempt.
    let (_, shape) = c.submit(&alice, id, "hello").await;
    assert_eq!(shape["verdict"], "bad_format");
    // Bob tries Alice's flag: wrong for him, and the organizers are told.
    let (status, wrong) = c.submit(&bob, id, "KYMO{box_aaaa1111}").await;
    assert_eq!(status, StatusCode::OK, "{wrong}");
    assert_eq!(wrong["verdict"], "incorrect");
    assert!(c.audit_actions().await.contains(&"flag_shared".to_owned()));
    // The static flag the challenge was created with means nothing.
    let (_, fixed) = c.submit(&bob, id, FLAG).await;
    assert_eq!(fixed["verdict"], "incorrect");
    // Bob's own flag solves it, for the full points.
    let (_, ok) = c.submit(&bob, id, "KYMO{box_bbbb2222}").await;
    assert_eq!(ok["verdict"], "correct", "{ok}");
    assert_eq!(ok["points"], 100);
    assert_eq!(c.points_of("bob").await, 100);
    // Nobody can solve it twice.
    let (status, _) = c.submit(&bob, id, "KYMO{box_bbbb2222}").await;
    assert_eq!(status, StatusCode::CONFLICT);
    // Alice is unaffected and solves with hers.
    let (_, ok) = c.submit(&alice, id, "KYMO{box_aaaa1111}").await;
    assert_eq!(ok["verdict"], "correct");
}

#[tokio::test]
async fn submitting_another_players_flag_warns_then_bans() {
    let c = Ctx::new().await;
    let (_, made) = create(&c, dynamic_body(json!({}))).await;
    let id = made["id"].as_i64().unwrap();
    c.admin("POST", &format!("/admin/challenges/{id}/publish"), None)
        .await;
    let (alice, alice_id) = player(&c.w.app, "alice").await;
    let (bob, bob_id) = player(&c.w.app, "bob").await;
    c.register(&alice).await;
    c.register(&bob).await;
    c.set_state("live").await;
    c.seed_run(alice_id, id, "running", &[("flag", "KYMO{box_aaaa1111}")])
        .await;
    c.seed_run(bob_id, id, "running", &[("flag", "KYMO{box_bbbb2222}")])
        .await;

    let path = format!("/admin/events/{}/jeopardy", c.event_id);
    let (_, mut settings) = c.admin("GET", &path, None).await;
    // The default only warns and reports; this event bans, which the organizer chose.
    assert_eq!(settings["sharing_action"], "manual");
    settings["sharing_action"] = json!("auto_ban");
    let (status, body) = c.admin("PUT", &path, Some(settings)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // One warning, then a ban.
    let (_, first) = c.submit(&bob, id, "KYMO{box_aaaa1111}").await;
    assert_eq!(first["sharing"]["status"], "warning", "{first}");
    assert_eq!(first["sharing"]["strikes"], 1);
    // His own wrong guesses are not strikes.
    let (_, own) = c.submit(&bob, id, "KYMO{box_00000000}").await;
    assert!(own.get("sharing").is_none(), "{own}");
    let (_, second) = c.submit(&bob, id, "KYMO{box_aaaa1111}").await;
    assert_eq!(second["sharing"]["status"], "banned", "{second}");
    assert!(c.audit_actions().await.contains(&"auto_ban".to_owned()));
    let (status, _) = c.submit(&bob, id, "KYMO{box_bbbb2222}").await;
    assert_ne!(status, StatusCode::OK, "a banned player is locked out");
}

#[tokio::test]
async fn the_sharing_rule_can_be_off_or_manual() {
    let c = Ctx::new().await;
    let (_, made) = create(&c, dynamic_body(json!({}))).await;
    let id = made["id"].as_i64().unwrap();
    c.admin("POST", &format!("/admin/challenges/{id}/publish"), None)
        .await;
    let (alice, alice_id) = player(&c.w.app, "alice").await;
    let (bob, bob_id) = player(&c.w.app, "bob").await;
    c.register(&alice).await;
    c.register(&bob).await;
    c.set_state("live").await;
    c.seed_run(alice_id, id, "running", &[("flag", "KYMO{box_aaaa1111}")])
        .await;
    c.seed_run(bob_id, id, "running", &[("flag", "KYMO{box_bbbb2222}")])
        .await;
    let path = format!("/admin/events/{}/jeopardy", c.event_id);
    let (status, mut settings) = c.admin("GET", &path, None).await;
    assert_eq!(status, StatusCode::OK, "{settings}");
    settings["sharing_action"] = json!("manual");
    settings["sharing_warnings"] = json!(0);
    let (status, body) = c.admin("PUT", &path, Some(settings.clone())).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, one) = c.submit(&bob, id, "KYMO{box_aaaa1111}").await;
    assert_eq!(one["sharing"]["status"], "reported", "{one}");
    assert!(
        c.audit_actions()
            .await
            .contains(&"flag_sharing_review".to_owned())
    );
    // Still allowed to play.
    let (_, ok) = c.submit(&bob, id, "KYMO{box_bbbb2222}").await;
    assert_eq!(ok["verdict"], "correct", "{ok}");

    settings["sharing_action"] = json!("off");
    let (status, _) = c.admin("PUT", &path, Some(settings.clone())).await;
    assert_eq!(status, StatusCode::OK);
    let (_, off) = c.submit(&alice, id, "KYMO{box_bbbb2222}").await;
    assert!(off.get("sharing").is_none(), "{off}");
    settings["sharing_warnings"] = json!(11);
    let (status, _) = c.admin("PUT", &path, Some(settings)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn flags_from_earlier_runs_stay_valid_and_runs_that_never_started_do_not_count() {
    let c = Ctx::new().await;
    let (_, made) = create(&c, dynamic_body(json!({}))).await;
    let id = made["id"].as_i64().unwrap();
    c.admin("POST", &format!("/admin/challenges/{id}/publish"), None)
        .await;
    let (alice, alice_id) = player(&c.w.app, "alice").await;
    c.register(&alice).await;
    c.set_state("live").await;
    c.seed_run(alice_id, id, "stopped", &[("flag", "KYMO{box_00000001}")])
        .await;
    let failed = c
        .seed_run(alice_id, id, "failed", &[("flag", "KYMO{box_00000002}")])
        .await;
    sqlx::query("UPDATE instance SET failure = 'start_failed' WHERE id = ?")
        .bind(failed)
        .execute(&c.state.pool)
        .await
        .unwrap();
    c.seed_run(alice_id, id, "running", &[("flag", "KYMO{box_00000003}")])
        .await;
    // A start that failed never gave her the flag.
    let (_, no) = c.submit(&alice, id, "KYMO{box_00000002}").await;
    assert_eq!(no["verdict"], "incorrect");
    // The flag from the run before the reset is still good.
    let (_, ok) = c.submit(&alice, id, "KYMO{box_00000001}").await;
    assert_eq!(ok["verdict"], "correct", "{ok}");
}

async fn boot2root(c: &Ctx, extra: Value) -> i64 {
    let mut body = dynamic_body(json!({
        "flags": [
            { "name": "user", "label": "User flag", "value": "KYMO{user_", "closing": "}", "weight": 1 },
            { "name": "root", "label": "Root flag", "value": "KYMO{root_", "closing": "}", "weight": 3 } ],
    }));
    for (k, v) in extra.as_object().unwrap() {
        body[k] = v.clone();
    }
    let (status, made) = create(c, body).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["id"].as_i64().unwrap();
    c.admin("POST", &format!("/admin/challenges/{id}/publish"), None)
        .await;
    id
}

#[tokio::test]
async fn several_flags_are_found_one_by_one_with_points_split_by_weight() {
    let c = Ctx::new().await;
    let id = boot2root(&c, json!({})).await;
    let (alice, alice_id) = player(&c.w.app, "alice").await;
    c.register(&alice).await;
    c.set_state("live").await;
    c.seed_run(
        alice_id,
        id,
        "running",
        &[("user", "KYMO{user_aaaa}"), ("root", "KYMO{root_bbbb}")],
    )
    .await;

    let before = c.listed(&alice, id).await;
    assert_eq!(before["flags_total"], 2);
    assert_eq!(before["flags_found"], 0);
    assert_eq!(before["solved"], false);
    // Names and labels are never shown to players.
    assert!(!before.to_string().contains("Root flag"));

    let (_, first) = c.submit(&alice, id, "KYMO{user_aaaa}").await;
    assert_eq!(first["verdict"], "correct", "{first}");
    assert_eq!(first["points"], 25);
    assert_eq!(first["flags_found"], 1);
    assert_eq!(first["flags_total"], 2);
    assert_eq!(c.points_of("alice").await, 25);
    assert_eq!(c.listed(&alice, id).await["solved"], false);

    // The same flag again scores nothing and is not a wrong try.
    let (status, again) = c.submit(&alice, id, "KYMO{user_aaaa}").await;
    assert_eq!(status, StatusCode::CONFLICT, "{again}");

    let (_, second) = c.submit(&alice, id, "KYMO{root_bbbb}").await;
    assert_eq!(second["verdict"], "correct", "{second}");
    assert_eq!(second["points"], 75);
    assert_eq!(second["flags_found"], 2);
    assert_eq!(c.points_of("alice").await, 100);
    let after = c.listed(&alice, id).await;
    assert_eq!(after["solved"], true);
    assert_eq!(after["flags_found"], 2);
    assert_eq!(after["solved_by"], 1);
    // Nothing left to find.
    let (status, _) = c.submit(&alice, id, "KYMO{root_bbbb}").await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_team_shares_its_flags_and_a_wrong_flag_does_not_cost_found_ones() {
    let c = Ctx::new().await;
    let id = boot2root(&c, json!({ "max_attempts": 2 })).await;
    let (alice, alice_id) = player(&c.w.app, "alice").await;
    c.register(&alice).await;
    c.set_state("live").await;
    c.seed_run(
        alice_id,
        id,
        "running",
        &[("user", "KYMO{user_aaaa}"), ("root", "KYMO{root_bbbb}")],
    )
    .await;
    let (_, ok) = c.submit(&alice, id, "KYMO{user_aaaa}").await;
    assert_eq!(ok["verdict"], "correct");
    // The cap counts wrong tries only, so a found flag did not use one up.
    let (_, w1) = c.submit(&alice, id, "KYMO{root_0000}").await;
    assert_eq!(w1["verdict"], "incorrect");
    assert_eq!(w1["attempts_remaining"], 1);
    let (_, w2) = c.submit(&alice, id, "KYMO{root_1111}").await;
    assert_eq!(w2["attempts_remaining"], 0);
    let (status, _) = c.submit(&alice, id, "KYMO{root_bbbb}").await;
    assert_eq!(status, StatusCode::CONFLICT, "the cap is reached");
}

#[tokio::test]
async fn static_flags_work_in_a_multi_flag_challenge_without_an_instance() {
    let c = Ctx::new().await;
    let (status, made) = create(
        &c,
        json!({
            "requires_instance": false,
            "instance_config": null,
            "flag_prefix": "KYMO{",
            "flag_suffix": "}",
            "flags": [
                { "name": "one", "value": "KYMO{one}" },
                { "name": "two", "value": "KYMO{two}" } ],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["id"].as_i64().unwrap();
    c.admin("POST", &format!("/admin/challenges/{id}/publish"), None)
        .await;
    let (alice, _) = player(&c.w.app, "alice").await;
    c.register(&alice).await;
    c.set_state("live").await;
    let (_, a) = c.submit(&alice, id, "KYMO{two}").await;
    assert_eq!(a["verdict"], "correct", "{a}");
    assert_eq!(a["points"], 50);
    let (_, b) = c.submit(&alice, id, "KYMO{one}").await;
    assert_eq!(b["flags_found"], 2);
    assert_eq!(c.points_of("alice").await, 100);
}

#[tokio::test]
async fn hint_costs_are_taken_from_the_awards_in_the_order_flags_are_found() {
    let c = Ctx::new().await;
    let id = boot2root(&c, json!({})).await;
    let (status, hint) = c
        .admin(
            "POST",
            &format!("/admin/challenges/{id}/hints"),
            Some(json!({ "content": "look around", "cost": 40 })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{hint}");
    let hint_id = hint["id"].as_i64().unwrap();
    let (alice, alice_id) = player(&c.w.app, "alice").await;
    c.register(&alice).await;
    c.set_state("live").await;
    c.seed_run(
        alice_id,
        id,
        "running",
        &[("user", "KYMO{user_aaaa}"), ("root", "KYMO{root_bbbb}")],
    )
    .await;
    let (status, body) = call(
        &c.w.app,
        "POST",
        &format!(
            "/api/v1/events/{}/challenges/{id}/hints/{hint_id}/unlock",
            c.slug
        ),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // 40 owed: the 25 point flag pays 25 of it, the 75 point flag pays the last 15.
    let (_, first) = c.submit(&alice, id, "KYMO{user_aaaa}").await;
    assert_eq!(first["points"], 0);
    let (_, second) = c.submit(&alice, id, "KYMO{root_bbbb}").await;
    assert_eq!(second["points"], 60);
    assert_eq!(c.points_of("alice").await, 60);
}

#[tokio::test]
async fn the_flag_settings_are_locked_once_a_run_exists_but_labels_can_change() {
    let c = Ctx::new().await;
    let id = boot2root(&c, json!({})).await;
    let (alice, alice_id) = player(&c.w.app, "alice").await;
    c.register(&alice).await;
    c.set_state("live").await;
    // Before any run the set can be rewritten.
    let (status, body) = c
        .admin(
            "PUT",
            &format!("/admin/challenges/{id}"),
            Some(json!({ "flags": [
                { "name": "user", "value": "KYMO{u_", "closing": "}", "weight": 2 },
                { "name": "root", "value": "KYMO{r_", "closing": "}", "weight": 2 } ] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    c.seed_run(alice_id, id, "running", &[("user", "KYMO{u_aaaa}")])
        .await;
    let flags = |weight: i64, label: &str| {
        json!({ "flags": [
            { "name": "user", "label": label, "value": "KYMO{u_", "closing": "}", "weight": weight },
            { "name": "root", "value": "KYMO{r_", "closing": "}", "weight": 2 } ] })
    };
    let (status, _) = c
        .admin(
            "PUT",
            &format!("/admin/challenges/{id}"),
            Some(flags(5, "")),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, body) = c
        .admin(
            "PUT",
            &format!("/admin/challenges/{id}"),
            Some(flags(2, "Renamed")),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["flags"][0]["label"], "Renamed");
    // Switching a dynamic challenge back to a plain static one after a run is refused too.
    let (status, _) = c
        .admin(
            "PUT",
            &format!("/admin/challenges/{id}"),
            Some(json!({ "flag_mode": "static", "flags": [], "flag": { "kind": "static", "value": "KYMO{x}" } })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_bundle_carries_the_flag_settings_and_a_plain_challenge_exports_as_before() {
    let c = Ctx::new().await;
    boot2root(&c, json!({ "responder": false })).await;
    let (_, plain) = create(&c, json!({ "title": "Plain" })).await;
    assert!(plain["id"].is_i64());
    let (status, bundle) = c
        .admin("GET", &format!("/admin/events/{}/export", c.event_id), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{bundle}");
    let parts = bundle["challenges"].as_array().unwrap();
    let multi = parts.iter().find(|p| p["title"] == "Box").unwrap();
    assert_eq!(multi["flag_mode"], "dynamic");
    assert_eq!(multi["flags"].as_array().unwrap().len(), 2);
    let plain = parts.iter().find(|p| p["title"] == "Plain").unwrap();
    for key in ["flag_mode", "responder", "flags"] {
        assert!(plain.get(key).is_none(), "{key} is written only when used");
    }
    // Importing it back keeps the settings; an older bundle without the keys still imports.
    let (status, imported) = c
        .admin("POST", "/admin/events/import", Some(bundle.clone()))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{imported}");
    let new_id = imported["id"].as_i64().unwrap();
    let (_, list) = c
        .admin("GET", &format!("/admin/events/{new_id}/challenges"), None)
        .await;
    let box_challenge = list
        .as_array()
        .unwrap()
        .iter()
        .find(|ch| ch["title"] == "Box")
        .unwrap();
    assert_eq!(box_challenge["flag_mode"], "dynamic");
    assert_eq!(box_challenge["multi_flag"], true);
    assert_eq!(box_challenge["flags"][1]["weight"], 3);
}

#[tokio::test]
async fn an_organizer_can_read_a_runs_flags_and_the_reading_is_audited() {
    let c = Ctx::new().await;
    let id = boot2root(&c, json!({})).await;
    let (alice, alice_id) = player(&c.w.app, "alice").await;
    c.register(&alice).await;
    c.set_state("live").await;
    let run = c
        .seed_run(
            alice_id,
            id,
            "running",
            &[("user", "KYMO{user_aaaa}"), ("root", "KYMO{root_bbbb}")],
        )
        .await;
    // Players cannot.
    let (status, _) = call(
        &c.w.app,
        "GET",
        &format!("/api/v1/admin/instances/{run}/flags"),
        Some(&alice),
        None,
    )
    .await;
    assert!(
        status == StatusCode::FORBIDDEN || status == StatusCode::UNAUTHORIZED,
        "{status}"
    );
    let (status, body) = c
        .admin("GET", &format!("/admin/instances/{run}/flags"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let flags = body["flags"].as_array().unwrap();
    assert_eq!(flags.len(), 2);
    assert_eq!(flags[0]["name"], "user");
    assert_eq!(flags[0]["value"], "KYMO{user_aaaa}");
    assert_eq!(flags[1]["label"], "Root flag");
    assert!(
        c.audit_actions()
            .await
            .contains(&"instance_flags_viewed".to_owned())
    );
    // An instance that does not exist is a plain 404.
    let (status, _) = c.admin("GET", "/admin/instances/99999/flags", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// Uploads a file as the raw body, like the editor does.
async fn upload(
    c: &Ctx,
    challenge: i64,
    name: &str,
    template: bool,
    body: &[u8],
) -> (StatusCode, Value) {
    let uri =
        format!("/api/v1/admin/challenges/{challenge}/attachments?name={name}&template={template}");
    let r = send(
        &c.w.app,
        "POST",
        &uri,
        Some(&c.admin),
        Some("text/plain"),
        body.to_vec(),
        None,
    )
    .await;
    (r.status, r.json())
}

async fn download(c: &Ctx, token: &str, challenge: i64, attachment: i64) -> Reply {
    send(
        &c.w.app,
        "GET",
        &format!(
            "/api/v1/events/{}/challenges/{challenge}/attachments/{attachment}",
            c.slug
        ),
        Some(token),
        None,
        Vec::new(),
        None,
    )
    .await
}

#[tokio::test]
async fn a_challenge_with_no_instance_gives_every_player_their_own_flag_in_a_template_file() {
    let c = Ctx::new().await;
    let (status, made) = create(
        &c,
        dynamic_body(json!({ "requires_instance": false, "instance_config": null })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["id"].as_i64().unwrap();

    // The template is checked when it is added: it must be text, name flags the challenge has,
    // and contain a token at all.
    let (s, b) = upload(&c, id, "notes.txt", true, b"nothing here").await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{b}");
    let (s, b) = upload(&c, id, "notes.txt", true, b"key={{flag:nope}}").await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{b}");
    assert!(b["error"].as_str().unwrap().contains("nope"), "{b}");
    let (s, _) = upload(&c, id, "blob.bin", true, &[0xff, 0xfe, 0x00, 0x80]).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, file) = upload(
        &c,
        id,
        "notes.txt",
        true,
        b"log line\nsecret={{flag}}\nend\n",
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{file}");
    assert_eq!(file["template"], true);
    let att = file["id"].as_i64().unwrap();

    c.admin("POST", &format!("/admin/challenges/{id}/publish"), None)
        .await;
    let (alice, _) = player(&c.w.app, "alice").await;
    let (bob, _) = player(&c.w.app, "bob").await;
    c.register(&alice).await;
    c.register(&bob).await;
    c.set_state("live").await;

    // Each player's copy holds their own flag, the same on a second download.
    let flag_in = |r: &Reply| {
        let text = String::from_utf8(r.bytes.clone()).unwrap();
        let line = text
            .lines()
            .find(|l| l.starts_with("secret="))
            .unwrap()
            .to_owned();
        line.trim_start_matches("secret=").to_owned()
    };
    let a1 = download(&c, &alice, id, att).await;
    assert_eq!(a1.status, StatusCode::OK);
    let (a, a_again, b) = (
        flag_in(&a1),
        flag_in(&download(&c, &alice, id, att).await),
        flag_in(&download(&c, &bob, id, att).await),
    );
    assert!(a.starts_with("KYMO{box_") && a.ends_with('}'), "{a}");
    assert_eq!(a, a_again);
    assert_ne!(a, b);
    assert!(!String::from_utf8(a1.bytes).unwrap().contains("{{flag}}"));

    // Only the owner's flag solves it, and another player's leaves a note for the organizers.
    let (_, wrong) = c.submit(&bob, id, &a).await;
    assert_eq!(wrong["verdict"], "incorrect");
    assert!(c.audit_actions().await.contains(&"flag_shared".to_owned()));
    let (_, ok) = c.submit(&bob, id, &b).await;
    assert_eq!(ok["verdict"], "correct", "{ok}");
    let (_, ok) = c.submit(&alice, id, &a).await;
    assert_eq!(ok["verdict"], "correct", "{ok}");

    // Players hold flags now, so the flag settings can no longer change under them.
    let (s, b) = c
        .admin(
            "PUT",
            &format!("/admin/challenges/{id}"),
            Some(
                json!({ "flags": [ { "name": "flag", "value": "KYMO{other_", "closing": "}" } ] }),
            ),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{b}");

    // The organizer's preview shows the shape with made-up flags and stores nothing.
    let r = send(
        &c.w.app,
        "GET",
        &format!("/api/v1/admin/attachments/{att}/preview"),
        Some(&c.admin),
        None,
        Vec::new(),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(
        String::from_utf8(r.bytes)
            .unwrap()
            .contains("secret=KYMO{box_abababab}")
    );
}

#[tokio::test]
async fn a_template_file_needs_dynamic_flags_and_a_plain_file_is_never_rewritten() {
    let c = Ctx::new().await;
    let (_, plain) = create(
        &c,
        json!({ "requires_instance": false, "instance_config": null }),
    )
    .await;
    let id = plain["id"].as_i64().unwrap();
    let (s, b) = upload(&c, id, "a.txt", true, b"{{flag}}").await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{b}");
    let (s, file) = upload(&c, id, "a.txt", false, b"keep {{flag}} as is").await;
    assert_eq!(s, StatusCode::CREATED, "{file}");
    c.admin("POST", &format!("/admin/challenges/{id}/publish"), None)
        .await;
    let (alice, _) = player(&c.w.app, "alice").await;
    c.register(&alice).await;
    c.set_state("live").await;
    let r = download(&c, &alice, id, file["id"].as_i64().unwrap()).await;
    assert_eq!(String::from_utf8(r.bytes).unwrap(), "keep {{flag}} as is");
}

#[tokio::test]
async fn a_cheater_can_be_disqualified_from_one_event_without_losing_the_account_and_let_back() {
    let c = Ctx::new().await;
    let (_, made) = create(&c, dynamic_body(json!({}))).await;
    let id = made["id"].as_i64().unwrap();
    c.admin("POST", &format!("/admin/challenges/{id}/publish"), None)
        .await;
    let (alice, alice_id) = player(&c.w.app, "alice").await;
    let (bob, bob_id) = player(&c.w.app, "bob").await;
    c.register(&alice).await;
    c.register(&bob).await;
    // Carol is the one whose flag Bob copies: the giver is sanctioned too, Alice stays clean.
    let (carol, carol_id) = player(&c.w.app, "carol").await;
    c.register(&carol).await;
    c.set_state("live").await;
    c.seed_run(alice_id, id, "running", &[("flag", "KYMO{box_aaaa1111}")])
        .await;
    c.seed_run(bob_id, id, "running", &[("flag", "KYMO{box_bbbb2222}")])
        .await;
    // A second challenge, where the cheating happens.
    let (_, second_made) = create(&c, dynamic_body(json!({ "title": "Box 2" }))).await;
    let id2 = second_made["id"].as_i64().unwrap();
    c.admin("POST", &format!("/admin/challenges/{id2}/publish"), None)
        .await;
    c.seed_run(carol_id, id2, "running", &[("flag", "KYMO{box_cccc3333}")])
        .await;
    c.seed_run(bob_id, id2, "running", &[("flag", "KYMO{box_dddd4444}")])
        .await;
    let path = format!("/admin/events/{}/jeopardy", c.event_id);
    let (_, mut settings) = c.admin("GET", &path, None).await;
    settings["sharing_action"] = json!("disqualify");
    settings["sharing_warnings"] = json!(1);
    assert_eq!(
        c.admin("PUT", &path, Some(settings)).await.0,
        StatusCode::OK
    );

    // Bob solves it honestly, then is caught twice sharing: a warning, then out of the event.
    let (_, ok) = c.submit(&bob, id, "KYMO{box_bbbb2222}").await;
    assert_eq!(ok["verdict"], "correct", "{ok}");
    let (_, first) = c.submit(&bob, id2, "KYMO{box_cccc3333}").await;
    assert_eq!(first["sharing"]["status"], "warning", "{first}");
    let (_, second) = c.submit(&bob, id2, "KYMO{box_cccc3333}").await;
    assert_eq!(second["sharing"]["status"], "disqualified", "{second}");
    assert!(
        c.audit_actions()
            .await
            .contains(&"participant_disqualify".to_owned())
    );

    // Off the scoreboard, and his solve no longer lowers what Alice earns; he can play no more.
    let board = |token: String| {
        let c = &c;
        async move {
            let (s, b) = call(
                &c.w.app,
                "GET",
                &format!("/api/v1/events/{}/scoreboard", c.slug),
                Some(&token),
                None,
            )
            .await;
            assert_eq!(s, StatusCode::OK, "{b}");
            b["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["name"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(board(alice.clone()).await, vec!["alice".to_owned()]);
    // He is told up front, on the event itself; nobody else is.
    let told = |token: String| {
        let c = &c;
        async move {
            call(
                &c.w.app,
                "GET",
                &format!("/api/v1/events/{}", c.slug),
                Some(&token),
                None,
            )
            .await
            .1["disqualified"]
                .clone()
        }
    };
    assert_eq!(told(bob.clone()).await, json!(true));
    assert_eq!(told(alice.clone()).await, json!(false));
    let (status, body) = c.submit(&bob, id2, "KYMO{box_dddd4444}").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body["error"].as_str().unwrap().contains("disqualified"));
    // The account is fine: bob still signs in and reads his profile.
    let (status, _) = call(&c.w.app, "GET", "/api/v1/me", Some(&bob), None).await;
    assert_eq!(status, StatusCode::OK);

    // The organizer sees him, with his strikes and where he stands.
    let (status, list) = c
        .admin(
            "GET",
            &format!("/admin/events/{}/integrity", c.event_id),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let row = list["players"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["username"] == "bob")
        .unwrap();
    assert_eq!(
        (
            row["username"].as_str(),
            row["strikes"].as_i64(),
            row["banned"].as_bool()
        ),
        (Some("bob"), Some(2), Some(false))
    );
    assert!(row["disqualified_at"].is_i64(), "{row}");

    // Letting him back puts him and his solve back, and his strikes can be forgiven.
    let reinstate = format!("/admin/events/{}/disqualify/{bob_id}", c.event_id);
    assert_eq!(
        c.admin("DELETE", &reinstate, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(board(alice.clone()).await.len(), 2);
    assert_eq!(
        c.admin("DELETE", &reinstate, None).await.0,
        StatusCode::NOT_FOUND,
        "not disqualified any more"
    );
    let forgive = format!("/admin/events/{}/strikes/{bob_id}", c.event_id);
    assert_eq!(
        c.admin("DELETE", &forgive, None).await.0,
        StatusCode::NO_CONTENT
    );
    let forgive_carol = format!("/admin/events/{}/strikes/{carol_id}", c.event_id);
    assert_eq!(
        c.admin("DELETE", &forgive_carol, None).await.0,
        StatusCode::NO_CONTENT
    );
    let (_, list) = c
        .admin(
            "GET",
            &format!("/admin/events/{}/integrity", c.event_id),
            None,
        )
        .await;
    assert!(list["players"].as_array().unwrap().is_empty());

    // An organizer can also disqualify by hand, but must say why.
    let by_hand = format!("/admin/events/{}/disqualify", c.event_id);
    assert_eq!(
        c.admin(
            "POST",
            &by_hand,
            Some(json!({ "user_id": bob_id, "reason": " " }))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        c.admin(
            "POST",
            &by_hand,
            Some(json!({ "user_id": bob_id, "reason": "Used a solver on the exam" }))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(board(alice).await, vec!["alice".to_owned()]);
    // Only a role that may moderate can do any of this.
    let (status, _) = call(
        &c.w.app,
        "POST",
        &format!("/api/v1{by_hand}"),
        Some(&bob),
        Some(json!({ "user_id": alice_id, "reason": "x" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn sharing_a_flag_sanctions_the_giver_and_the_user() {
    let c = Ctx::new().await;
    let (_, made) = create(&c, dynamic_body(json!({}))).await;
    let id = made["id"].as_i64().unwrap();
    c.admin("POST", &format!("/admin/challenges/{id}/publish"), None)
        .await;
    let (alice, alice_id) = player(&c.w.app, "alice").await;
    let (bob, bob_id) = player(&c.w.app, "bob").await;
    c.register(&alice).await;
    c.register(&bob).await;
    c.set_state("live").await;
    c.seed_run(alice_id, id, "running", &[("flag", "KYMO{box_aaaa1111}")])
        .await;
    c.seed_run(bob_id, id, "running", &[("flag", "KYMO{box_bbbb2222}")])
        .await;
    let strikes = |user: i64| {
        let c = &c;
        async move {
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM sharing_strike WHERE user_id = ?")
                .bind(user)
                .fetch_one(&c.state.pool)
                .await
                .unwrap()
        }
    };
    let notices = |token: String| {
        let c = &c;
        async move {
            let (s, b) = call(&c.w.app, "GET", "/api/v1/me/notices", Some(&token), None).await;
            assert_eq!(s, StatusCode::OK, "{b}");
            b.to_string()
        }
    };

    let path = format!("/admin/events/{}/jeopardy", c.event_id);
    let (_, mut settings) = c.admin("GET", &path, None).await;
    // The default only warns and reports; this event bans, which the organizer chose.
    assert_eq!(settings["sharing_action"], "manual");
    settings["sharing_action"] = json!("auto_ban");
    let (status, body) = c.admin("PUT", &path, Some(settings)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Bob uses the flag made for Alice: both get a strike and a warning, neither is named.
    let (_, first) = c.submit(&bob, id, "KYMO{box_aaaa1111}").await;
    assert_eq!(first["sharing"]["status"], "warning", "{first}");
    assert_eq!((strikes(alice_id).await, strikes(bob_id).await), (1, 1));
    for (token, other) in [(alice.clone(), "bob"), (bob.clone(), "alice")] {
        let seen = notices(token).await;
        assert!(seen.contains("flag_sharing_warning"), "{seen}");
        assert!(!seen.contains(other), "the notice names nobody: {seen}");
    }
    // The audit has an entry for each side, with the other side's id.
    let (_, page) = c
        .admin("GET", "/admin/monitor/audit?action=flag_shared", None)
        .await;
    let entries = page["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2, "{page}");
    let details: Vec<&str> = entries
        .iter()
        .map(|e| e["detail"].as_str().unwrap())
        .collect();
    assert!(
        details
            .iter()
            .any(|d| d.contains("role=sender") && d.contains(&format!("other=user {bob_id}"))),
        "{details:?}"
    );
    assert!(
        details
            .iter()
            .any(|d| d.contains("role=receiver") && d.contains(&format!("other=user {alice_id}"))),
        "{details:?}"
    );

    // The rules say both sides are sanctioned.
    // Past the warnings, both are sanctioned.
    let (_, second) = c.submit(&bob, id, "KYMO{box_aaaa1111}").await;
    assert_eq!(second["sharing"]["status"], "banned", "{second}");
    let (_, bans) = c.admin("GET", "/admin/monitor/bans", None).await;
    let banned: Vec<String> = bans["bans"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|b| b["lifted_at"].is_null())
        .map(|b| b["subject"].as_str().unwrap().to_owned())
        .collect();
    assert!(
        banned.contains(&alice_id.to_string()) && banned.contains(&bob_id.to_string()),
        "{bans}"
    );
}
