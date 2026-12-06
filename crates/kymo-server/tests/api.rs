use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kymo_server::{AppState, db, router};
use serde_json::{Value, json};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery";

async fn app() -> Router {
    let pool = db::connect("sqlite::memory:").await.unwrap();
    router(AppState::new(pool, PASSWORD).unwrap())
}

async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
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

async fn login(app: &Router) -> String {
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

/// Publishes every draft event, so a player may read the tournaments a test created. A draft is
/// the organizers' alone (see `a_draft_is_invisible_to_players` in gate.rs).
async fn open_all(app: &Router, admin: &str) {
    let (_, events) = call(app, "GET", "/api/v1/admin/events", Some(admin), None).await;
    for e in events.as_array().into_iter().flatten() {
        if e["state"] == "draft" {
            let uri = format!("/api/v1/admin/events/{}/state", e["id"]);
            call(
                app,
                "POST",
                &uri,
                Some(admin),
                Some(json!({ "state": "live" })),
            )
            .await;
        }
    }
}

/// A signed in player. Reading anything but the sign in pages needs a session, so the tests that look at
/// what a visitor sees read as this player.
async fn viewer(app: &Router) -> String {
    let creds = json!({ "username": "viewer", "password": "a long enough password" });
    let (status, body) = call(
        app,
        "POST",
        "/api/v1/auth/register",
        None,
        Some(creds.clone()),
    )
    .await;
    if status == StatusCode::CREATED {
        return body["token"].as_str().unwrap().to_owned();
    }
    let (status, body) = call(app, "POST", "/api/v1/auth/player-login", None, Some(creds)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["token"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn admin_routes_require_a_token() {
    let app = app().await;
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/tournaments",
        None,
        Some(json!({"name": "x", "format": "single_elimination"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        Some(json!({ "password": "wrong" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn full_single_elimination_flow() {
    let app = app().await;
    let v = viewer(&app).await;
    let token = login(&app).await;
    let t = Some(token.as_str());

    let (status, created) = call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Spring Cup 26", "format": "single_elimination"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["slug"], "spring-cup-26");
    let id = created["id"].as_i64().unwrap();

    let (status, _) = call(
        &app,
        "PUT",
        &format!("/api/v1/admin/tournaments/{id}/teams"),
        t,
        Some(json!({"teams": [{"name": "a"}, {"name": "A"}]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = call(
        &app,
        "PUT",
        &format!("/api/v1/admin/tournaments/{id}/teams"),
        t,
        Some(json!({"teams": [{"name": "a"}, {"name": "b"}, {"name": "c"}, {"name": "d"}]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, started) = call(
        &app,
        "POST",
        &format!("/api/v1/admin/tournaments/{id}/start"),
        t,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(started["status"], "live");
    assert_eq!(started["bracket"]["matches"].as_array().unwrap().len(), 3);

    let result = |m: usize| format!("/api/v1/admin/tournaments/{id}/matches/{m}/result");
    let (status, _) = call(
        &app,
        "PUT",
        &result(2),
        t,
        Some(json!({"score_a": 1, "score_b": 0})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(
        &app,
        "PUT",
        &result(0),
        t,
        Some(json!({"score_a": 2, "score_b": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    for m in [0, 1, 2] {
        let (status, _) = call(
            &app,
            "PUT",
            &result(m),
            t,
            Some(json!({"score_a": 3, "score_b": 1})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, public) = call(
        &app,
        "GET",
        "/api/v1/tournaments/spring-cup-26",
        Some(v.as_str()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(public["status"], "done");

    let (status, undone) = call(&app, "DELETE", &result(2), t, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(undone["status"], "live");

    let (status, _) = call(
        &app,
        "PUT",
        &format!("/api/v1/admin/tournaments/{id}/teams"),
        t,
        Some(json!({"teams": [{"name": "x"}, {"name": "y"}]})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn duplicate_tournament_names_conflict_and_unknown_slug_is_404() {
    let app = app().await;
    let v = viewer(&app).await;
    let token = login(&app).await;
    let body = json!({"name": "Cup", "format": "double_elimination"});
    let (first, _) = call(
        &app,
        "POST",
        "/api/v1/tournaments",
        Some(&token),
        Some(body.clone()),
    )
    .await;
    let (second, _) = call(
        &app,
        "POST",
        "/api/v1/tournaments",
        Some(&token),
        Some(body),
    )
    .await;
    assert_eq!((first, second), (StatusCode::CREATED, StatusCode::CONFLICT));
    let (status, _) = call(
        &app,
        "GET",
        "/api/v1/tournaments/nope",
        Some(v.as_str()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn repeated_bad_passwords_are_throttled() {
    let app = app().await;
    for _ in 0..5 {
        let (status, _) = call(
            &app,
            "POST",
            "/api/v1/auth/login",
            None,
            Some(json!({ "password": "nope" })),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        Some(json!({ "password": PASSWORD })),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn score_seeding_orders_teams_by_points() {
    let app = app().await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Qualifier", "format": "single_elimination"})),
    )
    .await;
    let teams = json!({"teams": [{"name": "low", "score": 10}, {"name": "top", "score": 900}, {"name": "mid", "score": 400}]});
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(teams),
    )
    .await;
    let (status, started) = call(
        &app,
        "POST",
        "/api/v1/admin/tournaments/1/start",
        t,
        Some(json!({"seeding": "score"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let order: Vec<_> = started["teams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["name"].as_str().unwrap())
        .collect();
    assert_eq!(order, ["top", "mid", "low"]);
}

#[tokio::test]
async fn api_tokens_authenticate_until_revoked_and_sessions_survive_restart() {
    let pool = db::connect("sqlite::memory:").await.unwrap();
    let app = router(AppState::new(pool.clone(), PASSWORD).unwrap());
    let session = login(&app).await;

    let (status, made) = call(
        &app,
        "POST",
        "/api/v1/admin/tokens",
        Some(&session),
        Some(json!({"label": "ci"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let secret = made["token"].as_str().unwrap().to_owned();

    let new_tournament = json!({"name": "Via token", "format": "single_elimination"});
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/tournaments",
        Some(&secret),
        Some(new_tournament),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (_, listed) = call(&app, "GET", "/api/v1/admin/tokens", Some(&session), None).await;
    assert!(listed[0].get("token").is_none());
    let id = listed[0]["id"].as_i64().unwrap();
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/api/v1/admin/tokens/{id}"),
        Some(&session),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, "GET", "/api/v1/admin/tokens", Some(&secret), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let restarted = router(AppState::new(pool, PASSWORD).unwrap());
    let (status, _) = call(
        &restarted,
        "GET",
        "/api/v1/admin/tokens",
        Some(&session),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

/// Plays every ready match (side A wins) through the HTTP API until the tournament is done.
async fn play_out(app: &Router, token: &str, id: i64) -> Value {
    for _ in 0..64 {
        let (_, t) = call(
            app,
            "GET",
            "/api/v1/tournaments/play-off",
            Some(token),
            None,
        )
        .await;
        if t["status"] == "done" {
            return t;
        }
        let ready = t["bracket"]["matches"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| {
                m["score"].is_null()
                    && m["slots"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .all(|s| s["kind"] == "team")
            })
            .map(|m| m["id"].as_u64().unwrap());
        let Some(match_id) = ready else { break };
        let uri = format!("/api/v1/admin/tournaments/{id}/matches/{match_id}/result");
        let (status, _) = call(
            app,
            "PUT",
            &uri,
            Some(token),
            Some(json!({"score_a": 2, "score_b": 1})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    panic!("tournament never finished");
}

#[tokio::test]
async fn double_elimination_plays_to_a_champion_over_the_api() {
    let app = app().await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Play Off", "format": "double_elimination"})),
    )
    .await;
    let roster: Vec<_> = (1..=7)
        .map(|n| json!({"name": format!("team {n}"), "score": 100 - n}))
        .collect();
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(json!({"teams": roster})),
    )
    .await;
    call(
        &app,
        "POST",
        "/api/v1/admin/tournaments/1/start",
        t,
        Some(json!({"seeding": "score"})),
    )
    .await;

    let done = play_out(&app, &token, 1).await;
    assert_eq!(done["status"], "done");
    let champion = done["champion"].as_i64().unwrap();
    let top_seed = done["teams"][0]["id"].as_i64().unwrap();
    assert_eq!(champion, top_seed);
}

#[tokio::test]
async fn forfeit_over_the_api_advances_a_team_and_validates_the_side() {
    let app = app().await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Walkover", "format": "single_elimination"})),
    )
    .await;
    let teams = json!({"teams": [{"name": "a"}, {"name": "b"}, {"name": "c"}, {"name": "d"}]});
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(teams),
    )
    .await;
    call(&app, "POST", "/api/v1/admin/tournaments/1/start", t, None).await;

    let uri = "/api/v1/admin/tournaments/1/matches/0/forfeit";
    let (status, _) = call(&app, "PUT", uri, t, Some(json!({"winner": "C"}))).await;
    assert!(status.is_client_error());
    let (status, out) = call(&app, "PUT", uri, t, Some(json!({"winner": "B"}))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(out["bracket"]["matches"][0]["forfeit"], true);
    assert_eq!(out["bracket"]["matches"][2]["slots"][0]["kind"], "team");
}

#[tokio::test]
async fn third_place_option_adds_a_match_and_keeps_the_champion() {
    let app = app().await;
    let v = viewer(&app).await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    let body = json!({"name": "Bronze", "format": "single_elimination", "third_place": true});
    let (status, created) = call(&app, "POST", "/api/v1/tournaments", t, Some(body)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["third_place"], true);
    let teams = json!({"teams": [{"name": "a"}, {"name": "b"}, {"name": "c"}, {"name": "d"}]});
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(teams),
    )
    .await;
    let (_, started) = call(&app, "POST", "/api/v1/admin/tournaments/1/start", t, None).await;
    assert_eq!(started["bracket"]["matches"].as_array().unwrap().len(), 4);
    let uri = |m: usize| format!("/api/v1/admin/tournaments/1/matches/{m}/result");
    for m in [0, 1, 2] {
        call(
            &app,
            "PUT",
            &uri(m),
            t,
            Some(json!({"score_a": 2, "score_b": 1})),
        )
        .await;
    }
    let (_, done) = call(
        &app,
        "GET",
        "/api/v1/tournaments/bronze",
        Some(v.as_str()),
        None,
    )
    .await;
    assert_eq!(done["status"], "done");
    let (status, _) = call(
        &app,
        "PUT",
        &uri(3),
        t,
        Some(json!({"score_a": 1, "score_b": 0})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn appearance_is_public_editable_by_admins_and_validated() {
    let app = app().await;
    let token = login(&app).await;
    let t = Some(token.as_str());

    let (status, defaults) = call(&app, "GET", "/api/v1/settings", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(defaults["site_name"], "Kymo");

    let custom = json!({"site_name": " HTB Club ", "accent_light": "#aa2200", "accent_dark": "#ff8866", "radius": 14, "font": "serif"});
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/settings",
        None,
        Some(custom.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, saved) = call(&app, "PUT", "/api/v1/admin/settings", t, Some(custom)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(saved["site_name"], "HTB Club");

    let (_, public) = call(&app, "GET", "/api/v1/settings", None, None).await;
    assert_eq!(public["accent_light"], "#aa2200");
    assert_eq!(public["font"], "serif");

    for bad in [
        json!({"site_name": "", "accent_light": "#aa2200", "accent_dark": "#ff8866", "radius": 8, "font": "sans"}),
        json!({"site_name": "x", "accent_light": "red", "accent_dark": "#ff8866", "radius": 8, "font": "sans"}),
        json!({"site_name": "x", "accent_light": "#aa2200", "accent_dark": "#ff8866", "radius": 99, "font": "sans"}),
    ] {
        let (status, _) = call(&app, "PUT", "/api/v1/admin/settings", t, Some(bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    let (status, reset) = call(&app, "DELETE", "/api/v1/admin/settings", t, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(reset["accent_light"], "#0a6fe0");
    let (_, after) = call(&app, "GET", "/api/v1/settings", None, None).await;
    assert_eq!(after["site_name"], "Kymo");
}

#[tokio::test]
async fn list_reports_progress_without_sending_brackets() {
    let app = app().await;
    let v = viewer(&app).await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Progress", "format": "single_elimination"})),
    )
    .await;
    let teams = json!({"teams": [{"name": "a"}, {"name": "b"}, {"name": "c"}, {"name": "d"}]});
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(teams),
    )
    .await;
    call(&app, "POST", "/api/v1/admin/tournaments/1/start", t, None).await;
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/matches/0/result",
        t,
        Some(json!({"score_a": 1, "score_b": 0})),
    )
    .await;
    let (_, list) = call(&app, "GET", "/api/v1/tournaments", Some(v.as_str()), None).await;
    assert_eq!(list[0]["progress"], json!({"played": 1, "total": 3}));
    assert!(list[0]["bracket"].is_null());
}

async fn raw(
    app: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: &str,
) -> (StatusCode, String, String) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json");
    if let Some(t) = token {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    let res = app
        .clone()
        .oneshot(req.body(Body::from(body.to_owned())).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let kind = res
        .headers()
        .get("content-type")
        .map_or(String::new(), |v| v.to_str().unwrap().to_owned());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, kind, String::from_utf8_lossy(&bytes).into_owned())
}

#[tokio::test]
async fn framework_errors_use_the_json_envelope_without_internals() {
    let app = app().await;
    let token = login(&app).await;
    let cases = [
        ("POST", "/api/v1/tournaments", r#"{"name":"#),
        (
            "POST",
            "/api/v1/tournaments",
            r#"{"name":12,"format":"single_elimination"}"#,
        ),
        ("PATCH", "/api/v1/admin/tokens", "{}"),
        ("GET", "/api/v1/does-not-exist", ""),
    ];
    for (method, uri, body) in cases {
        let (status, kind, text) = raw(&app, method, uri, Some(&token), body).await;
        assert!(status.is_client_error(), "{method} {uri}");
        assert!(
            kind.starts_with("application/json"),
            "{method} {uri} gave {kind}"
        );
        assert!(
            !text.contains("deserialize") && !text.contains("serde"),
            "{text}"
        );
        assert!(serde_json::from_str::<Value>(&text).unwrap()["error"].is_string());
    }
}

#[tokio::test]
async fn throttle_is_per_client_and_sends_retry_after() {
    let pool = db::connect("sqlite::memory:").await.unwrap();
    let state = AppState::new(pool, PASSWORD).unwrap();
    let at = |ip: &str, device: Option<&str>| kymo_server::auth::LoginClient {
        ip: ip.parse().unwrap(),
        device: device.map(str::to_owned),
    };
    let (attacker, organizer) = (at("203.0.113.9", None), at("198.51.100.4", None));
    for _ in 0..5 {
        state.record_login(&attacker, "", false);
    }
    assert!(state.login_blocked(&attacker, ""));
    assert!(!state.login_blocked(&organizer, ""));
    state.record_login(&attacker, "", true);
    assert!(!state.login_blocked(&attacker, ""));

    // Ten people behind one public address: one of them mistyping five times is blocked
    // alone, and the others still sign in.
    let venue = "192.0.2.50";
    let typo = at(venue, Some("device-typo-000000001"));
    for _ in 0..5 {
        state.record_login(&typo, "", false);
    }
    assert!(state.login_blocked(&typo, ""));
    for n in 0..9 {
        let neighbour = at(venue, Some(&format!("device-neighbour-{n:04}")));
        assert!(!state.login_blocked(&neighbour, ""), "neighbour {n}");
    }
    // A script inventing a device id per guess still meets the address's limit.
    for n in 0..50 {
        state.record_login(
            &at(venue, Some(&format!("device-rotating-{n:05}"))),
            "",
            false,
        );
    }
    assert!(state.login_blocked(&at(venue, Some("device-brand-new-0001")), ""));
    // A good sign in clears only its own count, not the address's.
    state.record_login(&at(venue, Some("device-rotating-00001")), "", true);
    assert!(state.login_blocked(&at(venue, Some("device-brand-new-0002")), ""));

    let app = router(state);
    for _ in 0..5 {
        raw(
            &app,
            "POST",
            "/api/v1/auth/login",
            None,
            r#"{"password":"nope"}"#,
        )
        .await;
    }
    let res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/login")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"password":"nope"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(res.headers().get("retry-after").unwrap(), "60");
}

#[tokio::test]
async fn names_scores_and_options_are_validated() {
    let app = app().await;
    let v = viewer(&app).await;
    let token = login(&app).await;
    let t = Some(token.as_str());

    let (status, made) = call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "東京大会", "format": "double_elimination", "third_place": true})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(made["slug"], "東京大会");
    assert_eq!(made["third_place"], false);
    open_all(&app, &token).await;
    let (status, _) = call(
        &app,
        "GET",
        &format!(
            "/api/v1/tournaments/{}",
            "%E6%9D%B1%E4%BA%AC%E5%A4%A7%E4%BC%9A"
        ),
        Some(v.as_str()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    for bad in ["a\u{0}b", "x\u{202E}y", "\u{200B}"] {
        let (status, _) = call(
            &app,
            "POST",
            "/api/v1/tournaments",
            t,
            Some(json!({"name": bad, "format": "single_elimination"})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad:?}");
    }
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(json!({"teams": [{"name": "a", "score": 1_000_001}]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn unknown_slugs_and_files_return_404_and_logout_ends_the_session() {
    let app = app().await;
    let (status, _, _) = raw(&app, "GET", "/api/v1/tournaments/nope/events", None, "").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for path in ["/favicon.ico", "/.env", "/assets/missing.js"] {
        let (status, _, _) = raw(&app, "GET", path, None, "").await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    // A client side route gets the web app when it is built, and a 404 in a checkout without it.
    let built = std::path::Path::new("../../web/dist/index.html").exists();
    let (status, _, _) = raw(&app, "GET", "/t/some-route", None, "").await;
    assert_eq!(
        status,
        if built {
            StatusCode::OK
        } else {
            StatusCode::NOT_FOUND
        }
    );

    let token = login(&app).await;
    let (status, _) = call(&app, "GET", "/api/v1/admin/tokens", Some(&token), None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = raw(&app, "POST", "/api/v1/auth/logout", Some(&token), "").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, "GET", "/api/v1/admin/tokens", Some(&token), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn round_robin_plays_with_draws_to_a_champion_and_caps_the_roster() {
    let app = app().await;
    let v = viewer(&app).await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    let (status, made) = call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "League", "format": "round_robin", "third_place": true})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(made["third_place"], false);

    let too_many: Vec<_> = (0..33).map(|n| json!({"name": format!("t{n}")})).collect();
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(json!({"teams": too_many})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let teams: Vec<_> = (1..=4)
        .map(|n| json!({"name": format!("team {n}")}))
        .collect();
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(json!({"teams": teams})),
    )
    .await;
    let (_, started) = call(&app, "POST", "/api/v1/admin/tournaments/1/start", t, None).await;
    assert_eq!(started["bracket"]["matches"].as_array().unwrap().len(), 6);

    let uri = |m: usize| format!("/api/v1/admin/tournaments/1/matches/{m}/result");
    let (status, _) = call(
        &app,
        "PUT",
        &uri(0),
        t,
        Some(json!({"score_a": 1, "score_b": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for m in 1..6 {
        call(
            &app,
            "PUT",
            &uri(m),
            t,
            Some(json!({"score_a": 2, "score_b": 0})),
        )
        .await;
    }
    let (_, done) = call(
        &app,
        "GET",
        "/api/v1/tournaments/league",
        Some(v.as_str()),
        None,
    )
    .await;
    assert_eq!(done["status"], "done");
    assert!(done["champion"].is_number());
    assert_eq!(done["progress"], json!({"played": 6, "total": 6}));

    // Knockout formats still reject a draw.
    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Knock", "format": "single_elimination"})),
    )
    .await;
    let four: Vec<_> = (1..=4).map(|n| json!({"name": format!("k{n}")})).collect();
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/2/teams",
        t,
        Some(json!({"teams": four})),
    )
    .await;
    call(&app, "POST", "/api/v1/admin/tournaments/2/start", t, None).await;
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/2/matches/0/result",
        t,
        Some(json!({"score_a": 1, "score_b": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn groups_then_knockout_runs_over_the_api_and_validates_its_setup() {
    let app = app().await;
    let v = viewer(&app).await;
    let token = login(&app).await;
    let t = Some(token.as_str());

    let bad = json!({"name": "Bad", "format": "group_knockout", "groups": 9, "advance": 2});
    let (status, _) = call(&app, "POST", "/api/v1/tournaments", t, Some(bad)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let body = json!({"name": "Worlds", "format": "group_knockout", "groups": 2, "advance": 2});
    let (status, made) = call(&app, "POST", "/api/v1/tournaments", t, Some(body)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        (made["groups"].as_u64(), made["advance"].as_u64()),
        (Some(2), Some(2))
    );

    let few: Vec<_> = (1..=5).map(|n| json!({"name": format!("f{n}")})).collect();
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(json!({"teams": few})),
    )
    .await;
    let (status, error) = call(&app, "POST", "/api/v1/admin/tournaments/1/start", t, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(error["error"].as_str().unwrap().contains("at least 6"));

    let eight: Vec<_> = (1..=8)
        .map(|n| json!({"name": format!("team {n}"), "score": 100 - n}))
        .collect();
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(json!({"teams": eight})),
    )
    .await;
    let (status, started) = call(
        &app,
        "POST",
        "/api/v1/admin/tournaments/1/start",
        t,
        Some(json!({"seeding": "score"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(started["bracket"]["matches"].as_array().unwrap().len(), 15);

    for _ in 0..40 {
        let (_, tour) = call(
            &app,
            "GET",
            "/api/v1/tournaments/worlds",
            Some(v.as_str()),
            None,
        )
        .await;
        if tour["status"] == "done" {
            assert!(tour["champion"].is_number());
            assert_eq!(tour["progress"]["played"], tour["progress"]["total"]);
            return;
        }
        let next = tour["bracket"]["matches"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| {
                m["score"].is_null()
                    && m["slots"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .all(|s| s["kind"] == "team")
            })
            .map(|m| m["id"].as_u64().unwrap());
        let id = next.expect("a match should be ready until the tournament is done");
        let uri = format!("/api/v1/admin/tournaments/1/matches/{id}/result");
        let (status, _) = call(
            &app,
            "PUT",
            &uri,
            t,
            Some(json!({"score_a": 2, "score_b": 1})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    panic!("tournament never finished");
}

#[tokio::test]
async fn activity_log_is_public_ordered_and_marks_corrections() {
    let app = app().await;
    let v = viewer(&app).await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Audit", "format": "single_elimination"})),
    )
    .await;
    let teams: Vec<_> = (1..=4).map(|n| json!({"name": format!("t{n}")})).collect();
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(json!({"teams": teams})),
    )
    .await;
    call(&app, "POST", "/api/v1/admin/tournaments/1/start", t, None).await;
    let uri = |m: usize, tail: &str| format!("/api/v1/admin/tournaments/1/matches/{m}/{tail}");
    call(
        &app,
        "PUT",
        &uri(0, "result"),
        t,
        Some(json!({"score_a": 3, "score_b": 1})),
    )
    .await;
    call(
        &app,
        "PUT",
        &uri(0, "result"),
        t,
        Some(json!({"score_a": 1, "score_b": 3})),
    )
    .await;
    call(
        &app,
        "PUT",
        &uri(1, "forfeit"),
        t,
        Some(json!({"winner": "A"})),
    )
    .await;
    call(&app, "DELETE", &uri(1, "result"), t, None).await;
    // A refused edit must not leave a log line behind.
    call(
        &app,
        "PUT",
        &uri(2, "result"),
        t,
        Some(json!({"score_a": 1, "score_b": 0})),
    )
    .await;

    open_all(&app, &token).await;
    let (status, log) = call(
        &app,
        "GET",
        "/api/v1/tournaments/audit/activity",
        Some(v.as_str()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let kinds: Vec<_> = log
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        ["cleared", "forfeit", "corrected", "result", "started"]
    );
    let corrected = &log[2];
    assert_eq!(corrected["data"]["score_a"], 1);
    assert_eq!(corrected["data"]["winner"], "B");
    assert!(log[0]["at"].as_i64().unwrap() >= log[4]["at"].as_i64().unwrap());
    assert_eq!(log[3]["match_id"], 0);

    open_all(&app, &token).await;
    let (status, _) = call(
        &app,
        "GET",
        "/api/v1/tournaments/nope/activity",
        Some(v.as_str()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    call(&app, "POST", "/api/v1/admin/tournaments/1/reset", t, None).await;
    open_all(&app, &token).await;
    let (_, after) = call(
        &app,
        "GET",
        "/api/v1/tournaments/audit/activity",
        Some(v.as_str()),
        None,
    )
    .await;
    assert_eq!(after[0]["kind"], "reset");
}

#[tokio::test]
async fn index_html_ships_the_saved_look_so_the_first_paint_matches() {
    let app = app().await;
    let token = login(&app).await;
    let look = json!({
        "site_name": "A</title><script>x</script>", "accent_light": "#aa2200", "accent_dark": "#ff8866",
        "radius": 14, "font": "serif", "scheme": "dark", "density": "compact", "tagline": "Hello",
        "tint": "warm", "avatars": false
    });
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/settings",
        Some(&token),
        Some(look),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, kind, html) = raw(&app, "GET", "/t/anything", None, "").await;
    if status == StatusCode::NOT_FOUND {
        return; // the web app is not built in this checkout
    }
    assert_eq!(status, StatusCode::OK);
    assert!(kind.starts_with("text/html"));
    assert!(html.contains("data-scheme=\"dark\""), "{html}");
    assert!(html.contains("--color-accent:#aa2200"));
    assert!(html.contains("font-size:14.5px"));
    assert!(html.contains("--color-bg:#faf8f5"));
    assert!(html.contains("[data-avatar]{display:none"));
    assert!(html.contains("id=\"kymo-appearance\""));
    assert!(
        !html.contains("</title><script>x"),
        "site name must be escaped"
    );
    assert!(!html.contains("<script>x</script>"));
}

#[tokio::test]
async fn demo_data_covers_every_format_and_state_and_can_be_loaded_twice() {
    let app = app().await;
    let token = login(&app).await;
    let (status, _) = call(&app, "POST", "/api/v1/admin/demo", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, first) = call(&app, "POST", "/api/v1/admin/demo", Some(&token), None).await;
    assert_eq!(status, StatusCode::OK);
    // Twelve tournaments and nine Jeopardy events.
    assert_eq!(first["added"], 21);
    let (_, again) = call(&app, "POST", "/api/v1/admin/demo", Some(&token), None).await;
    assert_eq!(again["added"], 0);

    let (_, list) = call(&app, "GET", "/api/v1/tournaments", Some(&token), None).await;
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 12);
    let formats: std::collections::HashSet<_> =
        list.iter().map(|t| t["format"].as_str().unwrap()).collect();
    assert_eq!(formats.len(), 5);
    let statuses: std::collections::HashSet<_> =
        list.iter().map(|t| t["status"].as_str().unwrap()).collect();
    assert_eq!(statuses, ["draft", "live", "done"].into_iter().collect());

    let (_, winter) = call(
        &app,
        "GET",
        "/api/v1/tournaments/winter-finals",
        Some(&token),
        None,
    )
    .await;
    assert!(winter["champion"].is_number());
    let (_, owls) = call(
        &app,
        "GET",
        "/api/v1/tournaments/night-owls-invitational/activity",
        Some(&token),
        None,
    )
    .await;
    let kinds: Vec<_> = owls
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert!(
        kinds.contains(&"corrected") && kinds.contains(&"forfeit"),
        "{kinds:?}"
    );
    let (_, worlds) = call(
        &app,
        "GET",
        "/api/v1/tournaments/worlds-2026",
        Some(&token),
        None,
    )
    .await;
    assert!(worlds["progress"]["played"].as_u64().unwrap() >= 18);
}

#[tokio::test]
async fn schedule_is_validated_logged_kept_after_play_and_exported_as_a_calendar() {
    let app = app().await;
    let v = viewer(&app).await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Plan, Cup", "format": "single_elimination"})),
    )
    .await;
    let teams: Vec<_> = ["a;b", "c", "d", "e"]
        .iter()
        .map(|n| json!({"name": n}))
        .collect();
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(json!({"teams": teams})),
    )
    .await;
    call(&app, "POST", "/api/v1/admin/tournaments/1/start", t, None).await;
    let uri = "/api/v1/admin/tournaments/1/matches/0/schedule";

    let (status, _) = call(&app, "PUT", uri, None, Some(json!({"at": 1_800_000_000}))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    for bad in [
        json!({"at": 5}),
        json!({"at": 99_999_999_999_i64}),
        json!({"venue": "x".repeat(41)}),
        json!({"venue": "a\u{202E}b"}),
    ] {
        let (status, _) = call(&app, "PUT", uri, t, Some(bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/matches/99/schedule",
        t,
        Some(json!({"at": 1_800_000_000})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, out) = call(
        &app,
        "PUT",
        uri,
        t,
        Some(json!({"at": 1_800_000_000, "venue": "  Room, A  "})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(out["bracket"]["matches"][0]["venue"], "Room, A");

    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/matches/0/result",
        t,
        Some(json!({"score_a": 1, "score_b": 0})),
    )
    .await;
    let (_, after) = call(
        &app,
        "GET",
        "/api/v1/tournaments/plan-cup",
        Some(v.as_str()),
        None,
    )
    .await;
    assert_eq!(
        after["bracket"]["matches"][0]["scheduled_at"],
        1_800_000_000
    );

    let (_, log) = call(
        &app,
        "GET",
        "/api/v1/tournaments/plan-cup/activity",
        Some(v.as_str()),
        None,
    )
    .await;
    let kinds: Vec<_> = log
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        ["result", "scheduled", "started"],
        "scheduling a played match is not a correction"
    );

    let (status, kind, ics) = raw(
        &app,
        "GET",
        "/api/v1/tournaments/plan-cup/calendar.ics",
        Some(v.as_str()),
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(kind.starts_with("text/calendar"));
    assert!(ics.starts_with("BEGIN:VCALENDAR\r\n") && ics.ends_with("END:VCALENDAR\r\n"));
    assert!(ics.contains("DTSTART:20270115T080000Z"), "{ics}");
    assert!(ics.contains("SUMMARY:a\\;b vs e"), "{ics}");
    assert!(ics.contains("LOCATION:Room\\, A"));
    assert_eq!(ics.matches("BEGIN:VEVENT").count(), 1);

    let (status, cleared) = call(
        &app,
        "PUT",
        uri,
        t,
        Some(json!({"at": null, "venue": null})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(cleared["bracket"]["matches"][0]["scheduled_at"].is_null());
    let (_, _, empty) = raw(
        &app,
        "GET",
        "/api/v1/tournaments/plan-cup/calendar.ics",
        Some(v.as_str()),
        "",
    )
    .await;
    assert_eq!(empty.matches("BEGIN:VEVENT").count(), 0);
}

#[tokio::test]
async fn the_hundred_team_demo_tournament_has_unique_names_byes_and_progress() {
    let app = app().await;
    let v = viewer(&app).await;
    let token = login(&app).await;
    call(&app, "POST", "/api/v1/admin/demo", Some(&token), None).await;
    let (_, open) = call(
        &app,
        "GET",
        "/api/v1/tournaments/ctf-world-open",
        Some(v.as_str()),
        None,
    )
    .await;
    let names: std::collections::HashSet<_> = open["teams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names.len(), 100);
    assert_eq!(open["status"], "live");
    // 100 teams need 99 matches plus the third place match.
    assert_eq!(open["progress"]["total"], 100);
    assert!(open["progress"]["played"].as_u64().unwrap() >= 60);
    assert_eq!(open["bracket"]["matches"].as_array().unwrap().len(), 128);
}

#[tokio::test]
async fn only_embed_pages_may_be_framed() {
    let app = app().await;
    let header = |res: &axum::http::Response<Body>, name: &str| {
        res.headers()
            .get(name)
            .map(|v| v.to_str().unwrap().to_owned())
    };
    for path in ["/", "/t/some-slug", "/api/v1/tournaments"] {
        let res = app
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(
            header(&res, "x-frame-options").as_deref(),
            Some("DENY"),
            "{path}"
        );
        assert!(
            header(&res, "content-security-policy")
                .unwrap()
                .contains("frame-ancestors 'none'"),
            "{path}"
        );
        // The VM console is an image made from a downloaded blob; the policy must allow it.
        assert!(
            header(&res, "content-security-policy")
                .unwrap()
                .contains("img-src 'self' data: blob:"),
            "{path}"
        );
        assert_eq!(
            header(&res, "x-content-type-options").as_deref(),
            Some("nosniff")
        );
    }
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/embed/some-slug")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(header(&res, "x-frame-options"), None);
    assert!(
        header(&res, "content-security-policy")
            .unwrap()
            .contains("frame-ancestors *")
    );
    assert_eq!(
        header(&res, "x-content-type-options").as_deref(),
        Some("nosniff")
    );
}

#[tokio::test]
async fn logo_accepts_small_raster_data_uris_only() {
    let app = app().await;
    let token = login(&app).await;
    let look = |logo: serde_json::Value| {
        json!({
            "site_name": "Kymo", "accent_light": "#0a6fe0", "accent_dark": "#4da3ff",
            "radius": 8, "font": "sans", "logo": logo
        })
    };
    let png = "data:image/png;base64,iVBORw0KGgo=";
    for (logo, expected) in [
        (json!(png), StatusCode::OK),
        (json!(null), StatusCode::OK),
        (
            json!("data:image/svg+xml;base64,PHN2Zz48L3N2Zz4="),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!("data:image/png;base64,\"onerror=x"),
            StatusCode::BAD_REQUEST,
        ),
        (json!("https://example.com/a.png"), StatusCode::BAD_REQUEST),
        (
            json!(format!("data:image/png;base64,{}", "A".repeat(90_000))),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let (status, _) = call(
            &app,
            "PUT",
            "/api/v1/admin/settings",
            Some(&token),
            Some(look(logo)),
        )
        .await;
        assert_eq!(status, expected);
    }
}

#[tokio::test]
async fn the_tab_icon_is_the_default_the_logo_or_its_own_image() {
    let app = app().await;
    let token = login(&app).await;
    let png = "data:image/png;base64,iVBORw0KGgo=";
    let put = |source: &str, logo: serde_json::Value, favicon: serde_json::Value| {
        json!({
            "site_name": "Kymo", "accent_light": "#0a6fe0", "accent_dark": "#4da3ff",
            "radius": 8, "font": "sans", "logo": logo, "favicon_source": source, "favicon": favicon
        })
    };
    for (body, expected) in [
        (put("default", json!(null), json!(null)), StatusCode::OK),
        (put("logo", json!(png), json!(null)), StatusCode::OK),
        (put("custom", json!(null), json!(png)), StatusCode::OK),
        // The source needs its image.
        (
            put("logo", json!(null), json!(null)),
            StatusCode::BAD_REQUEST,
        ),
        (
            put("custom", json!(null), json!(null)),
            StatusCode::BAD_REQUEST,
        ),
        // Raster images only, like the logo.
        (
            put(
                "custom",
                json!(null),
                json!("data:image/svg+xml;base64,PHN2Zz48L3N2Zz4="),
            ),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let (status, reply) = call(
            &app,
            "PUT",
            "/api/v1/admin/settings",
            Some(&token),
            Some(body),
        )
        .await;
        assert_eq!(status, expected, "{reply}");
    }

    // A saved tab icon replaces the built-in links in the first paint.
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/settings",
        Some(&token),
        Some(put("custom", json!(null), json!(png))),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, html) = raw(&app, "GET", "/t/anything", None, "").await;
    if status == StatusCode::NOT_FOUND {
        return; // the web app is not built in this checkout
    }
    assert!(
        html.contains(&format!("<link rel=\"icon\" href=\"{png}\">")),
        "{html}"
    );
    assert!(
        !html.contains("/favicon-32.png"),
        "the built-in icon is replaced"
    );
}

#[tokio::test]
async fn api_tokens_can_expire_and_cannot_mint_tokens() {
    let app = app().await;
    let session = login(&app).await;

    let (status, bad) = call(
        &app,
        "POST",
        "/api/v1/admin/tokens",
        Some(&session),
        Some(json!({ "label": "x", "expires_days": 0 })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");

    let (status, made) = call(
        &app,
        "POST",
        "/api/v1/admin/tokens",
        Some(&session),
        Some(json!({ "label": "ci", "expires_days": 30 })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let api = made["token"].as_str().unwrap().to_owned();

    let (_, list) = call(&app, "GET", "/api/v1/admin/tokens", Some(&session), None).await;
    assert!(list[0]["expires_at"].as_i64().unwrap() > list[0]["created_at"].as_i64().unwrap());

    // The API token works for normal admin calls but cannot create another token.
    let (status, _) = call(&app, "GET", "/api/v1/admin/tokens", Some(&api), None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/admin/tokens",
        Some(&api),
        Some(json!({ "label": "child" })),
    )
    .await;
    // Authenticated, but a token may not mint tokens.
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn public_list_trims_rosters_but_reports_the_full_count() {
    let app = app().await;
    let v = viewer(&app).await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Big", "format": "single_elimination"})),
    )
    .await;
    let teams: Vec<_> = (0..9)
        .map(|i| json!({"name": format!("T{i}"), "score": 0}))
        .collect();
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(json!({ "teams": teams })),
    )
    .await;

    open_all(&app, &token).await;
    let (_, list) = call(&app, "GET", "/api/v1/tournaments", Some(v.as_str()), None).await;
    assert_eq!(list[0]["teams"].as_array().unwrap().len(), 4);
    assert_eq!(list[0]["team_count"], 9);
    open_all(&app, &token).await;
    let (_, full) = call(
        &app,
        "GET",
        "/api/v1/tournaments/big",
        Some(v.as_str()),
        None,
    )
    .await;
    assert_eq!(full["teams"].as_array().unwrap().len(), 9);
}

#[tokio::test]
async fn organizer_can_break_a_tie_over_the_api() {
    let app = app().await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "League", "format": "round_robin"})),
    )
    .await;
    let teams = json!({"teams": [{"name": "A", "score": 0}, {"name": "B", "score": 0}, {"name": "C", "score": 0}]});
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(teams),
    )
    .await;
    call(
        &app,
        "POST",
        "/api/v1/admin/tournaments/1/start",
        t,
        Some(json!({"seeding": "manual"})),
    )
    .await;
    for m in 0..3 {
        let path = format!("/api/v1/admin/tournaments/1/matches/{m}/result");
        call(
            &app,
            "PUT",
            &path,
            t,
            Some(json!({"score_a": 1, "score_b": 1})),
        )
        .await;
    }
    let (status, out) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/tiebreak",
        t,
        Some(json!({"order": [6]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out["bracket"]["tiebreak"], json!([6]));
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/tiebreak",
        t,
        Some(json!({"order": [99]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/tiebreak",
        None,
        Some(json!({"order": []})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn swiss_plans_rounds_as_results_arrive_over_the_api() {
    let app = app().await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    let (status, bad) = call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Too long", "format": "swiss", "rounds": 13})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Swiss Cup", "format": "swiss", "rounds": 2})),
    )
    .await;
    let teams: Vec<_> = (0..6)
        .map(|i| json!({"name": format!("S{i}"), "score": 0}))
        .collect();
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(json!({ "teams": teams })),
    )
    .await;
    let (status, started) = call(
        &app,
        "POST",
        "/api/v1/admin/tournaments/1/start",
        t,
        Some(json!({"seeding": "manual"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(started["bracket"]["matches"].as_array().unwrap().len(), 3);
    assert_eq!(started["bracket"]["swiss_rounds"], 2);

    let mut out = started;
    for id in 0..3 {
        let path = format!("/api/v1/admin/tournaments/1/matches/{id}/result");
        (_, out) = call(
            &app,
            "PUT",
            &path,
            t,
            Some(json!({"score_a": 2, "score_b": 1})),
        )
        .await;
    }
    assert_eq!(
        out["bracket"]["matches"].as_array().unwrap().len(),
        6,
        "round two appears"
    );
    assert!(out["champion"].is_null());
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/matches/3/result",
        t,
        Some(json!({"score_a": 1, "score_b": 0})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn import_creates_a_tournament_with_roster_and_can_start_it() {
    let app = app().await;
    let v = viewer(&app).await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    let sample = json!({
        "name": "Imported Cup", "format": "single_elimination", "third_place": true,
        "teams": [{"name": "A", "score": 30}, {"name": "B", "score": 20}, {"name": "C"}, {"name": "D"}],
        "start": "score"
    });
    let (status, made) = call(&app, "POST", "/api/v1/admin/import", t, Some(sample)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["status"], "live");
    assert_eq!(made["teams"].as_array().unwrap().len(), 4);
    assert_eq!(made["teams"][0]["name"], "A");

    let unknown = json!({"name": "Probe", "format": "single_elimination", "unexpected": true, "teams": [{"name": "A", "mystery": 1}]});
    let (status, _) = call(&app, "POST", "/api/v1/admin/import", t, Some(unknown)).await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "unknown fields are refused like the schema says"
    );
    let bad = json!({"name": "Broken", "format": "single_elimination", "teams": [{"name": "X"}, {"name": "x"}]});
    let (status, _) = call(&app, "POST", "/api/v1/admin/import", t, Some(bad)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, list) = call(&app, "GET", "/api/v1/tournaments", Some(v.as_str()), None).await;
    assert_eq!(
        list.as_array().unwrap().len(),
        1,
        "failed import leaves nothing behind"
    );
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/admin/import",
        None,
        Some(json!({"name": "n", "format": "swiss"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_documented_example_file_imports() {
    let app = app().await;
    let token = login(&app).await;
    let example: Value =
        serde_json::from_str(include_str!("../../../docs/examples/spring-cup.json")).unwrap();
    let (status, made) = call(
        &app,
        "POST",
        "/api/v1/admin/import",
        Some(&token),
        Some(example),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["teams"].as_array().unwrap().len(), 6);
    assert_eq!(made["teams"][0]["name"], "Null Pointers");
}

#[tokio::test]
async fn a_tournament_can_carry_its_own_accent() {
    let app = app().await;
    let v = viewer(&app).await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Tinted", "format": "swiss"})),
    )
    .await;
    let (status, out) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/accent",
        t,
        Some(json!({"accent": "#aa2200"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(out["accent"], "#aa2200");
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/accent",
        t,
        Some(json!({"accent": "red;}</style>"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    open_all(&app, &token).await;
    let (_, shown) = call(
        &app,
        "GET",
        "/api/v1/tournaments/tinted",
        Some(v.as_str()),
        None,
    )
    .await;
    assert_eq!(shown["accent"], "#aa2200");
    let (_, cleared) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/accent",
        t,
        Some(json!({"accent": null})),
    )
    .await;
    assert!(cleared["accent"].is_null());
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/accent",
        None,
        Some(json!({"accent": null})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn webhooks_are_validated_hidden_and_receive_events() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let receiver = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 8192];
        let n = socket.read(&mut buf).await.unwrap();
        socket
            .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n")
            .await
            .unwrap();
        String::from_utf8_lossy(&buf[..n]).into_owned()
    });

    let app = app().await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/admin/webhooks",
        t,
        Some(json!({"label": "bad", "url": "ftp://x/y"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let url = format!("http://127.0.0.1:{port}/secret-path");
    let (status, made) = call(
        &app,
        "POST",
        "/api/v1/admin/webhooks",
        t,
        Some(json!({"label": "Chat", "url": url})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["host"], format!("127.0.0.1:{port}"));
    let (_, list) = call(&app, "GET", "/api/v1/admin/webhooks", t, None).await;
    assert!(
        !list.to_string().contains("secret-path"),
        "the path is a secret and is never listed"
    );
    let (status, _) = call(&app, "GET", "/api/v1/admin/webhooks", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Hooked", "format": "single_elimination"})),
    )
    .await;
    let teams = json!({"teams": [{"name": "Alpha"}, {"name": "Bravo"}]});
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(teams),
    )
    .await;
    call(
        &app,
        "POST",
        "/api/v1/admin/tournaments/1/start",
        t,
        Some(json!({"seeding": "manual"})),
    )
    .await;
    // The start event is sent first and consumes the only accepted connection.
    let request = tokio::time::timeout(std::time::Duration::from_secs(5), receiver)
        .await
        .expect("webhook delivered")
        .unwrap();
    assert!(request.starts_with("POST /secret-path"), "{request}");
    assert!(request.contains("Hooked started with 2 teams"), "{request}");

    let (status, _) = call(&app, "DELETE", "/api/v1/admin/webhooks/1", t, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, "DELETE", "/api/v1/admin/webhooks/1", t, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn referee_tokens_only_record_results_for_their_tournaments() {
    let app = app().await;
    let session = login(&app).await;
    let t = Some(session.as_str());
    for name in ["One", "Two"] {
        call(
            &app,
            "POST",
            "/api/v1/tournaments",
            t,
            Some(json!({"name": name, "format": "single_elimination"})),
        )
        .await;
    }
    let roster = json!({"teams": [{"name": "A"}, {"name": "B"}]});
    for id in [1, 2] {
        call(
            &app,
            "PUT",
            &format!("/api/v1/admin/tournaments/{id}/teams"),
            t,
            Some(roster.clone()),
        )
        .await;
        call(
            &app,
            "POST",
            &format!("/api/v1/admin/tournaments/{id}/start"),
            t,
            Some(json!({"seeding": "manual"})),
        )
        .await;
    }
    let (status, bad) = call(
        &app,
        "POST",
        "/api/v1/admin/tokens",
        t,
        Some(json!({"label": "ref", "tournaments": []})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/admin/tokens",
        t,
        Some(json!({"label": "ref", "tournaments": [99]})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, made) = call(
        &app,
        "POST",
        "/api/v1/admin/tokens",
        t,
        Some(json!({"label": "Referee one", "expires_days": 1, "tournaments": [1]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let referee = made["token"].as_str().unwrap().to_owned();
    let r = Some(referee.as_str());

    let score = json!({"score_a": 2, "score_b": 1});
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/matches/0/result",
        r,
        Some(score.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/2/matches/0/result",
        r,
        Some(score),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(&app, "POST", "/api/v1/admin/tournaments/1/reset", r, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(&app, "DELETE", "/api/v1/admin/tournaments/1", r, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(&app, "GET", "/api/v1/admin/tokens", r, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/admin/tokens",
        r,
        Some(json!({"label": "child"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (_, list) = call(&app, "GET", "/api/v1/admin/tokens", t, None).await;
    assert_eq!(list[0]["referee"], true);
    assert_eq!(list[0]["scope"], json!([1]));
    // A tournament referee token has no account: it must not reach the event wide disqualify
    // controls, whatever the role matrix says about the referee role.
    let (status, _) = call(&app, "GET", "/api/v1/admin/referee/events", r, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/admin/events/1/disqualify",
        r,
        Some(json!({"user_id": 1, "reason": "test"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(&app, "GET", "/api/v1/admin/referee/events", t, None).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn me_reports_the_role_of_the_token() {
    let app = app().await;
    let session = login(&app).await;
    let (status, _) = call(&app, "GET", "/api/v1/auth/me", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (_, org) = call(&app, "GET", "/api/v1/auth/me", Some(&session), None).await;
    assert_eq!(org["role"], "organizer");
    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        Some(&session),
        Some(json!({"name": "One", "format": "swiss"})),
    )
    .await;
    let (_, made) = call(
        &app,
        "POST",
        "/api/v1/admin/tokens",
        Some(&session),
        Some(json!({"label": "r", "tournaments": [1]})),
    )
    .await;
    let referee = made["token"].as_str().unwrap().to_owned();
    let (_, me) = call(&app, "GET", "/api/v1/auth/me", Some(&referee), None).await;
    assert_eq!(me["role"], "referee");
    assert_eq!(me["tournaments"], json!([1]));
}

#[tokio::test]
async fn best_of_series_are_recorded_game_by_game_over_the_api() {
    let app = app().await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Bad", "format": "single_elimination", "best_of": 4})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Series", "format": "single_elimination", "best_of": 3})),
    )
    .await;
    let teams: Vec<_> = ["A", "B", "C", "D"]
        .iter()
        .map(|n| json!({"name": n}))
        .collect();
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(json!({ "teams": teams })),
    )
    .await;
    call(
        &app,
        "POST",
        "/api/v1/admin/tournaments/1/start",
        t,
        Some(json!({"seeding": "manual"})),
    )
    .await;

    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/matches/0/result",
        t,
        Some(json!({"score_a": 1, "score_b": 0})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "a series score must reach the majority"
    );
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/matches/0/games",
        t,
        Some(json!({"games": [[5, 5], [5, 1]]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a tied game is refused");
    let (status, out) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/matches/0/games",
        t,
        Some(json!({"games": [[10, 4], [3, 9], [12, 11]]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out["bracket"]["matches"][0]["score"], json!([2, 1]));
    assert_eq!(
        out["bracket"]["matches"][0]["games"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(out["bracket"]["best_of"], 3);
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/matches/0/games",
        None,
        Some(json!({"games": []})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn tournament_links_carry_an_escaped_preview_for_chats() {
    let app = app().await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Cup <b>One</b>", "format": "swiss"})),
    )
    .await;
    let (status, _, html) = raw(&app, "GET", "/t/cup-b-one-b", None, "").await;
    if status == StatusCode::NOT_FOUND {
        return; // the web app is not built in this checkout
    }
    assert!(html.contains("property=\"og:title\""), "{html}");
    assert!(html.contains("Swiss, 0 teams, starting soon"), "{html}");
    assert!(!html.contains("<b>One</b>"), "the name must be escaped");
    let (_, _, other) = raw(&app, "GET", "/t/does-not-exist", None, "").await;
    assert!(!other.contains("og:title"));
}

#[tokio::test]
async fn captains_report_scores_that_wait_for_the_organizer() {
    let app = app().await;
    let v = viewer(&app).await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Reports", "format": "single_elimination"})),
    )
    .await;
    let teams: Vec<_> = ["A", "B", "C", "D"]
        .iter()
        .map(|n| json!({"name": n}))
        .collect();
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(json!({ "teams": teams })),
    )
    .await;
    let (_, started) = call(
        &app,
        "POST",
        "/api/v1/admin/tournaments/1/start",
        t,
        Some(json!({"seeding": "manual"})),
    )
    .await;
    let team_a = started["teams"][0]["id"].as_i64().unwrap();

    let (status, none) = call(&app, "GET", "/api/v1/report/not-a-code", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{none}");
    let (status, code) = call(
        &app,
        "POST",
        &format!("/api/v1/admin/tournaments/1/teams/{team_a}/code"),
        t,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let code = code["code"].as_str().unwrap().to_owned();
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/v1/admin/tournaments/1/teams/{team_a}/code"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (_, info) = call(&app, "GET", &format!("/api/v1/report/{code}"), None, None).await;
    assert_eq!(info["team"], "A");
    assert_eq!(info["opponent"], "D");
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/v1/report/{code}"),
        None,
        Some(json!({"own": 3, "other": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    // Nothing changed until the organizer approves.
    let (_, shown) = call(
        &app,
        "GET",
        "/api/v1/tournaments/reports",
        Some(v.as_str()),
        None,
    )
    .await;
    assert!(shown["bracket"]["matches"][0]["score"].is_null());
    let (_, list) = call(&app, "GET", "/api/v1/admin/reports", t, None).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["team"], "A");
    let (status, _) = call(&app, "GET", "/api/v1/admin/reports", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let id = list[0]["id"].as_i64().unwrap();
    let (status, approved) = call(
        &app,
        "POST",
        &format!("/api/v1/admin/reports/{id}/approve"),
        t,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(approved["bracket"]["matches"][0]["score"], json!([3, 1]));
    let (_, list) = call(&app, "GET", "/api/v1/admin/reports", t, None).await;
    assert!(list.as_array().unwrap().is_empty());
    // The match is decided, so the captain has nothing more to report for it.
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/v1/report/{code}"),
        None,
        Some(json!({"own": 1, "other": 0})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn the_ladder_adds_wins_draws_and_titles_across_tournaments() {
    let app = app().await;
    let v = viewer(&app).await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    for name in ["Cup One", "Cup Two"] {
        call(
            &app,
            "POST",
            "/api/v1/tournaments",
            t,
            Some(json!({"name": name, "format": "single_elimination"})),
        )
        .await;
    }
    for (id, roster) in [(1, ["Alpha", "Bravo"]), (2, ["alpha", "Charlie"])] {
        let teams: Vec<_> = roster.iter().map(|n| json!({"name": n})).collect();
        call(
            &app,
            "PUT",
            &format!("/api/v1/admin/tournaments/{id}/teams"),
            t,
            Some(json!({ "teams": teams })),
        )
        .await;
        call(
            &app,
            "POST",
            &format!("/api/v1/admin/tournaments/{id}/start"),
            t,
            Some(json!({"seeding": "manual"})),
        )
        .await;
        call(
            &app,
            "PUT",
            &format!("/api/v1/admin/tournaments/{id}/matches/0/result"),
            t,
            Some(json!({"score_a": 2, "score_b": 1})),
        )
        .await;
    }
    let (status, ladder) = call(&app, "GET", "/api/v1/ladder", Some(v.as_str()), None).await;
    assert_eq!(status, StatusCode::OK);
    let top = &ladder[0];
    assert_eq!(
        top["name"].as_str().unwrap().to_lowercase(),
        "alpha",
        "{ladder}"
    );
    assert_eq!(top["tournaments"], 2);
    assert_eq!(top["wins"], 2);
    assert_eq!(top["titles"], 2);
    assert_eq!(top["points"], 2 * 3 + 2 * 10);
    assert_eq!(
        ladder.as_array().unwrap().len(),
        3,
        "alpha and Alpha are one team"
    );
}

#[tokio::test]
async fn a_tournament_description_is_stored_validated_and_kept_on_rename() {
    let app = app().await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Notes", "format": "swiss"})),
    )
    .await;
    let (status, out) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1",
        t,
        Some(json!({"name": "Notes", "description": "Bring a laptop.\nRoom 4."})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(out["description"], "Bring a laptop.\nRoom 4.");
    let (_, kept) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1",
        t,
        Some(json!({"name": "Notes v2"})),
    )
    .await;
    assert_eq!(
        kept["description"], "Bring a laptop.\nRoom 4.",
        "a rename without a description keeps it"
    );
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1",
        t,
        Some(json!({"name": "x", "description": "a".repeat(601)})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1",
        t,
        Some(json!({"name": "x", "description": "bad\u{7}bell"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, cleared) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1",
        t,
        Some(json!({"name": "Notes v2", "description": ""})),
    )
    .await;
    assert_eq!(cleared["description"], "");
    let imported = json!({"name": "Imported Notes", "format": "swiss", "description": "From a file", "teams": []});
    let (status, made) = call(&app, "POST", "/api/v1/admin/import", t, Some(imported)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(made["description"], "From a file");
}

#[tokio::test]
async fn a_match_can_be_marked_live_and_the_result_clears_it() {
    let app = app().await;
    let v = viewer(&app).await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Live", "format": "single_elimination"})),
    )
    .await;
    let teams: Vec<_> = ["A", "B", "C", "D"]
        .iter()
        .map(|n| json!({"name": n}))
        .collect();
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(json!({ "teams": teams })),
    )
    .await;
    call(
        &app,
        "POST",
        "/api/v1/admin/tournaments/1/start",
        t,
        Some(json!({"seeding": "manual"})),
    )
    .await;
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/matches/2/live",
        t,
        Some(json!({"live": true})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "the final is not ready");
    let (status, out) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/matches/0/live",
        t,
        Some(json!({"live": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert!(out["bracket"]["matches"][0]["started_at"].is_number());
    let (_, log) = call(
        &app,
        "GET",
        "/api/v1/tournaments/live/activity",
        Some(v.as_str()),
        None,
    )
    .await;
    assert_eq!(log[0]["kind"], "live");
    let (_, out) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/matches/0/result",
        t,
        Some(json!({"score_a": 2, "score_b": 1})),
    )
    .await;
    assert!(out["bracket"]["matches"][0]["started_at"].is_null());
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/matches/1/live",
        None,
        Some(json!({"live": true})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_tournament_event_follows_the_tournament_it_wraps() {
    let app = app().await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    let state_of_event = |app: Router, token: String| async move {
        let (_, events) = call(&app, "GET", "/api/v1/admin/events", Some(&token), None).await;
        events
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == "Wrapped")
            .map(|e| e["state"].as_str().unwrap().to_owned())
            .unwrap()
    };
    call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Wrapped", "format": "single_elimination"})),
    )
    .await;
    assert_eq!(state_of_event(app.clone(), token.clone()).await, "draft");
    let teams: Vec<_> = (1..=2).map(|n| json!({"name": format!("t{n}")})).collect();
    call(
        &app,
        "PUT",
        "/api/v1/admin/tournaments/1/teams",
        t,
        Some(json!({"teams": teams})),
    )
    .await;
    call(&app, "POST", "/api/v1/admin/tournaments/1/start", t, None).await;
    assert_eq!(state_of_event(app.clone(), token.clone()).await, "live");
}

#[tokio::test]
async fn a_result_reported_twice_is_logged_once_and_a_clash_is_refused() {
    let app = app().await;
    let v = viewer(&app).await;
    let token = login(&app).await;
    let t = Some(token.as_str());
    let (_, created) = call(
        &app,
        "POST",
        "/api/v1/tournaments",
        t,
        Some(json!({"name": "Clash Cup", "format": "single_elimination"})),
    )
    .await;
    let id = created["id"].as_i64().unwrap();
    let slug = created["slug"].as_str().unwrap().to_owned();
    call(
        &app,
        "PUT",
        &format!("/api/v1/admin/tournaments/{id}/teams"),
        t,
        Some(json!({"teams": [{"name": "a"}, {"name": "b"}, {"name": "c"}, {"name": "d"}]})),
    )
    .await;
    call(
        &app,
        "POST",
        &format!("/api/v1/admin/tournaments/{id}/start"),
        t,
        None,
    )
    .await;
    let result = format!("/api/v1/admin/tournaments/{id}/matches/0/result");

    // Two officials saw no result and report at once: the second is told, not overwritten.
    let first = json!({"score_a": 3, "score_b": 1, "previous": null});
    assert_eq!(
        call(&app, "PUT", &result, t, Some(first.clone())).await.0,
        StatusCode::OK
    );
    let (status, body) = call(
        &app,
        "PUT",
        &result,
        t,
        Some(json!({"score_a": 0, "score_b": 2, "previous": null})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body["error"].as_str().unwrap().contains("3-1"), "{body}");
    // The same result again changes nothing, and a correction that names what it replaces works.
    let same = json!({"score_a": 3, "score_b": 1});
    assert_eq!(
        call(&app, "PUT", &result, t, Some(same)).await.0,
        StatusCode::OK
    );
    let fix = json!({"score_a": 3, "score_b": 2, "previous": [3, 1]});
    assert_eq!(
        call(&app, "PUT", &result, t, Some(fix)).await.0,
        StatusCode::OK
    );

    open_all(&app, &token).await;
    let (_, log) = call(
        &app,
        "GET",
        &format!("/api/v1/tournaments/{slug}/activity"),
        Some(v.as_str()),
        None,
    )
    .await;
    let kinds: Vec<_> = log
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["corrected", "result", "started"], "{log}");
}

/// Guesses at one account spread over many addresses and browsers: the account is guarded
/// after 20 failures, so a new browser may not try it, while a browser that signed in to it
/// before still can, and other accounts are not affected.
#[tokio::test]
async fn an_account_under_a_spread_out_guessing_attack_stays_open_to_its_owner() {
    let pool = db::connect("sqlite::memory:").await.unwrap();
    let state = AppState::new(pool, PASSWORD).unwrap();
    let at = |ip: String, device: &str| kymo_server::auth::LoginClient {
        ip: ip.parse().unwrap(),
        device: Some(device.to_owned()),
    };
    let owner = at("198.51.100.20".into(), "owner-browser-000001");
    state.record_login(&owner, "Alice", true);
    for n in 0..20 {
        let guesser = at(format!("203.0.113.{n}"), &format!("guesser-browser-{n:05}"));
        assert!(!state.login_blocked(&guesser, "alice"), "guess {n}");
        state.record_login(&guesser, "alice", false);
    }
    let fresh = at("203.0.113.200".into(), "guesser-browser-99999");
    assert!(
        state.login_blocked(&fresh, "ALICE "),
        "a new browser is held off"
    );
    let scripted = kymo_server::auth::LoginClient {
        ip: "203.0.113.201".parse().unwrap(),
        device: None,
    };
    assert!(state.login_blocked(&scripted, "alice"));
    assert!(
        !state.login_blocked(&owner, "alice"),
        "the owner's browser still signs in"
    );
    assert!(
        !state.login_blocked(&fresh, "bob"),
        "other accounts are untouched"
    );
}
