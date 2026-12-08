//! Reports: a player tells the organizers about a problem, a staff member takes it, answers and
//! resolves it. What must hold: a player only ever reaches their own reports, a staff only note
//! never reaches the player, two staff members cannot both take the same report, and nobody can
//! flood the inbox or send text that is not text.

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

struct Rig {
    app: Router,
    pool: SqlitePool,
    admin: String,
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

async fn rig() -> Rig {
    let pool = db::connect("sqlite::memory:").await.unwrap();
    let state = AppState::new(pool.clone(), PASSWORD).unwrap();
    let app = router(state);
    let (_, login) = call(
        &app,
        "POST",
        "/auth/login",
        None,
        Some(json!({ "password": PASSWORD })),
    )
    .await;
    let admin = login["token"].as_str().unwrap().to_owned();
    Rig { app, pool, admin }
}

impl Rig {
    async fn call(
        &self,
        method: &str,
        uri: &str,
        token: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        call(&self.app, method, uri, Some(token), body).await
    }

    /// A player account: (token, user id).
    async fn player(&self, name: &str) -> (String, i64) {
        let (status, body) = call(
            &self.app,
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

    /// An account with a staff role: (token, user id).
    async fn staff(&self, name: &str, role: &str) -> (String, i64) {
        let (token, id) = self.player(name).await;
        let (status, body) = self
            .call(
                "PUT",
                &format!("/admin/users/{id}"),
                &self.admin,
                Some(json!({ "role": role })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        (token, id)
    }

    async fn report(&self, token: &str, category: &str, subject: &str) -> i64 {
        let (status, body) = self
            .call(
                "POST",
                "/tickets",
                token,
                Some(json!({ "category": category, "subject": subject, "body": "It does not work for me." })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["id"].as_i64().unwrap()
    }

    async fn notices(&self, token: &str) -> Vec<String> {
        let (status, body) = self.call("GET", "/me/notices", token, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["notices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["kind"].as_str().unwrap().to_owned())
            .collect()
    }

    /// What the bell counts: unread notices in the inbox.
    async fn bell(&self, token: &str) -> i64 {
        let (status, body) = self
            .call("GET", "/me/notices/unread-count", token, None)
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["count"].as_i64().unwrap()
    }

    async fn audited(&self, action: &str) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM audit WHERE action = ?")
            .bind(action)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn a_report_goes_from_the_player_to_the_organizers_and_back_to_history() {
    let r = rig().await;
    let (amina, _) = r.player("amina").await;
    let (omar, omar_id) = r.staff("omar", "monitor").await;
    // Other notices (being made a monitor, for one) are in the bell already; a report must add none.
    let omar_bell = r.bell(&omar).await;
    let amina_bell = r.bell(&amina).await;

    let id = r
        .report(&amina, "instance", "My instance will not start")
        .await;
    // The organizers are told, once, and the player has nothing unread yet.
    assert!(
        !r.notices(&omar)
            .await
            .iter()
            .any(|k| k.starts_with("ticket_")),
        "ticket notices are not kept in the inbox"
    );
    assert_eq!(
        r.bell(&omar).await,
        omar_bell,
        "the bell does not count a new report: the Help requests badge does"
    );
    let (_, mine) = r.call("GET", "/tickets/mine", &amina, None).await;
    assert_eq!(mine["total"], 1);
    assert_eq!(mine["unread"], 0);

    // It waits in the inbox, unassigned, for anyone to take.
    let (status, inbox) = r
        .call("GET", "/admin/tickets?view=unassigned", &omar, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{inbox}");
    assert_eq!(inbox["total"], 1);
    assert_eq!(inbox["items"][0]["username"], "amina");
    assert_eq!(inbox["items"][0]["state"], "open");
    let (_, summary) = r.call("GET", "/admin/tickets/summary", &omar, None).await;
    assert_eq!(summary["waiting"], 1);
    assert_eq!(summary["unassigned"], 1);
    assert_eq!(summary["mine"], 0);

    let (status, body) = r
        .call("POST", &format!("/admin/tickets/{id}/take"), &omar, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, summary) = r.call("GET", "/admin/tickets/summary", &omar, None).await;
    assert_eq!(summary["mine"], 1);

    // A private note, then the answer the player reads.
    let (status, _) = r
        .call(
            "POST",
            &format!("/admin/tickets/{id}/messages"),
            &omar,
            Some(json!({ "body": "Lab 1 looks overloaded, restarting it.", "internal": true })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, mine) = r.call("GET", "/tickets/mine", &amina, None).await;
    assert_eq!(mine["unread"], 0, "a staff note is not an answer");
    assert!(!r.notices(&amina).await.contains(&"ticket_reply".to_owned()));
    let (status, _) = r
        .call(
            "POST",
            &format!("/admin/tickets/{id}/messages"),
            &omar,
            Some(json!({ "body": "The lab host restarted. Try again now." })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    assert!(
        !r.notices(&amina)
            .await
            .iter()
            .any(|k| k.starts_with("ticket_")),
        "ticket notices are not kept in the inbox"
    );
    let (_, mine) = r.call("GET", "/tickets/mine", &amina, None).await;
    assert_eq!(mine["unread"], 1);
    assert_eq!(
        r.bell(&amina).await,
        amina_bell,
        "the bell does not count an answer: the Help badge does"
    );
    assert_eq!(mine["items"][0]["state"], "answered");
    assert_eq!(mine["items"][0]["unread"], true);

    // Reading it clears the badge. The player sees the answer and never the private note or a name.
    let (status, thread) = r.call("GET", &format!("/tickets/{id}"), &amina, None).await;
    assert_eq!(status, StatusCode::OK, "{thread}");
    let bodies: Vec<&str> = thread["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["body"].as_str().unwrap())
        .collect();
    assert_eq!(
        bodies,
        vec![
            "It does not work for me.",
            "The lab host restarted. Try again now."
        ]
    );
    assert!(!thread.to_string().contains("omar"), "{thread}");
    assert!(!thread.to_string().contains("overloaded"));
    let (_, mine) = r.call("GET", "/tickets/mine", &amina, None).await;
    assert_eq!(mine["unread"], 0);

    // The player answers; the owner is told, and the report waits for staff again.
    let (status, _) = r
        .call(
            "POST",
            &format!("/tickets/{id}/messages"),
            &amina,
            Some(json!({ "body": "It works now, thank you." })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    // The owner sees it in the Help requests count, not in the bell.
    let (_, summary) = r.call("GET", "/admin/tickets/summary", &omar, None).await;
    assert_eq!(summary["waiting"], 1);
    assert_eq!(r.bell(&omar).await, omar_bell);
    let (_, staff_view) = r
        .call("GET", &format!("/admin/tickets/{id}"), &omar, None)
        .await;
    assert_eq!(staff_view["report"]["state"], "open");
    assert_eq!(staff_view["report"]["assignee_id"], omar_id);
    // Staff do see the private note and who wrote what.
    assert!(staff_view.to_string().contains("overloaded"));

    // Resolved reports leave the active lists and sit in history, read only.
    let (status, _) = r
        .call(
            "POST",
            &format!("/admin/tickets/{id}/resolve"),
            &omar,
            Some(json!({ "note": "Lab host restarted" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, unread) = r.call("GET", "/tickets/unread", &amina, None).await;
    assert_eq!(
        unread["unread"], 1,
        "the resolution is unread until the player opens it"
    );
    assert_eq!(r.bell(&amina).await, amina_bell);
    let (_, active) = r.call("GET", "/admin/tickets?view=all", &omar, None).await;
    assert_eq!(active["total"], 0);
    let (_, history) = r
        .call("GET", "/admin/tickets?view=history", &omar, None)
        .await;
    assert_eq!(history["total"], 1);
    let (_, mine) = r.call("GET", "/tickets/mine", &amina, None).await;
    assert_eq!(mine["total"], 0);
    let (_, kept) = r
        .call("GET", "/tickets/mine?history=true", &amina, None)
        .await;
    assert_eq!(kept["total"], 1);
    let (status, body) = r
        .call(
            "POST",
            &format!("/tickets/{id}/messages"),
            &amina,
            Some(json!({ "body": "one more thing" })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    // Within two days the player can reopen it; later they open a new one.
    let (status, _) = r
        .call("POST", &format!("/tickets/{id}/reopen"), &amina, None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, mine) = r.call("GET", "/tickets/mine", &amina, None).await;
    assert_eq!(mine["total"], 1);
    let (status, _) = r
        .call("POST", &format!("/tickets/{id}/resolve"), &amina, None)
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the player can close their own report"
    );
    sqlx::query("UPDATE ticket SET resolved_at = resolved_at - 200000")
        .execute(&r.pool)
        .await
        .unwrap();
    let (status, body) = r
        .call("POST", &format!("/tickets/{id}/reopen"), &amina, None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    // Staff can reopen at any time.
    let (status, _) = r
        .call("POST", &format!("/admin/tickets/{id}/reopen"), &omar, None)
        .await;
    assert_eq!(status, StatusCode::OK);

    for action in [
        "ticket_open",
        "ticket_take",
        "ticket_resolve",
        "ticket_reopen",
        "ticket_resolve_by_player",
    ] {
        assert!(
            r.audited(action).await >= 1,
            "{action} is not in the audit log"
        );
    }
}

#[tokio::test]
async fn a_player_only_reaches_their_own_reports() {
    let r = rig().await;
    let (amina, _) = r.player("amina").await;
    let (bruno, _) = r.player("bruno").await;
    let id = r.report(&amina, "vpn", "VPN does not connect").await;

    // Another player gets "not found", never a hint that the report exists.
    for (method, path, body) in [
        ("GET", format!("/tickets/{id}"), None),
        (
            "POST",
            format!("/tickets/{id}/messages"),
            Some(json!({ "body": "hi" })),
        ),
        ("POST", format!("/tickets/{id}/resolve"), None),
        ("POST", format!("/tickets/{id}/reopen"), None),
    ] {
        let (status, _) = r.call(method, &path, &bruno, body).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
    }
    let (_, theirs) = r.call("GET", "/tickets/mine", &bruno, None).await;
    assert_eq!(theirs["total"], 0);
    let (_, unread) = r.call("GET", "/tickets/unread", &bruno, None).await;
    assert_eq!(unread["unread"], 0);
    // The report is untouched.
    let (_, mine) = r.call("GET", "/tickets/mine", &amina, None).await;
    assert_eq!(mine["items"][0]["state"], "open");

    // Every staff route refuses a player, and every route refuses a visitor.
    for (method, path) in [
        ("GET", "/admin/tickets".to_owned()),
        ("GET", "/admin/tickets/summary".to_owned()),
        ("GET", "/admin/tickets/groups".to_owned()),
        ("GET", format!("/admin/tickets/{id}")),
        ("POST", format!("/admin/tickets/{id}/take")),
        ("POST", format!("/admin/tickets/{id}/release")),
        ("POST", format!("/admin/tickets/{id}/resolve")),
        ("POST", format!("/admin/tickets/{id}/reopen")),
        ("POST", "/admin/tickets/bulk".to_owned()),
    ] {
        let (status, _) = r.call(method, &path, &bruno, Some(json!({}))).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path} as a player");
        let (status, _) = call(&r.app, method, &path, None, Some(json!({}))).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "{method} {path} as a visitor"
        );
    }
    for path in ["/tickets/mine", "/tickets/unread", "/tickets"] {
        let method = if path == "/tickets" { "POST" } else { "GET" };
        let (status, _) = call(&r.app, method, path, None, Some(json!({}))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path} as a visitor");
    }

    // A referee holds the permission by default, and an admin can take it away.
    let (referee, _) = r.staff("ref", "referee").await;
    let (status, _) = r.call("GET", "/admin/tickets", &referee, None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = r
        .call(
            "PUT",
            "/admin/permissions",
            &r.admin,
            Some(json!({ "roles": { "referee": ["view_public", "referee"] } })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, _) = r.call("GET", "/admin/tickets", &referee, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (monitor, _) = r.staff("mona", "monitor").await;
    let (status, _) = r.call("GET", "/admin/tickets", &monitor, None).await;
    assert_eq!(status, StatusCode::OK);
    // A banned account is out, as everywhere.
    let (_, amina_id) = {
        let (_, me) = r.call("GET", "/me", &amina, None).await;
        ((), me["id"].as_i64().unwrap())
    };
    let (status, _) = r
        .call(
            "PUT",
            &format!("/admin/users/{amina_id}"),
            &r.admin,
            Some(json!({ "banned": true })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = r.call("GET", "/tickets/mine", &amina, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn two_staff_cannot_take_the_same_report_and_an_idle_owner_loses_it() {
    let r = rig().await;
    let (amina, _) = r.player("amina").await;
    let (omar, omar_id) = r.staff("omar", "monitor").await;
    let (lea, lea_id) = r.staff("lea", "monitor").await;
    let id = r.report(&amina, "flag", "Flag not accepted").await;

    let take = |token: &str| {
        let token = token.to_owned();
        let app = r.app.clone();
        async move {
            call(
                &app,
                "POST",
                &format!("/admin/tickets/{id}/take"),
                Some(&token),
                None,
            )
            .await
        }
    };
    // Pressed at the same moment, exactly one wins.
    let (a, b) = tokio::join!(take(&omar), take(&lea));
    let mut statuses = [a.0, b.0];
    statuses.sort();
    assert_eq!(
        statuses,
        [StatusCode::OK, StatusCode::CONFLICT],
        "{a:?} {b:?}"
    );
    let (loser, winner_id) = if a.0 == StatusCode::CONFLICT {
        (a.1, lea_id)
    } else {
        (b.1, omar_id)
    };
    assert!(
        loser["error"]
            .as_str()
            .unwrap()
            .starts_with("already taken by"),
        "{loser}"
    );
    let (owner, other, other_id) = if winner_id == omar_id {
        (&omar, &lea, lea_id)
    } else {
        (&lea, &omar, omar_id)
    };

    // The other cannot release or hand it over; the owner can hand it to them.
    let (status, _) = r
        .call("POST", &format!("/admin/tickets/{id}/release"), other, None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = r
        .call(
            "POST",
            &format!("/admin/tickets/{id}/assign"),
            other,
            Some(json!({ "user_id": other_id })),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Not yet stale: the owner has had no time to answer.
    let (status, _) = r
        .call("POST", &format!("/admin/tickets/{id}/take"), other, None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    // After fifteen minutes of the player waiting, anyone may take it over.
    sqlx::query(
        "UPDATE ticket SET claimed_at = claimed_at - 1000, last_player_at = last_player_at - 1000",
    )
    .execute(&r.pool)
    .await
    .unwrap();
    let (_, listed) = r.call("GET", "/admin/tickets?view=all", other, None).await;
    assert_eq!(listed["items"][0]["stale"], true);
    let (status, body) = r
        .call("POST", &format!("/admin/tickets/{id}/take"), other, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // Once the new owner has answered, the report is not stale however long it sits.
    let (status, _) = r
        .call(
            "POST",
            &format!("/admin/tickets/{id}/messages"),
            other,
            Some(json!({ "body": "Looking." })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    sqlx::query(
        "UPDATE ticket SET claimed_at = claimed_at - 5000, last_player_at = last_player_at - 5000",
    )
    .execute(&r.pool)
    .await
    .unwrap();
    let (status, _) = r
        .call("POST", &format!("/admin/tickets/{id}/take"), owner, None)
        .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "an answered report is not up for grabs"
    );

    // The new owner hands it to a staff member; handing to a player or a missing account is refused.
    let (_, player_id) = r.player("someone").await;
    for target in [player_id, 99_999] {
        let (status, _) = r
            .call(
                "POST",
                &format!("/admin/tickets/{id}/assign"),
                other,
                Some(json!({ "user_id": target })),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "target {target}");
    }
    let (status, _) = r
        .call(
            "POST",
            &format!("/admin/tickets/{id}/assign"),
            other,
            Some(json!({ "user_id": winner_id })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    // An organizer account can take any report away from anyone.
    let (status, _) = r
        .call(
            "POST",
            &format!("/admin/tickets/{id}/release"),
            &r.admin,
            None,
        )
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "the password session has no account, so it cannot take or release"
    );
    let (boss, _) = r.staff("boss", "admin").await;
    let (status, _) = r
        .call("POST", &format!("/admin/tickets/{id}/release"), &boss, None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, summary) = r.call("GET", "/admin/tickets/summary", &boss, None).await;
    assert_eq!(summary["unassigned"], 1);
    // Nothing is taken in a resolved report.
    r.call(
        "POST",
        &format!("/admin/tickets/{id}/resolve"),
        &boss,
        Some(json!({})),
    )
    .await;
    let (status, _) = r
        .call("POST", &format!("/admin/tickets/{id}/take"), &boss, None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn the_organizer_password_session_can_read_and_answer() {
    let r = rig().await;
    let (amina, _) = r.player("amina").await;
    let id = r.report(&amina, "other", "A question").await;
    let (status, body) = r.call("GET", "/admin/tickets", &r.admin, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, _) = r
        .call(
            "POST",
            &format!("/admin/tickets/{id}/messages"),
            &r.admin,
            Some(json!({ "body": "Answer" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = r
        .call(
            "POST",
            &format!("/admin/tickets/{id}/resolve"),
            &r.admin,
            Some(json!({ "note": "done" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, kept) = r
        .call("GET", "/tickets/mine?history=true", &amina, None)
        .await;
    assert_eq!(kept["items"][0]["state"], "resolved");
}

#[tokio::test]
async fn limits_and_hostile_input_are_refused_with_a_reason() {
    let r = rig().await;
    let (amina, _) = r.player("amina").await;
    let post = |body: Value| {
        let app = r.app.clone();
        let token = amina.clone();
        async move { call(&app, "POST", "/tickets", Some(&token), Some(body)).await }
    };
    let ok = json!({ "category": "vpn", "subject": "s", "body": "b" });
    let with = |key: &str, value: Value| {
        let mut v = ok.clone();
        v[key] = value;
        v
    };
    for (what, body) in [
        ("an unknown category", with("category", json!("billing"))),
        (
            "an injected category",
            with("category", json!("vpn'; DROP TABLE report; --")),
        ),
        ("an empty subject", with("subject", json!("   "))),
        (
            "a subject with a line break",
            with("subject", json!("a\nb")),
        ),
        (
            "a subject that is too long",
            with("subject", json!("x".repeat(121))),
        ),
        ("an empty message", with("body", json!(""))),
        (
            "a message that is too long",
            with("body", json!("x".repeat(2001))),
        ),
        ("a control character", with("body", json!("a\u{1b}[31mred"))),
        ("a NUL byte", with("body", json!("a\u{0}b"))),
        (
            "a right to left override",
            with("body", json!("see \u{202e}gnp.exe")),
        ),
        (
            "an event that does not exist",
            with("event_id", json!(99_999)),
        ),
        (
            "a challenge that does not exist",
            with("challenge_id", json!(99_999)),
        ),
        ("a field that does not exist", with("is_staff", json!(true))),
        ("a wrong type", with("event_id", json!("1"))),
    ] {
        let (status, body) = post(body).await;
        assert!(
            status == StatusCode::BAD_REQUEST || status == StatusCode::UNPROCESSABLE_ENTITY,
            "{what}: {status} {body}"
        );
    }
    // Nothing was stored by any of them.
    let (_, mine) = r.call("GET", "/tickets/mine", &amina, None).await;
    assert_eq!(mine["total"], 0);

    // Text is kept as text: markup comes back unchanged for the page to show as plain text.
    let (status, body) = post(with(
        "body",
        json!("<img src=x onerror=alert(1)> {{7*7}} é 日本"),
    ))
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["id"].as_i64().unwrap();
    let (_, thread) = r.call("GET", &format!("/tickets/{id}"), &amina, None).await;
    assert_eq!(
        thread["messages"][0]["body"],
        "<img src=x onerror=alert(1)> {{7*7}} é 日本"
    );

    // A second report about the same thing is a message in the first, not a duplicate.
    let (status, body) = post(with("body", json!("still broken"))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["existing"], true);
    assert_eq!(body["id"], id);
    let (_, mine) = r.call("GET", "/tickets/mine", &amina, None).await;
    assert_eq!(mine["total"], 1);

    // A body past the player limit is refused before it is read.
    let (status, _) = post(with("body", json!("x".repeat(20_000)))).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);

    // Five new reports an hour, then a wait.
    for category in ["instance", "flag", "scoreboard", "account"] {
        r.report(&amina, category, "another").await;
    }
    let (status, body) = post(with("category", json!("cheating"))).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("reports"),
        "{body}"
    );
    // The count is per player.
    let (bruno, _) = r.player("bruno").await;
    r.report(&bruno, "other", "mine").await;

    // Twenty messages an hour.
    sqlx::query("UPDATE ticket_message SET created_at = created_at - 7200")
        .execute(&r.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE ticket SET created_at = created_at - 7200")
        .execute(&r.pool)
        .await
        .unwrap();
    let mut refused = None;
    for n in 0..25 {
        let (status, _) = r
            .call(
                "POST",
                &format!("/tickets/{id}/messages"),
                &amina,
                Some(json!({ "body": format!("m{n}") })),
            )
            .await;
        if status != StatusCode::OK {
            refused = Some((n, status));
            break;
        }
    }
    assert_eq!(refused, Some((20, StatusCode::TOO_MANY_REQUESTS)));
}

#[tokio::test]
async fn staff_searches_and_pages_are_bound_and_escaped() {
    let r = rig().await;
    let (staff, _) = r.staff("mona", "monitor").await;
    for n in 0..4 {
        let (token, _) = r.player(&format!("player{n}")).await;
        r.report(&token, "vpn", &format!("100% broken_{n}")).await;
    }
    let (_, all) = r
        .call("GET", "/admin/tickets?per_page=2", &staff, None)
        .await;
    assert_eq!(all["total"], 4);
    assert_eq!(all["items"].as_array().unwrap().len(), 2);
    assert_eq!(all["per_page"], 2);
    let (_, big) = r
        .call("GET", "/admin/tickets?per_page=100000&page=0", &staff, None)
        .await;
    assert_eq!(big["per_page"], 100);
    assert_eq!(big["page"], 1);
    let (_, beyond) = r.call("GET", "/admin/tickets?page=9", &staff, None).await;
    assert_eq!(beyond["items"].as_array().unwrap().len(), 0);
    assert_eq!(beyond["total"], 4);

    // LIKE wildcards are matched literally, quotes are only text.
    let (_, one) = r
        .call("GET", "/admin/tickets?q=100%25%20broken_2", &staff, None)
        .await;
    assert_eq!(one["total"], 1);
    let (_, none) = r.call("GET", "/admin/tickets?q=%25", &staff, None).await;
    assert_eq!(none["total"], 4, "the percent sign is in every subject");
    let (_, none) = r.call("GET", "/admin/tickets?q=_", &staff, None).await;
    assert_eq!(none["total"], 4, "the underscore is in every subject");
    let (_, none) = r.call("GET", "/admin/tickets?q=zzz", &staff, None).await;
    assert_eq!(none["total"], 0);
    let (status, _) = r
        .call(
            "GET",
            "/admin/tickets?q=%27%20OR%201%3D1%20--",
            &staff,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    for bad in ["view=everything", "category=nope", "q=a%00b"] {
        let (status, _) = r
            .call("GET", &format!("/admin/tickets?{bad}"), &staff, None)
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }
    let (_, empty) = r
        .call("GET", "/admin/tickets?view=mine", &staff, None)
        .await;
    assert_eq!(empty["total"], 0);
}

#[tokio::test]
async fn many_reports_about_one_problem_are_grouped_and_answered_together() {
    let r = rig().await;
    let (staff, _) = r.staff("mona", "monitor").await;
    let mut players = Vec::new();
    let mut ids = Vec::new();
    for n in 0..4 {
        let (token, _) = r.player(&format!("player{n}")).await;
        ids.push(r.report(&token, "instance", "Cannot start").await);
        players.push(token);
    }
    let (token, _) = r.player("odd").await;
    r.report(&token, "flag", "Different").await;

    let (_, groups) = r.call("GET", "/admin/tickets/groups", &staff, None).await;
    let groups = groups["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 1, "two reports are not a group of three");
    assert_eq!(groups[0]["category"], "instance");
    assert_eq!(groups[0]["count"], 4);

    // One answer reaches all four, and each player is told.
    let (status, body) = r
        .call(
            "POST",
            "/admin/tickets/bulk",
            &staff,
            Some(json!({ "ids": ids, "action": "reply", "body": "The lab host is back." })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["done"], 4);
    for token in &players {
        let (_, unread) = r.call("GET", "/tickets/unread", token, None).await;
        assert_eq!(unread["unread"], 1, "each player has one unread answer");
        assert_eq!(r.bell(token).await, 0);
    }
    let (status, body) = r
        .call(
            "POST",
            "/admin/tickets/bulk",
            &staff,
            Some(json!({ "ids": ids, "action": "resolve", "note": "same cause" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["done"], 4);
    // Doing it again skips what is already resolved instead of failing.
    let (_, again) = r
        .call(
            "POST",
            "/admin/tickets/bulk",
            &staff,
            Some(json!({ "ids": ids, "action": "resolve" })),
        )
        .await;
    assert_eq!(
        (again["done"].clone(), again["skipped"].clone()),
        (json!(0), json!(4))
    );
    assert_eq!(r.audited("ticket_bulk").await, 3);

    // Bounds: nothing, too many, a duplicate list, an unknown action, an empty answer.
    for body in [
        json!({ "ids": [], "action": "resolve" }),
        json!({ "ids": (1..=51).collect::<Vec<i64>>(), "action": "resolve" }),
        json!({ "ids": [1], "action": "delete" }),
        json!({ "ids": [1], "action": "reply", "body": "  " }),
    ] {
        let (status, _) = r
            .call("POST", "/admin/tickets/bulk", &staff, Some(body.clone()))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }
    let (_, dup) = r
        .call(
            "POST",
            "/admin/tickets/bulk",
            &staff,
            Some(json!({ "ids": [ids[0], ids[0], ids[0]], "action": "reply", "body": "x" })),
        )
        .await;
    assert_eq!(dup["skipped"], 1, "the same id is handled once");
}

#[tokio::test]
async fn a_thread_cannot_grow_without_end() {
    let r = rig().await;
    let (amina, _) = r.player("amina").await;
    let (staff, _) = r.staff("mona", "monitor").await;
    let id = r.report(&amina, "other", "Chatty").await;
    let mut now_rows = 1;
    while now_rows < 200 {
        sqlx::query("INSERT INTO ticket_message (ticket_id, author_id, kind, internal, body, created_at) VALUES (?, NULL, 'system', 1, 'x', 1)")
            .bind(id)
            .execute(&r.pool)
            .await
            .unwrap();
        now_rows += 1;
    }
    let (status, body) = r
        .call(
            "POST",
            &format!("/tickets/{id}/messages"),
            &amina,
            Some(json!({ "body": "one more" })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let (status, _) = r
        .call(
            "POST",
            &format!("/admin/tickets/{id}/messages"),
            &staff,
            Some(json!({ "body": "one more" })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_referee_handles_reports_and_forwards_what_they_cannot_resolve_to_the_admins() {
    let r = rig().await;
    let (amina, _) = r.player("amina").await;
    let (rey, rey_id) = r.staff("rey", "referee").await;
    let (omar, _) = r.staff("omar", "monitor").await;
    let (boss, _) = r.staff("bossadmin", "admin").await;
    let first = r
        .report(&amina, "instance", "My instance will not start")
        .await;
    let second = r.report(&amina, "vpn", "The tunnel is down").await;

    // A referee sees the inbox and handles a report like any organizer.
    let (status, inbox) = r.call("GET", "/admin/tickets", &rey, None).await;
    assert_eq!(status, StatusCode::OK, "{inbox}");
    assert_eq!(inbox["total"], 2);
    let (status, _) = r
        .call("POST", &format!("/admin/tickets/{second}/take"), &rey, None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = r
        .call(
            "POST",
            &format!("/admin/tickets/{second}/messages"),
            &rey,
            Some(json!({ "body": "Download the profile again." })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // They take the first one, cannot fix it, and forward it with a note. It leaves their hands.
    r.call("POST", &format!("/admin/tickets/{first}/take"), &rey, None)
        .await;
    let (status, body) = r
        .call(
            "POST",
            &format!("/admin/tickets/{first}/escalate"),
            &rey,
            Some(json!({ "note": "needs the lab host restarted" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, shown) = r
        .call("GET", &format!("/admin/tickets/{first}"), &rey, None)
        .await;
    assert!(shown["report"]["escalated_at"].is_number());
    assert_eq!(shown["report"]["escalated_by_name"], "rey");
    assert!(shown["report"]["assignee_id"].is_null());
    assert_eq!(shown["report"]["state"], "open");

    // The referee and the monitor can read it but not act on it. Nothing they send changes it.
    for token in [&rey, &omar] {
        for (path, body) in [
            ("take", None),
            ("messages", Some(json!({ "body": "I will answer this" }))),
            ("resolve", Some(json!({}))),
        ] {
            let (status, reply) = r
                .call(
                    "POST",
                    &format!("/admin/tickets/{first}/{path}"),
                    token,
                    body,
                )
                .await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {reply}");
        }
        let (status, _) = r
            .call("GET", &format!("/admin/tickets/{first}"), token, None)
            .await;
        assert_eq!(status, StatusCode::OK);
    }
    // Forwarding it twice, or forwarding someone else's report, is refused.
    let (status, _) = r
        .call(
            "POST",
            &format!("/admin/tickets/{first}/escalate"),
            &rey,
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = r
        .call(
            "POST",
            &format!("/admin/tickets/{second}/take"),
            &omar,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = r
        .call(
            "POST",
            &format!("/admin/tickets/{second}/escalate"),
            &omar,
            Some(json!({})),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "monitor cannot forward a report a referee holds"
    );
    // An admin has nobody above them.
    let (status, _) = r
        .call(
            "POST",
            &format!("/admin/tickets/{second}/escalate"),
            &boss,
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // A bulk answer skips what was forwarded.
    let (status, body) = r
        .call(
            "POST",
            "/admin/tickets/bulk",
            &rey,
            Some(json!({ "ids": [first, second], "action": "reply", "body": "Fixed, try again." })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["done"], 1);
    assert_eq!(body["skipped"], 1);

    // The counts: not waiting for the referee, waiting for the admin.
    let (_, mine) = r.call("GET", "/admin/tickets/summary", &rey, None).await;
    assert_eq!(mine["waiting"], 0);
    assert_eq!(mine["escalated"], 1);
    let (_, theirs) = r.call("GET", "/admin/tickets/summary", &boss, None).await;
    assert_eq!(theirs["waiting"], 1);
    assert_eq!(theirs["escalated"], 1);
    let (_, listed) = r
        .call("GET", "/admin/tickets?view=escalated", &boss, None)
        .await;
    assert_eq!(listed["total"], 1);
    assert_eq!(listed["items"][0]["id"], first);

    // The player sees none of it: the forwarding line is staff only.
    let (_, seen) = r
        .call("GET", &format!("/tickets/{first}"), &amina, None)
        .await;
    assert!(!seen.to_string().contains("forwarded"));
    assert!(!seen.to_string().contains("admins"));

    // An admin cannot hand it back to a referee; they take it, answer and resolve it.
    let (status, _) = r
        .call(
            "POST",
            &format!("/admin/tickets/{first}/assign"),
            &boss,
            Some(json!({ "user_id": rey_id })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = r
        .call("POST", &format!("/admin/tickets/{first}/take"), &boss, None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = r
        .call(
            "POST",
            &format!("/admin/tickets/{first}/messages"),
            &boss,
            Some(json!({ "body": "The lab host is restarted." })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = r
        .call(
            "POST",
            &format!("/admin/tickets/{first}/resolve"),
            &boss,
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(r.audited("ticket_escalate").await, 1);
}
