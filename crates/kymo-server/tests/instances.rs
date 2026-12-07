use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kymo_instances::{FakeRuntime, Policy, ResourceCaps};
use kymo_server::state::InstanceSetup;
use kymo_server::{AppState, db, instances, router, verify_store};
use serde_json::{Value, json};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery";
const PLAYER_PASSWORD: &str = "a long player password";
/// 2026-01-01T00:00:00Z
const T0: i64 = 1_767_225_600;
const FLAG: &str = "KYMO{one}";

struct World {
    app: Router,
    clock: Arc<AtomicI64>,
}

impl World {
    fn set_time(&self, t: i64) {
        self.clock.store(t, Ordering::SeqCst);
    }
}

async fn world(runtime: Option<(Arc<FakeRuntime>, Policy)>) -> (World, AppState) {
    let pool = db::connect("sqlite::memory:").await.unwrap();
    let clock = Arc::new(AtomicI64::new(T0));
    let shared = Arc::clone(&clock);
    let mut state = AppState::new(pool, PASSWORD)
        .unwrap()
        .with_clock(Arc::new(move || shared.load(Ordering::SeqCst)));
    if let Some((fake, policy)) = runtime {
        state = state.with_instances(InstanceSetup {
            runtime: fake,
            policy,
            caps: ResourceCaps::default(),
            public_host: "play.example.org".into(),
            reap_grace_secs: 5,
        });
    }
    (
        World {
            app: router(state.clone()),
            clock,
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
    fake: Arc<FakeRuntime>,
    admin: String,
    event_id: i64,
    slug: String,
    category: i64,
}

impl Ctx {
    async fn new(policy: Policy) -> Ctx {
        let fake = Arc::new(FakeRuntime::new());
        let (w, state) = world(Some((Arc::clone(&fake), policy))).await;
        Ctx::build(w, state, fake).await
    }

    async fn without_runtime() -> Ctx {
        let (w, state) = world(None).await;
        Ctx::build(w, state, Arc::new(FakeRuntime::new())).await
    }

    async fn build(w: World, state: AppState, fake: Arc<FakeRuntime>) -> Ctx {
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
            fake,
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

    /// A published challenge; `extra` overrides the default body.
    async fn challenge(&self, extra: Value) -> i64 {
        let mut body = json!({
            "category_id": self.category,
            "title": "Box",
            "description": "connect to it",
            "scoring": { "kind": "static", "points": 100 },
            "flag": { "kind": "static", "value": FLAG },
            "requires_instance": true,
            "instance_config": spec(600),
        });
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        let (status, created) = self
            .admin(
                "POST",
                &format!("/admin/events/{}/challenges", self.event_id),
                Some(body),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{created}");
        let id = created["id"].as_i64().unwrap();
        let (status, body) = self
            .admin("POST", &format!("/admin/challenges/{id}/publish"), None)
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        id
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

    async fn act(
        &self,
        token: &str,
        method: &str,
        challenge: i64,
        tail: &str,
    ) -> (StatusCode, Value) {
        call(
            &self.w.app,
            method,
            &format!(
                "/api/v1/events/{}/challenges/{challenge}/instance{tail}",
                self.slug
            ),
            Some(token),
            None,
        )
        .await
    }

    /// A registered player in a live event.
    async fn live_player(&self, name: &str) -> String {
        let (token, _) = player(&self.w.app, name).await;
        self.register(&token).await;
        token
    }
}

fn roomy() -> Policy {
    Policy {
        restart_cooldown_secs: 30,
        max_starts: 5,
        max_concurrent: 1,
    }
}

#[tokio::test]
async fn instances_are_unavailable_without_a_runtime() {
    let c = Ctx::without_runtime().await;
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    let (status, body) = c.act(&alice, "POST", id, "").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
}

#[tokio::test]
async fn start_show_and_stop_never_leak_the_container_setup() {
    let c = Ctx::new(roomy()).await;
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;

    let (status, none) = c.act(&alice, "GET", id, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(none["state"], "none");

    let (status, started) = c.act(&alice, "POST", id, "").await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    assert_eq!(started["state"], "running");
    assert_eq!(started["host"], "play.example.org");
    assert!(started["port"].as_i64().unwrap() > 0);
    assert_eq!(started["remaining_secs"], 600);
    let text = started.to_string();
    for secret in [
        "do-not-leak",
        "registry.example.org",
        "SECRET_SEED",
        "fake-",
    ] {
        assert!(!text.contains(secret), "leaked {secret}: {text}");
    }
    assert_eq!(c.fake.running_count(), 1);
    let handle = c.fake.list_handles()[0].clone();
    let limits = c.fake.spec_of(&handle).unwrap();
    assert_eq!(
        (limits.cpu_millis, limits.memory_mb, limits.pids),
        (500, 256, 128)
    );

    let (status, stopped) = c.act(&alice, "DELETE", id, "").await;
    assert_eq!(status, StatusCode::OK, "{stopped}");
    assert_eq!(stopped["state"], "stopped");
    assert!(stopped["host"].is_null());
    assert_eq!(c.fake.running_count(), 0);

    let (status, _) = c.act(&alice, "DELETE", id, "").await;
    assert_eq!(status, StatusCode::CONFLICT, "nothing left to stop");
}

#[tokio::test]
async fn one_instance_at_a_time_and_restart_waits_for_the_cooldown() {
    let c = Ctx::new(roomy()).await;
    let a = c.challenge(json!({ "title": "A" })).await;
    let b = c.challenge(json!({ "title": "B" })).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;

    let (status, first) = c.act(&alice, "POST", a, "").await;
    assert_eq!(status, StatusCode::CREATED);
    // A second click on Start gives back the run in progress: same run, no new start used.
    let (status, again) = c.act(&alice, "POST", a, "").await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["id"], first["id"]);
    assert_eq!(again["resumed"], true);
    assert_eq!(again["starts_used"], first["starts_used"]);
    assert_eq!(c.fake.running_count(), 1, "no second container");
    let (status, body) = c.act(&alice, "POST", b, "").await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    let (status, body) = c.act(&alice, "POST", a, "/restart").await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body["error"].as_str().unwrap().contains("30 seconds"));

    c.w.set_time(T0 + 31);
    let (status, body) = c.act(&alice, "POST", a, "/restart").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["starts_used"], 2);
    assert_eq!(c.fake.running_count(), 1, "the old container is gone");
}

#[tokio::test]
async fn the_start_budget_is_enforced_and_failed_starts_are_free() {
    let policy = Policy {
        restart_cooldown_secs: 0,
        max_starts: 5,
        max_concurrent: 1,
    };
    let c = Ctx::new(policy).await;
    // This challenge's own override (2) applies instead of the event's default budget.
    let id = c.challenge(json!({ "max_starts": 2 })).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;

    c.fake.set_fail_starts(true);
    let (status, _) = c.act(&alice, "POST", id, "").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    c.fake.set_fail_starts(false);

    assert_eq!(c.act(&alice, "POST", id, "").await.0, StatusCode::CREATED);
    assert_eq!(
        c.act(&alice, "POST", id, "/restart").await.0,
        StatusCode::OK
    );
    let (status, body) = c.act(&alice, "POST", id, "/restart").await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body["error"].as_str().unwrap().contains("limit of 2"));
}

#[tokio::test]
async fn the_start_budget_follows_the_events_default_unless_the_challenge_overrides_it() {
    let c = Ctx::new(roomy()).await;
    let plain = c.challenge(json!({ "title": "Plain" })).await;
    let overridden = c
        .challenge(json!({ "title": "Harder", "max_starts": 2 }))
        .await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;

    // No event settings saved yet: the platform default of 5 applies to a challenge with no
    // override of its own.
    let (_, none) = c.act(&alice, "GET", plain, "").await;
    assert_eq!(none["starts_max"], 5);

    // The event lowers its own default; the plain challenge follows it.
    let (status, body) = c
        .admin(
            "PUT",
            &format!("/admin/events/{}/max-starts", c.event_id),
            Some(json!({ "max_starts": 3 })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, lowered) = c.act(&alice, "GET", plain, "").await;
    assert_eq!(
        lowered["starts_max"], 3,
        "follows the lowered event default"
    );

    // The harder challenge keeps its own override regardless of the event's default.
    let (_, over) = c.act(&alice, "GET", overridden, "").await;
    assert_eq!(over["starts_max"], 2, "its own override wins");
}

#[tokio::test]
async fn the_start_budget_default_is_not_gated_to_jeopardy_events() {
    let fake = Arc::new(FakeRuntime::new());
    let (w, _state) = world(Some((Arc::clone(&fake), roomy()))).await;
    let admin = admin_token(&w.app).await;
    let (status, event) = call(
        &w.app,
        "POST",
        "/api/v1/admin/events",
        Some(&admin),
        Some(json!({ "name": "Open Cup", "kind": "tournament", "mode": "solo" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{event}");
    let event_id = event["id"].as_i64().unwrap();

    // The Jeopardy-only settings endpoint still refuses a tournament event: this is not that.
    let (status, _) = call(
        &w.app,
        "PUT",
        &format!("/api/v1/admin/events/{event_id}/jeopardy"),
        Some(&admin),
        Some(json!({ "tie_breaks": [], "rate_max_attempts": 10, "rate_window_secs": 60, "rate_lockout_secs": 60 })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a tournament is not a Jeopardy event"
    );

    // The start budget default is its own, separate setting, and it does apply: unlike
    // `/jeopardy` above, this one is never kind-gated.
    let (status, body) = call(
        &w.app,
        "PUT",
        &format!("/api/v1/admin/events/{event_id}/max-starts"),
        Some(&admin),
        Some(json!({ "max_starts": 2 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["max_starts"], 2);
    assert_eq!(body["kind"], "tournament");

    // Out of range is refused the same way it would be for a Jeopardy event.
    let (status, body) = call(
        &w.app,
        "PUT",
        &format!("/api/v1/admin/events/{event_id}/max-starts"),
        Some(&admin),
        Some(json!({ "max_starts": 0 })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test]
async fn an_expired_instance_reads_expired_refuses_actions_and_is_reaped() {
    let c = Ctx::new(roomy()).await;
    let id = c.challenge(json!({ "instance_config": spec(60) })).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    assert_eq!(c.act(&alice, "POST", id, "").await.0, StatusCode::CREATED);

    c.w.set_time(T0 + 60);
    let (_, view) = c.act(&alice, "GET", id, "").await;
    assert_eq!(view["state"], "expired");
    assert!(view["host"].is_null());
    assert_eq!(
        c.act(&alice, "POST", id, "/restart").await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        c.act(&alice, "DELETE", id, "").await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(c.fake.running_count(), 1, "still inside the grace period");

    c.w.set_time(T0 + 65);
    assert_eq!(instances::reap(&c.state).await.unwrap(), 1);
    assert_eq!(c.fake.running_count(), 0);

    let (status, again) = c.act(&alice, "POST", id, "").await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "a fresh start is a new run: {again}"
    );
    assert_eq!(again["starts_used"], 2);
}

#[tokio::test]
async fn instances_follow_the_event_clock() {
    let c = Ctx::new(roomy()).await;
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;

    let (status, _) = c.act(&alice, "POST", id, "").await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "registration only: not live yet"
    );

    c.set_state("live").await;
    c.set_state("paused").await;
    assert_eq!(
        c.act(&alice, "POST", id, "").await.0,
        StatusCode::CONFLICT,
        "paused"
    );

    c.set_state("live").await;
    assert_eq!(c.act(&alice, "POST", id, "").await.0, StatusCode::CREATED);

    c.set_state("ended").await;
    assert_eq!(
        instances::reap(&c.state).await.unwrap(),
        1,
        "ending the event stops it"
    );
    assert_eq!(c.fake.running_count(), 0);
}

#[tokio::test]
async fn a_retired_challenge_stops_its_instances_and_refuses_new_ones() {
    let c = Ctx::new(roomy()).await;
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    assert_eq!(c.act(&alice, "POST", id, "").await.0, StatusCode::CREATED);

    let (status, body) = c
        .admin("POST", &format!("/admin/challenges/{id}/retire"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(instances::reap(&c.state).await.unwrap(), 1);
    assert_eq!(c.fake.running_count(), 0);
    assert_eq!(c.act(&alice, "POST", id, "").await.0, StatusCode::CONFLICT);
}

#[tokio::test]
async fn unpublishing_a_challenge_makes_it_a_draft_and_stops_every_instance_at_once() {
    let c = Ctx::new(roomy()).await;
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    let bob = c.live_player("bob").await;
    c.set_state("live").await;
    assert_eq!(c.act(&alice, "POST", id, "").await.0, StatusCode::CREATED);
    assert_eq!(c.act(&bob, "POST", id, "").await.0, StatusCode::CREATED);
    assert_eq!(c.fake.running_count(), 2);

    let (status, body) = c
        .admin("POST", &format!("/admin/challenges/{id}/unpublish"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["state"], "draft");
    assert_eq!(c.fake.running_count(), 0, "no waiting for the reaper");
    assert_eq!(c.act(&alice, "POST", id, "").await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn orphaned_containers_are_removed_but_live_ones_are_kept() {
    let c = Ctx::new(roomy()).await;
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    assert_eq!(c.act(&alice, "POST", id, "").await.0, StatusCode::CREATED);
    c.fake
        .add_orphan("9999", serde_json::from_value(spec(60)).unwrap());
    assert_eq!(c.fake.running_count(), 2);
    assert_eq!(instances::reap(&c.state).await.unwrap(), 1);
    assert_eq!(c.fake.running_count(), 1);
}

#[tokio::test]
async fn instances_belong_to_their_owner_and_only_instance_challenges_have_them() {
    let c = Ctx::new(roomy()).await;
    let id = c.challenge(json!({})).await;
    let plain = c
        .challenge(json!({ "title": "Plain", "requires_instance": false, "instance_config": null }))
        .await;
    let alice = c.live_player("alice").await;
    let bob = c.live_player("bob").await;
    c.set_state("live").await;
    assert_eq!(c.act(&alice, "POST", id, "").await.0, StatusCode::CREATED);

    let (_, bobs) = c.act(&bob, "GET", id, "").await;
    assert_eq!(bobs["state"], "none", "bob does not see alice's run");
    assert_eq!(c.act(&bob, "DELETE", id, "").await.0, StatusCode::CONFLICT);
    assert_eq!(
        c.act(&alice, "POST", plain, "").await.0,
        StatusCode::NOT_FOUND
    );
    let (status, _) = call(
        &c.w.app,
        "GET",
        &format!("/api/v1/events/{}/challenges/{id}/instance", c.slug),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn an_instance_challenge_needs_a_valid_setup_and_unregistered_players_are_refused() {
    let c = Ctx::new(roomy()).await;
    let base = format!("/admin/events/{}/challenges", c.event_id);
    let mut body = json!({
        "category_id": c.category,
        "title": "Box",
        "description": "x",
        "scoring": { "kind": "static", "points": 100 },
        "flag": { "kind": "static", "value": FLAG },
        "requires_instance": true,
    });
    let (status, _) = c.admin("POST", &base, Some(body.clone())).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "no config");

    for bad in [
        json!({ "image": "-v /:/host", "port": 80, "cpu_millis": 100, "memory_mb": 64, "pids": 32, "ttl_secs": 60 }),
        json!({ "image": "ok:1", "port": 80, "cpu_millis": 99999, "memory_mb": 64, "pids": 32, "ttl_secs": 60 }),
        json!({ "image": "ok:1", "port": 80, "cpu_millis": 100, "memory_mb": 64, "pids": 32, "ttl_secs": 999999 }),
    ] {
        body["instance_config"] = bad;
        let (status, reply) = c.admin("POST", &base, Some(body.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{reply}");
    }

    let id = c.challenge(json!({})).await;
    let (stranger, _) = player(&c.w.app, "stranger").await;
    c.set_state("live").await;
    assert_eq!(
        c.act(&stranger, "POST", id, "").await.0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn a_run_whose_host_cannot_be_reached_still_ends_and_never_blocks_the_next_start() {
    let c = Ctx::new(roomy()).await;
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    let (_, started) = c.act(&alice, "POST", id, "").await;
    let run = started["id"].as_i64().unwrap();

    // The lab host drops off the network: stopping fails on its side.
    c.fake.set_fail_stops(true);
    let (status, stopped) = c
        .admin("DELETE", &format!("/admin/instances/{run}"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{stopped}");
    assert_eq!(
        stopped["state"], "stopped",
        "the run is over on the platform even though the host was not reached"
    );
    assert_eq!(
        c.fake.running_count(),
        1,
        "the container is the host's to remove"
    );

    // The player is not stuck behind it: a new start goes through once the cooldown is over.
    c.set_time_forward(31);
    let (status, again) = c.act(&alice, "POST", id, "").await;
    assert_eq!(status, StatusCode::CREATED, "{again}");
    assert_ne!(again["id"].as_i64().unwrap(), run);

    // When the host is back, the orphan pass removes the one nobody owns.
    c.fake.set_fail_stops(false);
    kymo_server::instances::reap(&c.state).await.unwrap();
    assert_eq!(c.fake.running_count(), 1, "only the new run is left");
}

#[tokio::test]
async fn admins_search_instances_by_time_and_stop_many_at_once() {
    let c = Ctx::new(roomy()).await;
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    let bob = c.live_player("bob").await;
    c.set_state("live").await;
    let (_, a) = c.act(&alice, "POST", id, "").await;
    let (_, b) = c.act(&bob, "POST", id, "").await;
    let (run_a, run_b) = (a["id"].as_i64().unwrap(), b["id"].as_i64().unwrap());
    let base = format!("/admin/events/{}/instances", c.event_id);

    let (_, all) = c.admin("GET", &base, None).await;
    assert_eq!(all["total"], 2);
    let (_, by_name) = c.admin("GET", &format!("{base}?q=bob"), None).await;
    assert_eq!(by_name["total"], 1);
    assert_eq!(by_name["instances"][0]["id"], run_b);
    let (_, by_run) = c.admin("GET", &format!("{base}?q=%23{run_a}"), None).await;
    assert_eq!(by_run["instances"][0]["id"], run_a);
    // Percent and underscore are text, not wildcards.
    let (_, wild) = c.admin("GET", &format!("{base}?q=%25"), None).await;
    assert_eq!(wild["total"], 0);
    // A period before anything started finds nothing; one around now finds both.
    let (_, early) = c.admin("GET", &format!("{base}?to=1"), None).await;
    assert_eq!(early["total"], 0);
    let (_, now) = c
        .admin(
            "GET",
            &format!("{base}?from=1&to=99999999999&live=true"),
            None,
        )
        .await;
    assert_eq!(now["total"], 2);

    // A player cannot stop in bulk; the picked runs of another event are skipped.
    let stop = format!("{base}/stop");
    let (status, _) = call(
        &c.w.app,
        "POST",
        &format!("/api/v1{stop}"),
        Some(&alice),
        Some(json!({ "ids": [run_b] })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = c.admin("POST", &stop, Some(json!({}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "nothing picked");

    let (status, one) = c
        .admin("POST", &stop, Some(json!({ "ids": [run_a] })))
        .await;
    assert_eq!(status, StatusCode::OK, "{one}");
    assert_eq!(one["stopped"], 1);
    assert_eq!(c.fake.running_count(), 1);

    // Every live one, with the host unreachable: still ended, and said to be left to the host.
    c.fake.set_fail_stops(true);
    let (_, rest) = c
        .admin("POST", &stop, Some(json!({ "all_live": true })))
        .await;
    assert_eq!(rest["stopped"], 1, "{rest}");
    assert_eq!(rest["left_to_host"], 1, "{rest}");
    let (_, live) = c.admin("GET", &format!("{base}?live=true"), None).await;
    assert_eq!(live["total"], 0, "nothing is live on the platform any more");
}

#[tokio::test]
async fn the_admin_list_comes_one_page_at_a_time_with_the_names_in_it() {
    let c = Ctx::new(roomy()).await;
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    let bob = c.live_player("bob").await;
    c.set_state("live").await;
    let (_, a) = c.act(&alice, "POST", id, "").await;
    let (_, b) = c.act(&bob, "POST", id, "").await;
    let (run_a, run_b) = (a["id"].as_i64().unwrap(), b["id"].as_i64().unwrap());
    let base = format!("/admin/events/{}/instances", c.event_id);

    // Newest first, one run to a page: the second page holds the older run, and the total says so.
    let (_, first) = c.admin("GET", &format!("{base}?per_page=1"), None).await;
    assert_eq!(first["instances"].as_array().unwrap().len(), 1);
    assert_eq!(first["instances"][0]["id"], run_b);
    assert_eq!(first["total"], 2);
    assert_eq!(first["live_total"], 2);
    assert_eq!(
        (first["page"].clone(), first["per_page"].clone()),
        (json!(1), json!(1))
    );
    let (_, second) = c
        .admin("GET", &format!("{base}?per_page=1&page=2"), None)
        .await;
    assert_eq!(second["instances"][0]["id"], run_a);
    assert_eq!(second["page"], 2);
    let (_, past) = c
        .admin("GET", &format!("{base}?per_page=1&page=3"), None)
        .await;
    assert_eq!(past["instances"].as_array().unwrap().len(), 0);
    assert_eq!(
        past["total"], 2,
        "a page past the end still says how many there are"
    );
    // Names and the challenge title come with the run, not from a query each.
    assert_eq!(second["instances"][0]["username"], "alice");
    assert!(second["instances"][0]["challenge_title"].is_string());

    // A page is never larger than the server's own limit, whatever is asked.
    let (_, huge) = c
        .admin("GET", &format!("{base}?per_page=100000"), None)
        .await;
    assert_eq!(huge["per_page"], 100);

    // A state narrows the list on the server, and the live count ignores it.
    let (_, running) = c.admin("GET", &format!("{base}?state=running"), None).await;
    assert_eq!(running["total"], 2);
    let (_, stopped) = c.admin("GET", &format!("{base}?state=stopped"), None).await;
    assert_eq!(stopped["total"], 0);
    assert_eq!(stopped["live_total"], 2);
    let (_, expired) = c.admin("GET", &format!("{base}?state=expired"), None).await;
    assert_eq!(expired["total"], 0);
}

#[tokio::test]
async fn admins_list_and_stop_any_run_and_players_cannot() {
    let c = Ctx::new(roomy()).await;
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    let (_, started) = c.act(&alice, "POST", id, "").await;
    let run = started["id"].as_i64().unwrap();

    let (status, list) = c
        .admin(
            "GET",
            &format!("/admin/events/{}/instances", c.event_id),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["instances"][0]["id"], run);
    assert_eq!(list["instances"][0]["state"], "running");
    assert_eq!(
        list["instances"][0]["username"], "alice",
        "owners are named, not numbered"
    );
    assert!(list["instances"][0]["challenge_title"].is_string());
    assert!(
        !list.to_string().contains("fake-"),
        "handles stay server side"
    );

    let (status, _) = call(
        &c.w.app,
        "GET",
        &format!("/api/v1/admin/events/{}/instances", c.event_id),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        &c.w.app,
        "DELETE",
        &format!("/api/v1/admin/instances/{run}"),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, stopped) = c
        .admin("DELETE", &format!("/admin/instances/{run}"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{stopped}");
    assert_eq!(stopped["state"], "stopped");
    assert_eq!(c.fake.running_count(), 0);
}

#[tokio::test]
async fn verifier_runs_are_kept_by_the_platform_and_read_after_the_instance_has_ended() {
    let c = Ctx::new(roomy()).await;
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    let (_, started) = c.act(&alice, "POST", id, "").await;
    let run = started["id"].as_i64().unwrap();
    let path = format!("/admin/instances/{run}/verify-log");
    let list_path = format!("/admin/events/{}/instances", c.event_id);

    // A run with no Verifier and nothing stored has no log, and no summary in the list.
    let (status, _) = c.admin("GET", &path, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, list) = c.admin("GET", &list_path, None).await;
    assert!(list["instances"][0]["verify"].is_null());

    let first = json!({ "at": 100, "millis": 9000, "checks": [
        { "id": "webhook", "state": "fixed", "detail": "" },
        { "id": "profile", "state": "failed", "detail": "a customer made themselves admin" },
        { "id": "secret", "state": "failed", "detail": "the leaked partner key is still accepted" },
    ]});
    let second = json!({ "at": 200, "millis": 8000, "checks": [
        { "id": "webhook", "state": "fixed", "detail": "" },
        { "id": "profile", "state": "fixed", "detail": "" },
        { "id": "secret", "state": "fixed", "detail": "" },
    ]});
    let pool = &c.state.pool;
    assert_eq!(
        verify_store::archive(pool, run, &json!([first]))
            .await
            .unwrap(),
        1
    );
    // Copying again, with a newer log that repeats the old run, adds only what is new.
    assert_eq!(
        verify_store::archive(pool, run, &json!([first, second]))
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        verify_store::archive(pool, run, &json!([first, second]))
            .await
            .unwrap(),
        0,
        "copying is idempotent"
    );

    let (status, body) = c.admin("GET", &path, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["log"].as_array().map(Vec::len), Some(2));
    assert_eq!(body["log"][0]["checks"][2]["state"], "failed");
    assert_eq!(body["log"][1]["passed"], 3);

    // Players never see check output.
    let (status, _) = call(
        &c.w.app,
        "GET",
        &format!("/api/v1{path}"),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // The organizer's list says how far the run got and when every check first went green.
    let (_, list) = c.admin("GET", &list_path, None).await;
    let summary = &list["instances"][0]["verify"];
    assert_eq!(summary["runs"], 2);
    assert_eq!(
        (summary["passed"].as_i64(), summary["total"].as_i64()),
        (Some(3), Some(3))
    );
    assert_eq!(summary["green_at"], 200);

    // Once the instance has ended, the log is still there.
    let (status, _) = c
        .admin("DELETE", &format!("/admin/instances/{run}"), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = c.admin("GET", &path, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["log"].as_array().map(Vec::len), Some(2));
    let (_, list) = c.admin("GET", &list_path, None).await;
    assert_eq!(list["instances"][0]["state"], "stopped");
    assert_eq!(list["instances"][0]["verify"]["runs"], 2);
}

#[tokio::test]
async fn a_published_instance_waits_for_its_port_and_hides_the_address_until_then() {
    let c = Ctx::new(roomy()).await;
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;

    c.fake.set_unreachable(true);
    let (status, started) = c.act(&alice, "POST", id, "").await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    assert_eq!(started["state"], "starting");
    assert!(
        started["host"].is_null() && started["port"].is_null(),
        "{started}"
    );

    c.fake.set_unreachable(false);
    let (_, ready) = c.act(&alice, "GET", id, "").await;
    assert_eq!(ready["state"], "running");
    assert_eq!(ready["host"], "play.example.org");
    assert!(ready["port"].as_i64().unwrap() > 0);

    c.fake.set_exited(&c.fake.list_handles()[0]);
    let (_, dead) = c.act(&alice, "GET", id, "").await;
    assert_eq!(
        (dead["state"].clone(), dead["failure"].clone()),
        (json!("failed"), json!("exited"))
    );
    assert!(dead["host"].is_null());
}

// ---------------------------------------------------------------------------------------------
// Lab hosts: the platform runs an event's instances on another machine through its API.
// ---------------------------------------------------------------------------------------------

use async_trait::async_trait;
use kymo_instances::{
    InstanceRuntime, Managed, RuntimeError, RuntimeStatus, StartRequest, Started,
};
use kymo_lab::server::{Lab, LabConfig};

const LAB_TOKEN: &str = "lab-test-token-with-enough-length-1";

/// A runtime that really listens on each instance's port, so the platform's reachability check
/// (a TCP connect to the lab host's public address) has something to connect to.
struct PortRuntime {
    inner: FakeRuntime,
    listeners: std::sync::Mutex<std::collections::HashMap<String, tokio::task::JoinHandle<()>>>,
    ports: std::sync::Mutex<std::collections::HashMap<String, u16>>,
}

impl PortRuntime {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: FakeRuntime::new(),
            listeners: Default::default(),
            ports: Default::default(),
        })
    }
    fn running(&self) -> usize {
        self.inner.running_count()
    }
}

#[async_trait]
impl InstanceRuntime for PortRuntime {
    async fn start(&self, request: &StartRequest) -> Result<Started, RuntimeError> {
        let started = self.inner.start(request).await?;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        // Like a real service: accept, keep the connection open, wait for the client to speak.
        let task = tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((stream, _)) = listener.accept().await {
                held.push(stream);
            }
        });
        self.listeners
            .lock()
            .unwrap()
            .insert(started.handle.clone(), task);
        self.ports
            .lock()
            .unwrap()
            .insert(started.handle.clone(), port);
        Ok(Started {
            handle: started.handle,
            host_port: port,
            ip: None,
            extra_ports: started.extra_ports,
            ready_secs: started.ready_secs,
            machine: false,
        })
    }
    async fn stop(&self, handle: &str) -> Result<(), RuntimeError> {
        if let Some(task) = self.listeners.lock().unwrap().remove(handle) {
            task.abort();
        }
        self.inner.stop(handle).await
    }
    async fn status(&self, handle: &str) -> Result<RuntimeStatus, RuntimeError> {
        self.inner.status(handle).await
    }
    async fn list_managed(&self) -> Result<Vec<Managed>, RuntimeError> {
        self.inner.list_managed().await
    }
    async fn ensure_lab(&self, n: &str, s: &str) -> Result<(), RuntimeError> {
        self.inner.ensure_lab(n, s).await
    }
    async fn remove_lab(&self, n: &str) -> Result<(), RuntimeError> {
        self.inner.remove_lab(n).await
    }
    async fn reachable(&self, port: u16) -> bool {
        self.inner.reachable(port).await
    }
}

struct LabHost {
    url: String,
    runtime: Arc<PortRuntime>,
    client: kymo_lab::RemoteRuntime,
}

/// A real lab host (the same server `kymo-lab` runs) on loopback, with a manifest for the test
/// challenge's image.
async fn lab_host() -> LabHost {
    lab_host_on(kymo_lab::capacity::MachineSource::Fixed(
        kymo_lab::capacity::Machine {
            mem_total_mb: 64 * 1024,
            mem_available_mb: 60 * 1024,
            disk_total_mb: 100_000,
            disk_free_mb: 90_000,
        },
    ))
    .await
}

/// A lab host whose machine reads as given, so a test decides how full it is.
async fn lab_host_on(machine: kymo_lab::capacity::MachineSource) -> LabHost {
    let manifest: kymo_lab::Manifest = serde_json::from_value(json!({
        "artifact": "registry.example.org/ctf/web-1:1.0",
        "port": 8000,
        "env_allow": ["SECRET_SEED"],
        "max_ttl_secs": 600,
    }))
    .unwrap();
    let mut cfg = LabConfig::new("test-lab", LAB_TOKEN);
    cfg.manifests = vec![manifest];
    cfg.machine = machine;
    let runtime = PortRuntime::new();
    let lab = Lab::new(cfg, runtime.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    tokio::spawn(kymo_lab::server::serve(
        listener,
        kymo_lab::server::router(lab),
        None,
        std::future::pending(),
    ));
    let client = kymo_lab::RemoteRuntime::new(&url, LAB_TOKEN, None, "127.0.0.1").unwrap();
    LabHost {
        url,
        runtime,
        client,
    }
}

impl Ctx {
    /// Adds a lab host through the admin API and returns its id.
    async fn add_lab(&self, name: &str, url: &str, token: &str) -> (StatusCode, Value) {
        self.admin(
            "POST",
            "/admin/labs",
            Some(
                json!({ "name": name, "api_url": url, "token": token, "public_host": "127.0.0.1" }),
            ),
        )
        .await
    }

    async fn use_lab(&self, lab: Option<i64>) -> (StatusCode, Value) {
        self.admin(
            "PUT",
            &format!("/admin/events/{}/lab", self.event_id),
            Some(json!({ "lab_host_id": lab })),
        )
        .await
    }
}

#[tokio::test]
async fn the_platform_copies_the_lab_hosts_own_log_once_each_and_keeps_it() {
    let lab = lab_host().await;
    let c = Ctx::new(roomy()).await;
    let (_, added) = c.add_lab("Lab A", &lab.url, LAB_TOKEN).await;
    let lab_id = added["lab"]["id"].as_i64().unwrap();
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    assert_eq!(c.use_lab(Some(lab_id)).await.0, StatusCode::OK);
    let (status, started) = c.act(&alice, "POST", id, "").await;
    assert_eq!(status, StatusCode::CREATED, "{started}");

    let count = || async {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM lab_host_log WHERE lab_host_id = ?")
            .bind(lab_id)
            .fetch_one(&c.state.pool)
            .await
            .unwrap()
    };
    assert_eq!(
        count().await,
        0,
        "nothing is copied until the platform asks"
    );
    kymo_server::labs::refresh_health(&c.state).await;
    let first = count().await;
    assert!(first >= 1, "the host's create line was copied");
    let create: (String, String) = sqlx::query_as(
        "SELECT action, name FROM lab_host_log WHERE action = 'create' AND lab_host_id = ?",
    )
    .bind(lab_id)
    .fetch_one(&c.state.pool)
    .await
    .unwrap();
    assert!(
        create.1.starts_with(&format!("kymo-c{id}-u")),
        "{}",
        create.1
    );

    // Asking again copies only what is new: each line is kept once.
    kymo_server::labs::refresh_health(&c.state).await;
    assert_eq!(count().await, first);
    let (status, _) = c.act(&alice, "DELETE", id, "").await;
    assert_eq!(status, StatusCode::OK);
    kymo_server::labs::refresh_health(&c.state).await;
    assert!(count().await > first, "the stop is copied too");
}

#[tokio::test]
async fn an_event_on_a_lab_host_runs_its_instances_there_and_players_get_the_labs_address() {
    let lab = lab_host().await;
    let c = Ctx::new(roomy()).await;
    let (status, added) = c.add_lab("Lab A", &lab.url, LAB_TOKEN).await;
    assert_eq!(status, StatusCode::CREATED, "{added}");
    assert_eq!(added["check"]["ok"], true, "{added}");
    assert_eq!(added["check"]["health"]["mode"], "manifest");
    assert!(
        !added.to_string().contains(LAB_TOKEN),
        "the token is never sent back"
    );
    let lab_id = added["lab"]["id"].as_i64().unwrap();

    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    assert_eq!(c.use_lab(Some(lab_id)).await.0, StatusCode::OK);

    let (status, started) = c.act(&alice, "POST", id, "").await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    assert_eq!(started["state"], "running", "{started}");
    assert_eq!(
        started["host"], "127.0.0.1",
        "the lab host's address, not this server's"
    );
    assert_eq!(c.fake.running_count(), 0, "nothing ran on this machine");
    assert_eq!(lab.runtime.running(), 1, "it ran on the lab host");

    // The platform built the name and recorded it; the lab host runs it under that name.
    let row: (String, Option<i64>, String) = sqlx::query_as(
        "SELECT name, lab_host_id, public_host FROM instance ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&c.state.pool)
    .await
    .unwrap();
    assert!(row.0.starts_with(&format!("kymo-c{id}-u")), "{}", row.0);
    assert_eq!((row.1, row.2.as_str()), (Some(lab_id), "127.0.0.1"));
    let listed = lab.client.instances().await.unwrap();
    assert_eq!(listed[0].name, row.0);
    assert_eq!(
        listed[0].meta.get("challenge").map(String::as_str),
        Some(id.to_string().as_str())
    );
    assert!(
        !started.to_string().contains("SECRET_SEED"),
        "setup never leaks"
    );

    // Restart goes to the same lab host as well, and replaces the container there.
    c.set_time_forward(40);
    let (status, again) = c.act(&alice, "POST", id, "/restart").await;
    assert!(status.is_success(), "{again}");
    assert_eq!(again["state"], "running", "{again}");
    assert_eq!(
        lab.runtime.running(),
        1,
        "the old container was replaced, not added to"
    );
    assert_eq!(c.fake.running_count(), 0);

    let (status, stopped) = c.act(&alice, "DELETE", id, "").await;
    assert_eq!(status, StatusCode::OK, "{stopped}");
    assert_eq!(lab.runtime.running(), 0, "stopped on the lab host");
}

#[tokio::test]
async fn a_challenge_can_run_on_its_own_lab_host_while_the_event_keeps_another() {
    let lab = lab_host().await;
    let c = Ctx::new(roomy()).await;
    let (_, added) = c.add_lab("Lab A", &lab.url, LAB_TOKEN).await;
    let lab_id = added["lab"]["id"].as_i64().unwrap();
    let on_lab = c.challenge(json!({})).await;
    let on_event = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    let bob = c.live_player("bob").await;
    c.set_state("live").await;

    // Only the first challenge is sent to the lab host; the event itself stays on this server.
    let (status, body) = c
        .admin(
            "PUT",
            &format!("/admin/challenges/{on_lab}/lab"),
            Some(json!({ "lab_host_id": lab_id })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, bad) = c
        .admin(
            "PUT",
            &format!("/admin/challenges/{on_lab}/lab"),
            Some(json!({ "lab_host_id": 999 })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");

    let (status, started) = c.act(&alice, "POST", on_lab, "").await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    assert_eq!(lab.runtime.running(), 1, "it ran on its own lab host");
    assert_eq!(c.fake.running_count(), 0);
    let (status, started) = c.act(&bob, "POST", on_event, "").await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    assert_eq!(c.fake.running_count(), 1, "the other follows the event");
    assert_eq!(lab.runtime.running(), 1);

    // Players are told where each one runs, and the list says which host.
    let (status, list) = call(
        &c.w.app,
        "GET",
        &format!("/api/v1/events/{}/challenges", c.slug),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let host = |id: i64| {
        list["challenges"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["id"] == id)
            .unwrap()["lab_host_id"]
            .clone()
    };
    assert_eq!(host(on_lab), json!(lab_id));
    assert_eq!(host(on_event), Value::Null);

    // Not while it is running; after a stop it can follow the event again.
    let (status, busy) = c
        .admin(
            "PUT",
            &format!("/admin/challenges/{on_lab}/lab"),
            Some(json!({ "lab_host_id": null })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{busy}");
    assert_eq!(c.act(&alice, "DELETE", on_lab, "").await.0, StatusCode::OK);
    let (status, _) = c
        .admin(
            "PUT",
            &format!("/admin/challenges/{on_lab}/lab"),
            Some(json!({ "lab_host_id": null })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
}

impl Ctx {
    fn set_time_forward(&self, secs: i64) {
        self.w.clock.fetch_add(secs, Ordering::SeqCst);
    }
}

#[tokio::test]
async fn lab_hosts_are_for_admins_and_every_field_is_checked() {
    let lab = lab_host().await;
    let c = Ctx::new(roomy()).await;
    let (alice, _) = player(&c.w.app, "alice").await;
    for (method, uri) in [
        ("GET", "/api/v1/admin/labs"),
        ("POST", "/api/v1/admin/labs"),
    ] {
        let (status, _) = call(&c.w.app, method, uri, Some(&alice), Some(json!({}))).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}");
    }
    let bad = |body: Value| async { c.admin("POST", "/admin/labs", Some(body)).await.0 };
    let base = json!({ "name": "Lab", "api_url": lab.url, "token": LAB_TOKEN, "public_host": "127.0.0.1" });
    let with = |k: &str, v: Value| {
        let mut b = base.clone();
        b[k] = v;
        b
    };
    assert_eq!(
        bad(with("api_url", json!("ftp://x"))).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        bad(with("token", json!("short"))).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(bad(with("name", json!("x"))).await, StatusCode::BAD_REQUEST);
    assert_eq!(
        bad(with("public_host", json!("not a host!"))).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        bad(with("fingerprint", json!("zz"))).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        bad(with("fingerprint", json!("AB".repeat(32)))).await,
        StatusCode::BAD_REQUEST,
        "a pin needs https"
    );

    let (status, made) = c.admin("POST", "/admin/labs", Some(base.clone())).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(bad(base).await, StatusCode::CONFLICT, "names are unique");
    let id = made["lab"]["id"].as_i64().unwrap();

    // An update with no token keeps the stored one, so the lab host still answers.
    let (status, updated) = c
        .admin(
            "PUT",
            &format!("/admin/labs/{id}"),
            Some(json!({ "name": "Renamed", "public_host": "play.example.org" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["lab"]["name"], "Renamed");
    assert_eq!(updated["lab"]["public_host"], "play.example.org");
    let (_, tested) = c
        .admin("POST", &format!("/admin/labs/{id}/test"), None)
        .await;
    assert_eq!(tested["ok"], true, "{tested}");
    assert!(!updated.to_string().contains(LAB_TOKEN));
    let (_, list) = c.admin("GET", "/admin/labs", None).await;
    assert_eq!(list["labs"][0]["events"], 0);
    assert!(!list.to_string().contains(LAB_TOKEN));
}

#[tokio::test]
async fn a_wrong_token_or_an_unreachable_lab_host_is_reported_and_a_start_fails_cleanly() {
    let lab = lab_host().await;
    let c = Ctx::new(roomy()).await;
    let (_, wrong) = c
        .add_lab("Wrong token", &lab.url, "another-token-another-token-1234")
        .await;
    assert_eq!(wrong["check"]["ok"], false, "{wrong}");
    assert!(
        wrong["check"]["error"]
            .as_str()
            .unwrap()
            .contains("refused"),
        "{wrong}"
    );

    let (_, down) = c.add_lab("Down", "http://127.0.0.1:1", LAB_TOKEN).await;
    assert_eq!(down["check"]["ok"], false);
    let down_id = down["lab"]["id"].as_i64().unwrap();

    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    assert_eq!(c.use_lab(Some(down_id)).await.0, StatusCode::OK);
    let (status, body) = c.act(&alice, "POST", id, "").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    let live: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM instance WHERE state IN ('starting','running')")
            .fetch_one(&c.state.pool)
            .await
            .unwrap();
    assert_eq!(live, 0, "a failed start leaves no live run");

    // Operations sees the lab host as down and the platform as degraded.
    let (_, health) = c.admin("GET", "/admin/ops/health", None).await;
    let labs = health["labs"].as_array().unwrap();
    assert!(
        labs.iter()
            .any(|l| l["name"] == "Down" && l["reachable"] == false),
        "{health}"
    );
    assert_eq!(health["status"], "degraded");
}

#[tokio::test]
async fn the_reaper_removes_orphans_on_a_lab_host_but_keeps_what_the_platform_owns() {
    let lab = lab_host().await;
    let c = Ctx::new(roomy()).await;
    let (_, added) = c.add_lab("Lab A", &lab.url, LAB_TOKEN).await;
    let lab_id = added["lab"]["id"].as_i64().unwrap();
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    c.use_lab(Some(lab_id)).await;
    let (_, started) = c.act(&alice, "POST", id, "").await;
    assert_eq!(started["state"], "running", "{started}");

    // A run the lab host has but the platform does not list, as a crash between the two leaves.
    let orphan = |instance_id: &str, name: &str| kymo_instances::StartRequest {
        files: Vec::new(),
        instance_id: instance_id.into(),
        spec: InstanceSpecLike::spec(),
        placement: kymo_instances::Placement::Published,
        name: Some(name.into()),
        meta: vec![],
    };
    lab.client
        .start(&orphan("99999", "kymo-c9-u9-aaaaaa"))
        .await
        .unwrap();
    // Another platform sharing the lab host: its instance is never this platform's orphan.
    lab.client
        .start(&orphan("ffff0000-5", "kymo-c9-u9-ffffff"))
        .await
        .unwrap();
    assert_eq!(lab.runtime.running(), 3);
    let ended = instances::reap(&c.state).await.unwrap();
    assert!(ended >= 1, "ended {ended}");
    assert_eq!(
        lab.runtime.running(),
        2,
        "the orphan went; the player's instance and the other platform's stayed"
    );

    // The admin view flags what the platform does not know, and reconcile removes it, along
    // with a container the lab host never recorded.
    lab.client
        .start(&orphan("88888", "kymo-c9-u9-bbbbbb"))
        .await
        .unwrap();
    lab.runtime
        .inner
        .add_orphan("77777", InstanceSpecLike::spec());
    let (_, seen) = c
        .admin("GET", &format!("/admin/labs/{lab_id}/instances"), None)
        .await;
    let unknown = seen["instances"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["known"] == false)
        .count();
    assert_eq!(unknown, 1, "{seen}");
    let (status, done) = c
        .admin("POST", &format!("/admin/labs/{lab_id}/reconcile"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done["removed"].as_array().unwrap().len(), 2, "{done}");
    assert_eq!(
        lab.runtime.running(),
        2,
        "only the player's instance and the other platform's are left"
    );
}

/// The spec FakeRuntime wants for an orphan.
struct InstanceSpecLike;
impl InstanceSpecLike {
    fn spec() -> kymo_instances::InstanceSpec {
        serde_json::from_value(spec(600)).unwrap()
    }
}

#[tokio::test]
async fn a_lab_host_in_use_cannot_be_removed_and_a_switched_off_one_takes_no_new_starts() {
    let lab = lab_host().await;
    let c = Ctx::new(roomy()).await;
    let (_, added) = c.add_lab("Lab A", &lab.url, LAB_TOKEN).await;
    let lab_id = added["lab"]["id"].as_i64().unwrap();
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    assert_eq!(
        c.use_lab(Some(9999)).await.0,
        StatusCode::BAD_REQUEST,
        "no such lab host"
    );
    c.use_lab(Some(lab_id)).await;

    // Used by an event: refused. Running instances: the event cannot be moved.
    assert_eq!(
        c.admin("DELETE", &format!("/admin/labs/{lab_id}"), None)
            .await
            .0,
        StatusCode::CONFLICT
    );
    let (_, started) = c.act(&alice, "POST", id, "").await;
    assert_eq!(started["state"], "running");
    assert_eq!(
        c.use_lab(None).await.0,
        StatusCode::CONFLICT,
        "stop the instances first"
    );

    // Switched off: no new starts, but the running one can still be stopped on the right machine.
    let (status, _) = c
        .admin(
            "PUT",
            &format!("/admin/labs/{lab_id}"),
            Some(json!({ "enabled": false })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, stopped) = c.act(&alice, "DELETE", id, "").await;
    assert_eq!(status, StatusCode::OK, "{stopped}");
    assert_eq!(lab.runtime.running(), 0);
    c.set_time_forward(40);
    let (status, body) = c.act(&alice, "POST", id, "").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");

    // Move the event back to this machine, then the lab host can go.
    assert_eq!(c.use_lab(None).await.0, StatusCode::OK);
    assert_eq!(
        c.admin("DELETE", &format!("/admin/labs/{lab_id}"), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let (_, list) = c.admin("GET", "/admin/labs", None).await;
    assert!(list["labs"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn a_lab_host_refuses_what_its_manifest_does_not_allow_and_the_player_sees_a_plain_failure() {
    let lab = lab_host().await;
    let c = Ctx::new(roomy()).await;
    let (_, added) = c.add_lab("Lab A", &lab.url, LAB_TOKEN).await;
    let lab_id = added["lab"]["id"].as_i64().unwrap();
    // This challenge asks for an image the lab host has no manifest for.
    let other = c
        .challenge(json!({
            "title": "Other",
            "instance_config": { "image": "registry.example.org/ctf/unlisted:1", "port": 80, "cpu_millis": 500, "memory_mb": 128, "pids": 64, "ttl_secs": 600 },
        }))
        .await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    c.use_lab(Some(lab_id)).await;
    let (status, body) = c.act(&alice, "POST", other, "").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert!(
        !body.to_string().contains("manifest"),
        "lab host details stay off the player's screen: {body}"
    );
    assert_eq!(lab.runtime.running(), 0);
}

#[tokio::test]
async fn a_platform_with_no_local_containers_asks_for_a_lab_host_and_the_vpn_needs_a_gateway() {
    let (w, state) = {
        let pool = db::connect("sqlite::memory:").await.unwrap();
        let clock = Arc::new(AtomicI64::new(T0));
        let shared = Arc::clone(&clock);
        let state = AppState::new(pool, PASSWORD)
            .unwrap()
            .with_clock(Arc::new(move || shared.load(Ordering::SeqCst)))
            .with_instances(InstanceSetup {
                runtime: Arc::new(kymo_server::labs::NoLocalRuntime),
                policy: roomy(),
                caps: ResourceCaps::default(),
                public_host: "127.0.0.1".into(),
                reap_grace_secs: 5,
            });
        (
            World {
                app: router(state.clone()),
                clock,
            },
            state,
        )
    };
    let c = Ctx::build(w, state, Arc::new(FakeRuntime::new())).await;
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    let (status, body) = c.act(&alice, "POST", id, "").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(
        body["error"].as_str().unwrap().contains("lab host"),
        "{body}"
    );

    // With a lab host chosen it works; the VPN is another matter when this server has none.
    let lab = lab_host().await;
    let (_, added) = c.add_lab("Lab A", &lab.url, LAB_TOKEN).await;
    c.use_lab(added["lab"]["id"].as_i64()).await;
    let (status, started) = c.act(&alice, "POST", id, "").await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    assert_eq!(started["state"], "running");
    let (status, refused) = c
        .admin(
            "PUT",
            &format!("/admin/events/{}/network", c.event_id),
            Some(json!({ "mode": "vpn" })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    assert!(
        refused["error"].as_str().unwrap().contains("VPN"),
        "{refused}"
    );
}

#[tokio::test]
async fn a_machine_with_several_services_shows_them_all_and_gets_the_boot_time_it_asked_for() {
    let c = Ctx::new(roomy()).await;
    c.fake.set_extras(
        vec![kymo_instances::ExtraPort {
            name: "ssh".into(),
            guest: 22,
            host: 41022,
        }],
        Some(300),
    );
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;

    // Answers at once: the address is shown together with every other service, by name.
    let (status, started) = c.act(&alice, "POST", id, "").await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    assert_eq!(started["state"], "running", "{started}");
    assert_eq!(
        started["services"],
        json!([{ "name": "ssh", "port": 41022 }])
    );
    let ready: Option<i64> =
        sqlx::query_scalar("SELECT ready_secs FROM instance ORDER BY id DESC LIMIT 1")
            .fetch_one(&c.state.pool)
            .await
            .unwrap();
    assert_eq!(ready, Some(300));
    let (_, mine) = call(
        &c.w.app,
        "GET",
        &format!("/api/v1/events/{}/instances", c.slug),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(
        mine["instances"][0]["services"],
        json!([{ "name": "ssh", "port": 41022 }])
    );
    c.act(&alice, "DELETE", id, "").await;
    c.set_time_forward(40);

    // Slow to answer: still starting after the usual minute, failed only after its own limit, and
    // no address (and no extra services) is shown before it answers.
    c.fake.set_unreachable(true);
    let (_, slow) = c.act(&alice, "POST", id, "").await;
    assert_eq!(slow["state"], "starting", "{slow}");
    assert_eq!(
        slow["services"],
        json!([]),
        "nothing is shown before the service answers"
    );
    assert!(slow["host"].is_null());
    c.set_time_forward(100);
    let (_, later) = c.act(&alice, "GET", id, "").await;
    assert_eq!(
        later["state"], "starting",
        "a machine gets its boot time: {later}"
    );
    c.set_time_forward(250);
    let (_, late) = c.act(&alice, "GET", id, "").await;
    assert_eq!(late["state"], "failed", "{late}");
    assert_eq!(late["failure"], "never_ready");
}

#[tokio::test]
async fn the_console_view_is_for_admins_and_only_for_machines() {
    let lab = lab_host().await;
    let c = Ctx::new(roomy()).await;
    let (_, added) = c.add_lab("Lab A", &lab.url, LAB_TOKEN).await;
    let lab_id = added["lab"]["id"].as_i64().unwrap();
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    c.use_lab(Some(lab_id)).await;
    c.act(&alice, "POST", id, "").await;
    let name = lab.client.instances().await.unwrap().remove(0).name;

    let uri = format!("/api/v1/admin/labs/{lab_id}/instances/{name}/screen");
    let (status, _) = call(&c.w.app, "GET", &uri, Some(&alice), None).await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "a player cannot see a console"
    );
    let (status, body) = call(&c.w.app, "GET", &uri, Some(&c.admin), None).await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "a container has no screen: {body}"
    );
    assert!(
        body["error"].as_str().unwrap().contains("virtual machine"),
        "{body}"
    );
}

#[tokio::test]
async fn operations_degrade_when_a_live_event_depends_on_a_lab_host_that_is_off_or_down() {
    let lab = lab_host().await;
    let c = Ctx::new(roomy()).await;
    let (_, added) = c.add_lab("Lab A", &lab.url, LAB_TOKEN).await;
    let lab_id = added["lab"]["id"].as_i64().unwrap();
    let _ = c.challenge(json!({})).await;
    c.set_state("live").await;

    // Healthy, and no event depends on it yet: green.
    let (_, health) = c.admin("GET", "/admin/ops/health", None).await;
    assert_eq!(health["status"], "ok", "{health}");
    c.use_lab(Some(lab_id)).await;
    let (_, health) = c.admin("GET", "/admin/ops/health", None).await;
    assert_eq!(health["status"], "ok", "{health}");
    assert_eq!(health["labs"][0]["live_events"], 1);

    // Switched off while the live event uses it: players cannot start anything, so it is degraded.
    c.admin(
        "PUT",
        &format!("/admin/labs/{lab_id}"),
        Some(json!({ "enabled": false })),
    )
    .await;
    let (_, health) = c.admin("GET", "/admin/ops/health", None).await;
    assert_eq!(health["status"], "degraded", "{health}");

    // Switched off with no event depending on it is only a lab host that is off: still fine.
    c.use_lab(None).await;
    let (_, health) = c.admin("GET", "/admin/ops/health", None).await;
    assert_eq!(health["status"], "ok", "{health}");
    assert_eq!(health["labs"][0]["live_events"], 0);
}

// ---- Several lab hosts for one event: placement, the guard, shared instances ----

fn machine(mem_mb: u64) -> kymo_lab::capacity::MachineSource {
    kymo_lab::capacity::MachineSource::Fixed(kymo_lab::capacity::Machine {
        mem_total_mb: mem_mb,
        mem_available_mb: mem_mb,
        disk_total_mb: 100_000,
        disk_free_mb: 90_000,
    })
}

fn guard_settings(guard: Option<i64>, placement_enabled: bool) -> Value {
    json!({
        "placement_enabled": placement_enabled,
        "guard_pct": guard,
        "headroom_mb": 0,
        "capacity_basis": "actual",
        "alert_critical_pct": 95,
        "settle_secs": null,
    })
}

impl Ctx {
    async fn lab(&self, name: &str, lab: &LabHost, tags: &[&str]) -> i64 {
        let (status, added) = self
            .admin(
                "POST",
                "/admin/labs",
                Some(json!({ "name": name, "api_url": lab.url, "token": LAB_TOKEN, "public_host": "127.0.0.1", "tags": tags })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{added}");
        added["lab"]["id"].as_i64().unwrap()
    }

    async fn settings(&self, id: i64, settings: Value) {
        let (status, body) = self
            .admin(
                "PUT",
                &format!("/admin/labs/{id}"),
                Some(json!({ "settings": settings })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        kymo_server::labs::refresh_health(&self.state).await;
    }

    async fn lab_hosts(&self, body: Value) -> (StatusCode, Value) {
        self.admin(
            "PUT",
            &format!("/admin/events/{}/lab-hosts", self.event_id),
            Some(body),
        )
        .await
    }

    async fn assigned(&self, user: i64) -> Option<i64> {
        sqlx::query_scalar(
            "SELECT lab_host_id FROM event_host_assignment WHERE event_id = ? AND scorer_kind = 'user' AND scorer_id = ?",
        )
        .bind(self.event_id)
        .bind(user)
        .fetch_optional(&self.state.pool)
        .await
        .unwrap()
    }

    async fn joined(&self, name: &str) -> (String, i64) {
        let (token, id) = player(&self.w.app, name).await;
        self.register(&token).await;
        (token, id)
    }

    async fn player_view(&self, token: &str) -> Value {
        let (status, body) = call(
            &self.w.app,
            "GET",
            &format!("/api/v1/events/{}/lab-hosts", self.slug),
            Some(token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    async fn switch_to(&self, token: &str, host: i64) -> (StatusCode, Value) {
        call(
            &self.w.app,
            "POST",
            &format!("/api/v1/events/{}/lab-host", self.slug),
            Some(token),
            Some(json!({ "lab_host_id": host })),
        )
        .await
    }
}

#[tokio::test]
async fn load_balance_spreads_players_at_join_and_fill_first_fills_in_order() {
    let (a, b) = (
        lab_host_on(machine(1024)).await,
        lab_host_on(machine(1024)).await,
    );
    let c = Ctx::new(roomy()).await;
    let ha = c.lab("Lab A", &a, &["docker"]).await;
    let hb = c.lab("Lab B", &b, &["docker"]).await;
    for h in [ha, hb] {
        c.settings(h, guard_settings(Some(100), true)).await;
    }
    c.challenge(json!({})).await;
    let (status, body) = c
        .lab_hosts(json!({ "placement": "load_balance", "lab_hosts": [ha, hb] }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, alice) = c.joined("alice").await;
    let (_, bob) = c.joined("bob").await;
    assert_eq!(
        c.assigned(alice).await,
        Some(ha),
        "a tie goes to the first host"
    );
    assert_eq!(
        c.assigned(bob).await,
        Some(hb),
        "alice counts at the event's instance memory, so bob gets the emptier host"
    );

    // Fill first, threshold 50: 256 MiB per placed player on 1024 MiB.
    let c = Ctx::new(roomy()).await;
    let ha = c.lab("Lab A", &a, &[]).await;
    let hb = c.lab("Lab B", &b, &[]).await;
    for h in [ha, hb] {
        c.settings(h, guard_settings(Some(100), true)).await;
    }
    c.challenge(json!({})).await;
    let (status, body) = c
        .lab_hosts(
            json!({ "placement": "fill_first", "fill_threshold_pct": 50, "lab_hosts": [ha, hb] }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut placed = Vec::new();
    for name in ["player1", "player2", "player3"] {
        let (_, id) = c.joined(name).await;
        placed.push(c.assigned(id).await.unwrap());
    }
    assert_eq!(placed, vec![ha, ha, hb]);
}

#[tokio::test]
async fn an_unused_assignment_moves_silently_and_a_used_one_stays() {
    let (a, b) = (lab_host().await, lab_host().await);
    let c = Ctx::new(roomy()).await;
    let ha = c.lab("Lab A", &a, &[]).await;
    let hb = c.lab("Lab B", &b, &[]).await;
    let id = c.challenge(json!({})).await;
    c.lab_hosts(json!({ "placement": "load_balance", "lab_hosts": [ha, hb] }))
        .await;
    let (alice, alice_id) = c.joined("alice").await;
    assert_eq!(c.assigned(alice_id).await, Some(ha));

    // Lab A is drained before alice used it: she is moved without a word.
    c.settings(ha, guard_settings(Some(90), false)).await;
    let view = c.player_view(&alice).await;
    assert_eq!(view["current"], hb, "{view}");
    assert!(
        !view.to_string().contains("lab host"),
        "players are told about VPNs, never lab hosts"
    );

    c.set_state("live").await;
    let (status, started) = c.act(&alice, "POST", id, "").await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    assert_eq!(b.runtime.running(), 1, "the start used her assigned host");

    // Used now: draining Lab B no longer moves her.
    c.settings(ha, guard_settings(Some(90), true)).await;
    c.settings(hb, guard_settings(Some(90), false)).await;
    assert_eq!(c.player_view(&alice).await["current"], hb);
}

#[tokio::test]
async fn a_switch_needs_no_running_instance_and_revokes_the_old_vpn_client() {
    let (a, b) = (lab_host().await, lab_host().await);
    let c = Ctx::new(roomy()).await;
    let ha = c.lab("Lab A", &a, &[]).await;
    let hb = c.lab("Lab B", &b, &[]).await;
    let id = c.challenge(json!({})).await;
    c.lab_hosts(json!({ "placement": "load_balance", "lab_hosts": [ha, hb] }))
        .await;
    let (alice, alice_id) = c.joined("alice").await;
    c.set_state("live").await;
    assert_eq!(c.act(&alice, "POST", id, "").await.0, StatusCode::CREATED);
    sqlx::query("INSERT INTO vpn_client (user_id, lab_host_id, idx, serial, issued_at, expires_at) VALUES (?, ?, 1, 'serial-a', 0, 9999999999)")
        .bind(alice_id)
        .bind(ha)
        .execute(&c.state.pool)
        .await
        .unwrap();

    let (status, body) = c.switch_to(&alice, hb).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        body.to_string()
            .contains("You have running instances on this VPN"),
        "{body}"
    );

    assert_eq!(c.act(&alice, "DELETE", id, "").await.0, StatusCode::OK);
    let (status, view) = c.switch_to(&alice, hb).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["current"], hb);
    let left: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM vpn_client WHERE user_id = ? AND lab_host_id = ?")
            .bind(alice_id)
            .bind(ha)
            .fetch_one(&c.state.pool)
            .await
            .unwrap();
    let revoked: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM vpn_revoked WHERE serial = 'serial-a'")
            .fetch_one(&c.state.pool)
            .await
            .unwrap();
    assert_eq!((left, revoked), (0, 1), "one active profile at a time");

    // The next start runs on the new host, once the restart cooldown has passed.
    c.set_time_forward(31);
    assert_eq!(c.act(&alice, "POST", id, "").await.0, StatusCode::CREATED);
    assert_eq!((a.runtime.running(), b.runtime.running()), (0, 1));

    // Switching off per event.
    c.act(&alice, "DELETE", id, "").await;
    c.set_state("paused").await;
    let (status, body) = c
        .lab_hosts(
            json!({ "placement": "load_balance", "lab_hosts": [ha, hb], "host_switching": false }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(c.switch_to(&alice, ha).await.0, StatusCode::CONFLICT);
}

#[tokio::test]
async fn the_lab_host_set_cannot_change_while_instances_run() {
    let (a, b) = (lab_host().await, lab_host().await);
    let c = Ctx::new(roomy()).await;
    let ha = c.lab("Lab A", &a, &[]).await;
    let hb = c.lab("Lab B", &b, &[]).await;
    let id = c.challenge(json!({})).await;
    c.lab_hosts(json!({ "placement": "load_balance", "lab_hosts": [ha] }))
        .await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    assert_eq!(c.act(&alice, "POST", id, "").await.0, StatusCode::CREATED);
    for body in [
        json!({ "placement": "load_balance", "lab_hosts": [ha, hb] }),
        json!({ "placement": "fill_first", "lab_hosts": [ha] }),
        json!({ "placement": "load_balance", "lab_hosts": [ha], "instance_mode": "shared" }),
    ] {
        let (status, reply) = c.lab_hosts(body).await;
        assert_eq!(status, StatusCode::CONFLICT, "{reply}");
    }
    // Settings that leave the hosts alone still change.
    let (status, reply) = c
        .lab_hosts(
            json!({ "placement": "load_balance", "lab_hosts": [ha], "fill_threshold_pct": 70 }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    // This server alone works only with single.
    let (status, _) = c
        .lab_hosts(json!({ "placement": "load_balance", "lab_hosts": [] }))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_host_without_the_challenges_tag_refuses_it_with_a_clear_message() {
    let a = lab_host().await;
    let c = Ctx::new(roomy()).await;
    let ha = c.lab("Lab A", &a, &["docker"]).await;
    let id = c.challenge(json!({})).await;
    let (status, body) = c
        .admin(
            "PUT",
            &format!("/admin/challenges/{id}/placement"),
            Some(json!({ "requires_tag": "windows" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    c.lab_hosts(json!({ "placement": "load_balance", "lab_hosts": [ha] }))
        .await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    let (status, body) = c.act(&alice, "POST", id, "").await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    // The player gets one short line, with no word about tags, windows or lab hosts.
    let said = body.to_string();
    assert!(said.contains("can't start on your VPN"), "{body}");
    assert!(
        !said.contains("windows") && !said.contains("lab host"),
        "{body}"
    );
    assert_eq!(a.runtime.running(), 0);
}

#[tokio::test]
async fn players_are_placed_on_a_host_that_can_run_the_events_challenges() {
    let (a, b) = (lab_host().await, lab_host().await);
    let c = Ctx::new(roomy()).await;
    // Lab A comes first and is as empty as Lab B, but it cannot run what the event needs.
    let ha = c.lab("Lab A", &a, &["docker"]).await;
    let hb = c.lab("Lab B", &b, &["docker", "windows"]).await;
    let id = c.challenge(json!({})).await;
    let (status, body) = c
        .admin(
            "PUT",
            &format!("/admin/challenges/{id}/placement"),
            Some(json!({ "requires_tag": "windows" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    c.lab_hosts(json!({ "placement": "load_balance", "lab_hosts": [ha, hb] }))
        .await;
    let (alice, alice_id) = c.joined("alice").await;
    let (_, bob_id) = c.joined("bob").await;
    assert_eq!(
        c.assigned(alice_id).await,
        Some(hb),
        "the tie would have gone to Lab A"
    );
    assert_eq!(c.assigned(bob_id).await, Some(hb));

    // The player sees both VPNs, and which challenges each one cannot run.
    let c_title = "Box".to_owned();
    let view = c.player_view(&alice).await;
    let hosts = view["hosts"].as_array().unwrap();
    assert_eq!(hosts.len(), 2, "{view}");
    let blocked = |host: i64| -> Vec<String> {
        hosts
            .iter()
            .find(|h| h["id"].as_i64() == Some(host))
            .unwrap()["blocked"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t.as_str().unwrap().to_owned())
            .collect()
    };
    assert!(blocked(hb).is_empty(), "{view}");
    assert_eq!(blocked(ha), vec![c_title], "{view}");
    assert!(!view.to_string().contains("lab host"), "{view}");

    // The organizer's list names the players, not their numbers.
    let (status, listed) = c
        .admin(
            "GET",
            &format!("/admin/events/{}/lab-hosts", c.event_id),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    let mut who: Vec<&str> = listed["assignments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    who.sort_unstable();
    assert_eq!(who, vec!["alice", "bob"], "{listed}");
}

#[tokio::test]
async fn the_guard_refuses_new_starts_keeps_running_ones_and_tells_the_organizers_once() {
    // Room for five instances of 256 MiB at a guard of 100.
    let a = lab_host_on(machine(5 * 256)).await;
    let c = Ctx::new(roomy()).await;
    let ha = c.lab("Lab A", &a, &[]).await;
    c.settings(ha, guard_settings(Some(100), true)).await;
    let id = c.challenge(json!({})).await;
    assert_eq!(c.use_lab(Some(ha)).await.0, StatusCode::OK);
    let mut players = Vec::new();
    for i in 0..6 {
        players.push(c.live_player(&format!("player{i}")).await);
    }
    c.set_state("live").await;
    for p in &players[..5] {
        let (status, body) = c.act(p, "POST", id, "").await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let (status, body) = c.act(&players[5], "POST", id, "").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(
        body["error"], "All VPNs are full right now. Try again in a few minutes.",
        "{body}"
    );
    assert_eq!(
        a.runtime.running(),
        5,
        "running instances are never touched"
    );

    kymo_server::labs::refresh_health(&c.state).await;
    kymo_server::labs::refresh_health(&c.state).await;
    let warnings: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM audit WHERE action = 'lab_host_warning'")
            .fetch_one(&c.state.pool)
            .await
            .unwrap();
    assert_eq!(warnings, 1, "one alert per condition");

    // The pre-check refuses at once now that the host said it is at its guard.
    let (status, _) = c.act(&players[5], "POST", id, "").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);

    // Health samples are kept and returned.
    let (status, history) = c
        .admin("GET", &format!("/admin/labs/{ha}/health-history"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{history}");
    assert!(
        !history["points"].as_array().unwrap().is_empty(),
        "{history}"
    );
    assert_eq!(history["guard_pct"], 100);
}

#[tokio::test]
async fn an_older_host_without_memory_numbers_still_places_and_runs() {
    let a = lab_host_on(kymo_lab::capacity::MachineSource::None).await;
    let c = Ctx::new(roomy()).await;
    let ha = c.lab("Lab A", &a, &[]).await;
    let id = c.challenge(json!({})).await;
    c.lab_hosts(json!({ "placement": "load_balance", "lab_hosts": [ha] }))
        .await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    let (_, pool) = c
        .admin(
            "GET",
            &format!("/admin/events/{}/lab-hosts", c.event_id),
            None,
        )
        .await;
    assert_eq!(pool["hosts"][0]["estimated"], true, "{pool}");
    assert_eq!(c.act(&alice, "POST", id, "").await.0, StatusCode::CREATED);
}

#[tokio::test]
async fn a_shared_instance_is_booted_once_joined_by_others_and_removed_by_the_last_leave() {
    let a = lab_host().await;
    let c = Ctx::new(roomy()).await;
    let ha = c.lab("Lab A", &a, &[]).await;
    let id = c.challenge(json!({})).await;
    let (status, body) = c
        .admin(
            "PUT",
            &format!("/admin/challenges/{id}/placement"),
            Some(json!({ "shareable": true, "max_users_per_instance": 2 })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(c.use_lab(Some(ha)).await.0, StatusCode::OK);
    let (status, body) = c
        .lab_hosts(json!({ "placement": "single", "instance_mode": "shared" }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let alice = c.live_player("alice").await;
    let bob = c.live_player("bob").await;
    let carol = c.live_player("carol").await;
    c.set_state("live").await;

    let (_, first) = c.act(&alice, "POST", id, "").await;
    let (_, second) = c.act(&bob, "POST", id, "").await;
    assert_eq!(first["id"], second["id"], "bob joined alice's instance");
    assert_eq!(a.runtime.running(), 1);
    let (_, third) = c.act(&carol, "POST", id, "").await;
    assert_ne!(
        third["id"], first["id"],
        "two per instance: carol gets a replica"
    );
    assert_eq!(a.runtime.running(), 2);

    assert_eq!(c.act(&alice, "DELETE", id, "").await.0, StatusCode::OK);
    assert_eq!(a.runtime.running(), 2, "bob still uses it");
    assert_eq!(c.act(&bob, "DELETE", id, "").await.0, StatusCode::OK);
    assert_eq!(a.runtime.running(), 1, "the last leave removed it");
    assert_eq!(
        c.act(&carol, "POST", id, "/restart").await.0,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn shared_instances_need_a_static_flag() {
    let c = Ctx::new(roomy()).await;
    let id = c.challenge(json!({})).await;
    // A flag made for each participant.
    sqlx::query("UPDATE challenge SET flag_mode = 'dynamic' WHERE id = ?")
        .bind(id)
        .execute(&c.state.pool)
        .await
        .unwrap();
    let (status, body) = c
        .admin(
            "PUT",
            &format!("/admin/challenges/{id}/placement"),
            Some(json!({ "shareable": true })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body.to_string()
            .contains("shared instances need a static flag"),
        "{body}"
    );
}

#[tokio::test]
async fn a_valid_flag_stops_the_players_instance_unless_the_event_keeps_it() {
    let c = Ctx::new(Policy {
        max_concurrent: 2,
        ..roomy()
    })
    .await;
    let id = c.challenge(json!({})).await;
    let kept = c.challenge(json!({ "title": "Kept" })).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    let submit = |challenge: i64, flag: &'static str| {
        let c = &c;
        let alice = alice.clone();
        async move {
            call(
                &c.w.app,
                "POST",
                &format!("/api/v1/events/{}/challenges/{challenge}/submit", c.slug),
                Some(&alice),
                Some(json!({ "flag": flag })),
            )
            .await
        }
    };

    let (status, started) = c.act(&alice, "POST", id, "").await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    assert_eq!(c.fake.running_count(), 1);
    // A wrong flag leaves it running.
    let (_, wrong) = submit(id, "KYMO{nope}").await;
    assert_eq!(wrong["correct"], false, "{wrong}");
    assert_eq!(c.fake.running_count(), 1);
    // The right one solves it and the instance is gone, the same way a player stop ends it.
    let (status, solved) = submit(id, FLAG).await;
    assert_eq!(status, StatusCode::OK, "{solved}");
    assert_eq!(solved["correct"], true);
    assert_eq!(solved["instance_stopped"], true, "{solved}");
    assert_eq!(c.fake.running_count(), 0);
    let (_, now) = c.act(&alice, "GET", id, "").await;
    assert_eq!(now["state"], "stopped", "{now}");

    // An event that keeps solved instances leaves them running.
    sqlx::query("UPDATE event SET stop_on_solve = 0 WHERE id = ?")
        .bind(c.event_id)
        .execute(&c.state.pool)
        .await
        .unwrap();
    let (status, _) = c.act(&alice, "POST", kept, "").await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, solved) = submit(kept, FLAG).await;
    assert_eq!(solved["correct"], true, "{solved}");
    assert!(solved.get("instance_stopped").is_none(), "{solved}");
    assert_eq!(c.fake.running_count(), 1);
}

#[tokio::test]
async fn a_machine_without_a_vpn_lists_its_forwarded_ports_and_one_on_a_vpn_is_a_bare_address() {
    let c = Ctx::new(roomy()).await;
    c.fake.set_extras(
        vec![kymo_instances::ExtraPort {
            name: "https".into(),
            guest: 443,
            host: 41198,
        }],
        None,
    );
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    let (status, started) = c.act(&alice, "POST", id, "").await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    let port = started["port"].as_i64().unwrap();
    let mark = |sql: &'static str| {
        let c = &c;
        async move { sqlx::query(sql).execute(&c.state.pool).await.unwrap() }
    };

    // Published ports: the forwarded ones are the only way in, so the player gets them all.
    mark("UPDATE instance SET machine = 1").await;
    let (_, shown) = c.act(&alice, "GET", id, "").await;
    assert_eq!(shown["machine"], true, "{shown}");
    assert_eq!(shown["port"], port, "{shown}");
    assert_eq!(
        shown["services"],
        json!([{ "name": "https", "port": 41198 }])
    );

    // On the player's lab network every port is open: the address alone, the player scans it.
    mark("UPDATE instance SET lab_ip = '10.77.0.5'").await;
    let (_, shown) = c.act(&alice, "GET", id, "").await;
    assert_eq!(shown["host"], "10.77.0.5", "{shown}");
    assert!(shown["port"].is_null(), "{shown}");
    assert_eq!(shown["services"], json!([]));
}

#[tokio::test]
async fn players_are_handed_over_when_their_lab_host_is_switched_off_or_goes_down() {
    let (a, b) = (lab_host().await, lab_host().await);
    let c = Ctx::new(roomy()).await;
    let ha = c.lab("Lab A", &a, &[]).await;
    let hb = c.lab("Lab B", &b, &[]).await;
    let id = c.challenge(json!({})).await;
    c.lab_hosts(json!({ "placement": "load_balance", "lab_hosts": [ha, hb] }))
        .await;
    let (alice, alice_id) = c.joined("alice").await;
    let (bob, bob_id) = c.joined("bob").await;
    c.set_state("live").await;
    assert_eq!(c.assigned(alice_id).await, Some(ha));
    assert_eq!(c.assigned(bob_id).await, Some(hb));
    assert_eq!(c.act(&alice, "POST", id, "").await.0, StatusCode::CREATED);
    assert_eq!(c.act(&bob, "POST", id, "").await.0, StatusCode::CREATED);

    // Lab A is switched off: alice's running instance is left alone, and she moves once it ends.
    c.admin(
        "PUT",
        &format!("/admin/labs/{ha}"),
        Some(json!({ "enabled": false })),
    )
    .await;
    kymo_server::placement::failover_sweep(&c.state)
        .await
        .unwrap();
    assert_eq!(c.assigned(alice_id).await, Some(ha), "still running there");
    assert_eq!(a.runtime.running(), 1);
    assert_eq!(c.act(&alice, "DELETE", id, "").await.0, StatusCode::OK);
    kymo_server::placement::failover_sweep(&c.state)
        .await
        .unwrap();
    assert_eq!(c.assigned(alice_id).await, Some(hb), "handed over to Lab B");
    let notices: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM notice WHERE user_id = ? AND kind = 'host_switched'",
    )
    .bind(alice_id)
    .fetch_one(&c.state.pool)
    .await
    .unwrap();
    assert_eq!(notices, 1, "she is told to download her new profile");

    // Lab A back on; Lab B goes down: bob's run is lost with it, the start is not counted, and
    // he lands on Lab A.
    c.admin(
        "PUT",
        &format!("/admin/labs/{ha}"),
        Some(json!({ "enabled": true })),
    )
    .await;
    sqlx::query("UPDATE lab_host SET last_error = 'connection refused' WHERE id = ?")
        .bind(hb)
        .execute(&c.state.pool)
        .await
        .unwrap();
    kymo_server::placement::failover_sweep(&c.state)
        .await
        .unwrap();
    assert_eq!(c.assigned(bob_id).await, Some(ha));
    let (state, failure): (String, Option<String>) = sqlx::query_as(
        "SELECT state, failure FROM instance WHERE scorer_kind = 'user' AND scorer_id = ? ORDER BY id DESC LIMIT 1",
    )
    .bind(bob_id)
    .fetch_one(&c.state.pool)
    .await
    .unwrap();
    assert_eq!(
        (state.as_str(), failure.as_deref()),
        ("failed", Some("host_lost"))
    );
    c.set_time_forward(31);
    assert_eq!(c.act(&bob, "POST", id, "").await.0, StatusCode::CREATED);
    assert_eq!(a.runtime.running(), 1, "bob's new run is on Lab A");
}

/// In a tournament match a solved challenge stops its instance, so the next one can start under a
/// one-at-a-time policy, and the end of the match stops what the losing side still runs.
#[tokio::test]
async fn a_match_stops_solved_instances_and_everything_once_it_is_over() {
    let fake = Arc::new(FakeRuntime::new());
    let (w, _state) = world(Some((Arc::clone(&fake), roomy()))).await;
    let app = &w.app;
    let admin = admin_token(app).await;
    let api = |m: &'static str, uri: String, token: String, body: Option<Value>| async move {
        call(app, m, &format!("/api/v1{uri}"), Some(&token), body).await
    };
    let (_, t) = api(
        "POST",
        "/tournaments".into(),
        admin.clone(),
        Some(json!({ "name": "Box Cup", "format": "single_elimination" })),
    )
    .await;
    let (tid, eid, slug) = (
        t["id"].as_i64().unwrap(),
        t["event_id"].as_i64().unwrap(),
        t["slug"].as_str().unwrap().to_owned(),
    );
    api(
        "PUT",
        format!("/admin/events/{eid}"),
        admin.clone(),
        Some(json!({ "mode": "solo" })),
    )
    .await;
    api(
        "POST",
        format!("/admin/events/{eid}/state"),
        admin.clone(),
        Some(json!({ "state": "registration_open" })),
    )
    .await;
    let (_, cat) = api(
        "POST",
        format!("/admin/events/{eid}/categories"),
        admin.clone(),
        Some(json!({ "name": "Web" })),
    )
    .await;
    let mut ids = Vec::new();
    for (title, flag) in [("One", "KYMO{one}"), ("Two", "KYMO{two}")] {
        let (status, c) = api(
            "POST",
            format!("/admin/events/{eid}/challenges"),
            admin.clone(),
            Some(json!({
                "category_id": cat["id"], "title": title, "description": "box",
                "scoring": { "kind": "static", "points": 100 },
                "flag": { "kind": "static", "value": flag },
                "requires_instance": true, "instance_config": spec(600),
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{c}");
        let id = c["id"].as_i64().unwrap();
        api(
            "POST",
            format!("/admin/challenges/{id}/publish"),
            admin.clone(),
            None,
        )
        .await;
        ids.push(id);
    }
    let (status, s) = api(
        "PUT",
        format!("/admin/tournaments/{tid}/challenge-settings"),
        admin.clone(),
        Some(json!({ "assignment": "per_match", "solo": 2, "team": 2, "time_limit": 1800, "win": "race" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{s}");
    let (alice, _) = player(app, "alice").await;
    let (bob, _) = player(app, "bob").await;
    for token in [&alice, &bob] {
        api(
            "POST",
            format!("/events/{slug}/register"),
            token.clone(),
            None,
        )
        .await;
    }
    api(
        "POST",
        format!("/admin/tournaments/{tid}/roster/from-registrations"),
        admin.clone(),
        None,
    )
    .await;
    api(
        "POST",
        format!("/admin/events/{eid}/state"),
        admin.clone(),
        Some(json!({ "state": "live" })),
    )
    .await;
    let (status, started) = api(
        "POST",
        format!("/admin/tournaments/{tid}/start"),
        admin.clone(),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{started}");

    let start = |token: &String, id: i64| {
        api(
            "POST",
            format!("/events/{slug}/challenges/{id}/instance"),
            token.clone(),
            None,
        )
    };
    let answer = |token: &String, id: i64, flag: &'static str| {
        api(
            "POST",
            format!("/tournaments/{slug}/matches/0/challenges/{id}/submit"),
            token.clone(),
            Some(json!({ "value": flag })),
        )
    };
    let settle = || async {
        for _ in 0..50 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    };
    // Opening the match draws its challenges and starts its clock.
    for token in [&alice, &bob] {
        let (status, v) = api(
            "GET",
            format!("/tournaments/{slug}/matches/0/play"),
            token.clone(),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{v}");
    }
    let (status, body) = start(&alice, ids[0]).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(start(&bob, ids[0]).await.0, StatusCode::CREATED);
    assert_eq!(fake.running_count(), 2);

    // Alice solves the first box: its instance stops, so she can start the second.
    let (status, r) = answer(&alice, ids[0], "KYMO{one}").await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(
        fake.running_count(),
        1,
        "alice's solved box is stopped, bob's still runs"
    );
    let (status, body) = start(&alice, ids[1]).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    // She solves the second too and wins the race: bob's box stops with the match.
    let (status, r) = answer(&alice, ids[1], "KYMO{two}").await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["finished"], true, "{r}");
    settle().await;
    assert_eq!(
        fake.running_count(),
        0,
        "nothing runs once the match is over"
    );
}

/// A lab host used only by events that are over can be removed: they let it go. A live event
/// keeps it, and the refusal names that event.
#[tokio::test]
async fn a_lab_host_used_only_by_ended_events_can_be_removed() {
    let lab = lab_host().await;
    let c = Ctx::new(roomy()).await;
    let (_, added) = c.add_lab("Lab A", &lab.url, LAB_TOKEN).await;
    let lab_id = added["lab"]["id"].as_i64().unwrap();
    c.set_state("live").await;
    c.use_lab(Some(lab_id)).await;
    let (status, body) = c
        .admin("DELETE", &format!("/admin/labs/{lab_id}"), None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        body["error"].as_str().unwrap().contains("Spring CTF"),
        "{body}"
    );

    c.set_state("ended").await;
    let (status, body) = c
        .admin("DELETE", &format!("/admin/labs/{lab_id}"), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (_, event) = c
        .admin("GET", &format!("/admin/events/{}", c.event_id), None)
        .await;
    assert!(event["lab_host_id"].is_null(), "{event}");
}

#[tokio::test]
async fn a_challenge_whose_image_the_lab_host_does_not_offer_cannot_be_published() {
    let lab = lab_host().await;
    let c = Ctx::new(roomy()).await;
    let (_, added) = c.add_lab("Lab A", &lab.url, LAB_TOKEN).await;
    let lab_id = added["lab"]["id"].as_i64().unwrap();
    c.use_lab(Some(lab_id)).await;
    let mut config = spec(600);
    config["image"] = json!("registry.example.org/ctf/nope:1");
    let (status, created) = c
        .admin(
            "POST",
            &format!("/admin/events/{}/challenges", c.event_id),
            Some(json!({
                "category_id": c.category,
                "title": "Unknown box",
                "description": "connect to it",
                "scoring": { "kind": "static", "points": 100 },
                "flag": { "kind": "static", "value": FLAG },
                "requires_instance": true,
                "instance_config": config,
            })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let id = created["id"].as_i64().unwrap();
    let (status, body) = c
        .admin("POST", &format!("/admin/challenges/{id}/publish"), None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("no manifest"),
        "{body}"
    );
    // An image the lab host offers is published as before.
    c.challenge(json!({})).await;
}

#[tokio::test]
async fn a_player_is_told_when_the_lab_host_of_their_instance_stops_answering() {
    let lab = lab_host().await;
    let c = Ctx::new(roomy()).await;
    let (_, added) = c.add_lab("Lab A", &lab.url, LAB_TOKEN).await;
    let lab_id = added["lab"]["id"].as_i64().unwrap();
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    c.use_lab(Some(lab_id)).await;
    let (_, started) = c.act(&alice, "POST", id, "").await;
    assert_eq!(started["state"], "running", "{started}");
    let (_, seen) = c.act(&alice, "GET", id, "").await;
    assert_eq!(seen["host_down"], false, "{seen}");
    assert_eq!(seen["ready"], true);

    // The last health check failed: the run is not shown as ready any more.
    kymo_server::lab_store::record_check(&c.state.pool, lab_id, 1, Some("connection refused"))
        .await
        .unwrap();
    let (_, seen) = c.act(&alice, "GET", id, "").await;
    assert_eq!(seen["host_down"], true, "{seen}");
    assert_eq!(seen["ready"], false, "{seen}");
}

/// A lab host that loses an instance while it is away (a reboot) and then answers again: the
/// platform settles the run at the first good health check, without waiting for the player to
/// look, so the run no longer counts as live and the player can start again.
#[tokio::test]
async fn a_lab_host_that_answers_again_settles_the_runs_it_lost() {
    let lab = lab_host().await;
    let c = Ctx::new(roomy()).await;
    let (_, added) = c.add_lab("Lab A", &lab.url, LAB_TOKEN).await;
    let lab_id = added["lab"]["id"].as_i64().unwrap();
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    c.set_state("live").await;
    c.use_lab(Some(lab_id)).await;
    let (_, started) = c.act(&alice, "POST", id, "").await;
    assert_eq!(started["state"], "running", "{started}");

    // The host goes away and comes back without the container.
    kymo_server::lab_store::record_check(&c.state.pool, lab_id, 1, Some("connection refused"))
        .await
        .unwrap();
    let handle = lab.client.list_managed().await.unwrap()[0].handle.clone();
    lab.runtime.inner.stop(&handle).await.unwrap();
    assert_eq!(
        kymo_server::instance_store::live_on(&c.state.pool, Some(lab_id))
            .await
            .unwrap()
            .len(),
        1,
        "still live on the platform while the host is away"
    );

    kymo_server::labs::refresh_one(&c.state, lab_id)
        .await
        .unwrap();
    assert!(
        kymo_server::instance_store::live_on(&c.state.pool, Some(lab_id))
            .await
            .unwrap()
            .is_empty(),
        "settled at the first good health check"
    );
    let (_, seen) = c.act(&alice, "GET", id, "").await;
    assert_eq!(seen["host_down"], false, "{seen}");
    assert_ne!(seen["state"], "running", "{seen}");
}

/// Locking a player out after a round stops their instances. It used to stop them while still
/// holding the write lock, which stopping takes again: the request never answered.
#[tokio::test]
async fn locking_a_player_with_a_running_instance_answers_and_stops_it() {
    let c = Ctx::new(roomy()).await;
    let id = c.challenge(json!({})).await;
    let alice = c.live_player("alice").await;
    let bob = c.live_player("bob").await;
    c.set_state("live").await;
    let rounds = format!("/admin/events/{}/rounds", c.event_id);
    let (status, body) = c
        .admin(
            "PUT",
            &rounds,
            Some(json!({ "enabled": true, "rounds": [{ "minutes": 30, "keep_top": 1 }, { "minutes": 30 }] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    c.admin("POST", &format!("{rounds}/1/start"), None).await;

    // Bob solves and keeps his place; alice runs an instance and is cut.
    let (status, body) = call(
        &c.w.app,
        "POST",
        &format!("/api/v1/events/{}/challenges/{id}/submit", c.slug),
        Some(&bob),
        Some(json!({ "flag": FLAG })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(c.act(&alice, "POST", id, "").await.0, StatusCode::CREATED);
    assert_eq!(c.fake.running_count(), 1);

    let cut = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        c.admin("POST", &format!("{rounds}/1/lock-below"), Some(json!({}))),
    )
    .await
    .expect("the cut answers instead of waiting on its own lock");
    assert_eq!(cut.0, StatusCode::OK, "{}", cut.1);
    assert_eq!(cut.1["locked"], json!(["alice"]));
    assert_eq!(c.fake.running_count(), 0, "alice's instance stopped");

    // Locking one player by hand, with an instance running, answers too.
    c.admin("POST", &format!("{rounds}/unlock-all"), None).await;
    c.set_time_forward(60); // past the restart cooldown
    assert_eq!(c.act(&alice, "POST", id, "").await.0, StatusCode::CREATED);
    let (_, people) = c
        .admin(
            "GET",
            &format!("/admin/events/{}/participants", c.event_id),
            None,
        )
        .await;
    let row = people["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "alice")
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let one = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        c.admin(
            "POST",
            &format!("/admin/events/{}/participants/{row}/lock", c.event_id),
            None,
        ),
    )
    .await
    .expect("locking one player answers");
    assert_eq!(one.0, StatusCode::NO_CONTENT, "{}", one.1);
    assert_eq!(c.fake.running_count(), 0);
}
