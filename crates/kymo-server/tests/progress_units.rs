//! Progress counted in units: one per flag of a multi flag challenge, one per DFIR question,
//! one for a plain, coding or Responder challenge. The scoreboard, the progress pages and the
//! CSV all count the same way, over released and visible challenges only.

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
/// Far enough ahead that a challenge released then is never out during the test.
const LATER: i64 = 4_000_000_000;

async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let (status, bytes) = raw(app, method, uri, token, body).await;
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn raw(
    app: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Vec<u8>) {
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
    (status, bytes.to_vec())
}

struct Ctx {
    pool: SqlitePool,
    /// For raw SQL edits: they stand for admin changes, which tell the server to rebuild boards.
    state: AppState,
    app: Router,
    admin: String,
    event_id: i64,
    slug: String,
    category: Value,
}

impl Ctx {
    async fn new(mode: &str) -> Ctx {
        let pool = db::connect("sqlite::memory:").await.unwrap();
        let state = AppState::new(pool.clone(), PASSWORD).unwrap();
        let app = router(state.clone());
        let (status, body) = call(
            &app,
            "POST",
            "/auth/login",
            None,
            Some(json!({ "password": PASSWORD })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let admin = body["token"].as_str().unwrap().to_owned();
        let mut event =
            json!({ "name": "Units", "kind": "jeopardy", "mode": mode, "scoreboard_public": true });
        if mode == "team" {
            event["team_min"] = json!(1);
            event["team_max"] = json!(3);
        }
        let (status, e) = call(&app, "POST", "/admin/events", Some(&admin), Some(event)).await;
        assert_eq!(status, StatusCode::CREATED, "{e}");
        let event_id = e["id"].as_i64().unwrap();
        let (_, category) = call(
            &app,
            "POST",
            &format!("/admin/events/{event_id}/categories"),
            Some(&admin),
            Some(json!({ "name": "Mixed" })),
        )
        .await;
        let ctx = Ctx {
            pool,
            state,
            app,
            admin,
            event_id,
            slug: e["slug"].as_str().unwrap().to_owned(),
            category: category["id"].clone(),
        };
        ctx.sql(
            "UPDATE event SET state = 'registration_open' WHERE id = ?",
            &[event_id],
        )
        .await;
        // Twelve answers in a row would hit the default rate limit.
        let (status, b) = ctx
            .admin(
                "PUT",
                &format!("/admin/events/{event_id}/jeopardy"),
                Some(json!({ "tie_breaks": ["earliest_last_solve"], "rate_max_attempts": 1000, "rate_window_secs": 60, "rate_lockout_secs": 0 })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{b}");
        ctx
    }

    async fn admin(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        call(&self.app, method, uri, Some(&self.admin), body).await
    }

    /// A challenge from these fields over a plain 100 point flag; published unless `draft`.
    async fn challenge(&self, extra: Value, draft: bool) -> i64 {
        let mut body = json!({
            "category_id": self.category,
            "title": "Plain",
            "scoring": { "kind": "static", "points": 100 },
            "flag": { "kind": "static", "value": "KYMO{plain}" },
            "flag_prefix": "KYMO{",
            "flag_suffix": "}",
        });
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        let (status, made) = self
            .admin(
                "POST",
                &format!("/admin/events/{}/challenges", self.event_id),
                Some(body),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{made}");
        let id = made["id"].as_i64().unwrap();
        if !draft {
            let (status, b) = self
                .admin("POST", &format!("/admin/challenges/{id}/publish"), None)
                .await;
            assert_eq!(status, StatusCode::OK, "{b}");
        }
        id
    }

    /// A multi flag challenge with flags `KYMO{one}` and `KYMO{two}`, 50 points each.
    async fn two_flags(&self) -> i64 {
        self.challenge(
            json!({ "title": "Box", "flags": [
                { "name": "one", "value": "KYMO{one}" },
                { "name": "two", "value": "KYMO{two}" } ] }),
            false,
        )
        .await
    }

    /// A DFIR challenge of `n` questions worth 10 each, answered `a0`, `a1`, ...
    async fn dfir(&self, n: usize) -> (i64, Vec<i64>) {
        let points = i64::try_from(n).unwrap() * 10;
        let (status, made) = self
            .admin(
                "POST",
                &format!("/admin/events/{}/challenges", self.event_id),
                Some(json!({ "category_id": self.category, "title": "Disk", "kind": "dfir", "scoring": { "kind": "static", "points": points } })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{made}");
        let id = made["id"].as_i64().unwrap();
        let items: Vec<Value> = (0..n)
            .map(|i| json!({ "question": format!("Question {i}?"), "answer": { "kind": "static", "value": format!("a{i}") }, "points": 10 }))
            .collect();
        let (status, saved) = self
            .admin(
                "PUT",
                &format!("/admin/challenges/{id}/items"),
                Some(json!({ "items": items })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{saved}");
        self.admin("POST", &format!("/admin/challenges/{id}/publish"), None)
            .await;
        let ids = saved
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["id"].as_i64().unwrap())
            .collect();
        (id, ids)
    }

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

    async fn register(&self, token: &str) {
        let (status, body) = call(
            &self.app,
            "POST",
            &format!("/events/{}/register", self.slug),
            Some(token),
            None,
        )
        .await;
        assert!(status.is_success(), "{status} {body}");
    }

    async fn sql(&self, statement: &'static str, binds: &[i64]) {
        let mut q = sqlx::query(statement);
        for b in binds {
            q = q.bind(*b);
        }
        q.execute(&self.pool).await.unwrap();
        self.state.notify(&self.slug);
    }

    async fn live(&self) {
        self.sql(
            "UPDATE event SET state = 'live' WHERE id = ?",
            &[self.event_id],
        )
        .await;
    }

    async fn submit(&self, token: &str, challenge: i64, flag: &str) {
        let (status, body) = call(
            &self.app,
            "POST",
            &format!("/events/{}/challenges/{challenge}/submit", self.slug),
            Some(token),
            Some(json!({ "flag": flag })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["verdict"], "correct", "{body}");
    }

    async fn answer(&self, token: &str, challenge: i64, item: i64, value: &str) {
        let (status, body) = call(
            &self.app,
            "POST",
            &format!(
                "/events/{}/challenges/{challenge}/items/{item}/submit",
                self.slug
            ),
            Some(token),
            Some(json!({ "flag": value })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["correct"], true, "{body}");
    }

    async fn board(&self) -> Value {
        let (status, b) = call(
            &self.app,
            "GET",
            &format!("/events/{}/scoreboard?matrix=true", self.slug),
            // Signed in: anonymous answers are cached, and the SQL changes below notify nobody.
            Some(&self.admin),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{b}");
        bounded(&b);
        b
    }

    async fn progress(&self, token: &str) -> Value {
        let (status, p) = call(
            &self.app,
            "GET",
            &format!("/events/{}/progress", self.slug),
            Some(token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{p}");
        bounded(&p);
        p
    }

    async fn csv(&self) -> String {
        let (status, bytes) = raw(
            &self.app,
            "GET",
            &format!("/admin/events/{}/scoreboard.csv", self.event_id),
            Some(&self.admin),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        String::from_utf8(bytes).unwrap()
    }
}

/// No done count above its total, anywhere in a scoreboard or progress answer.
fn bounded(v: &Value) {
    let as_u = |x: &Value| x.as_u64().unwrap();
    if let Some(rows) = v["rows"].as_array() {
        for row in rows {
            assert!(as_u(&row["done"]) <= as_u(&v["total"]), "{v}");
        }
    }
    if v["challenges"].is_array() && v.get("done").is_some() {
        assert!(as_u(&v["done"]) <= as_u(&v["total"]), "{v}");
        let mut sum = 0;
        for c in v["challenges"].as_array().unwrap() {
            assert!(as_u(&c["done"]) <= as_u(&c["total"]), "{v}");
            sum += as_u(&c["done"]);
        }
        assert_eq!(sum, as_u(&v["done"]), "{v}");
    }
}

fn row_of<'a>(board: &'a Value, name: &str) -> &'a Value {
    board["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == name)
        .unwrap()
}

fn line_of<'a>(progress: &'a Value, title: &str) -> &'a Value {
    progress["challenges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["title"] == title)
        .unwrap()
}

#[tokio::test]
async fn two_of_three_dfir_questions_show_two_of_three() {
    let c = Ctx::new("solo").await;
    let (disk, items) = c.dfir(3).await;
    let (alice, _) = c.player("alice").await;
    c.register(&alice).await;
    c.live().await;
    c.answer(&alice, disk, items[0], "a0").await;
    c.answer(&alice, disk, items[2], "a2").await;

    let board = c.board().await;
    assert_eq!(
        (board["total"].clone(), board["unit"].clone()),
        (json!(3), json!("answers"))
    );
    let row = row_of(&board, "alice");
    assert_eq!(
        (row["done"].clone(), row["points"].clone()),
        (json!(2), json!(20))
    );
    assert_eq!(row["solved"], json!([]), "not every question yet");

    let p = c.progress(&alice).await;
    assert_eq!(
        (p["done"].clone(), p["total"].clone()),
        (json!(2), json!(3))
    );
    let disk_line = line_of(&p, "Disk");
    assert_eq!(
        (
            disk_line["done"].clone(),
            disk_line["total"].clone(),
            disk_line["points"].clone()
        ),
        (json!(2), json!(3), json!(20)),
        "partial DFIR progress and points are visible"
    );
}

#[tokio::test]
async fn two_flags_and_ten_answers_total_twelve() {
    let c = Ctx::new("solo").await;
    let boxed = c.two_flags().await;
    let (disk, items) = c.dfir(10).await;
    // Neither a draft nor a challenge released later counts.
    c.challenge(json!({ "title": "Draft" }), true).await;
    let later = c.challenge(json!({ "title": "Later" }), false).await;
    c.sql(
        "UPDATE challenge SET release_at = ? WHERE id = ?",
        &[LATER, later],
    )
    .await;
    let (alice, _) = c.player("alice").await;
    let (bob, _) = c.player("bob").await;
    c.register(&alice).await;
    c.register(&bob).await;
    c.live().await;

    let board = c.board().await;
    assert_eq!(board["total"], 12);
    assert_eq!(row_of(&board, "alice")["done"], 0);
    let shown: Vec<i64> = board["challenges"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_i64().unwrap())
        .collect();
    assert_eq!(shown, [boxed, disk]);

    c.submit(&alice, boxed, "KYMO{one}").await;
    for (i, item) in items.iter().enumerate().take(6) {
        c.answer(&alice, disk, *item, &format!("a{i}")).await;
    }
    let board = c.board().await;
    let row = row_of(&board, "alice");
    assert_eq!(
        (row["done"].clone(), board["total"].clone()),
        (json!(7), json!(12))
    );
    assert_eq!(row["points"], 110);
    let p = c.progress(&alice).await;
    assert_eq!(
        (p["done"].clone(), p["total"].clone(), p["points"].clone()),
        (json!(7), json!(12), json!(110))
    );
    let b = line_of(&p, "Box");
    assert_eq!(
        (b["done"].clone(), b["total"].clone(), b["points"].clone()),
        (json!(1), json!(2), json!(50))
    );
    let d = line_of(&p, "Disk");
    assert_eq!(
        (d["done"].clone(), d["total"].clone(), d["points"].clone()),
        (json!(6), json!(10), json!(60))
    );

    // Every unit done.
    c.submit(&alice, boxed, "KYMO{two}").await;
    for (i, item) in items.iter().enumerate().skip(6) {
        c.answer(&alice, disk, *item, &format!("a{i}")).await;
    }
    let board = c.board().await;
    let row = row_of(&board, "alice");
    assert_eq!(
        (row["done"].clone(), board["total"].clone()),
        (json!(12), json!(12))
    );
    assert_eq!(row["points"], 200);
    assert_eq!(row["solved"], json!([boxed, disk]));
    assert_eq!(row_of(&board, "bob")["done"], 0);
    let p = c.progress(&alice).await;
    assert_eq!(
        (p["done"].clone(), p["total"].clone(), p["points"].clone()),
        (json!(12), json!(12), json!(200))
    );
    let csv = c.csv().await;
    assert!(
        csv.starts_with("rank,name,points,done,total,last_solve_at\r\n"),
        "{csv}"
    );
    assert!(csv.contains("\"alice\",200,12,12,"), "{csv}");
    assert!(csv.contains("\"bob\",0,0,12,"), "{csv}");
}

#[tokio::test]
async fn coding_and_responder_count_one_and_hidden_challenges_never_count() {
    let c = Ctx::new("solo").await;
    let plain = c.challenge(json!({ "title": "Plain" }), false).await;
    let code = c
        .challenge(json!({ "title": "Code", "kind": "code" }), true)
        .await;
    let config = json!({
        "languages": [ { "id": "python", "label": "Python 3", "artifact": "judge/py:1" } ],
        "cases": [ { "input": "1 2", "expected": "3", "sample": true } ],
        "time_limit_ms": 1000,
        "memory_mb": 64
    });
    let (status, b) = c
        .admin(
            "PUT",
            &format!("/admin/challenges/{code}/code"),
            Some(config),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{b}");
    let (status, b) = c
        .admin("POST", &format!("/admin/challenges/{code}/publish"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{b}");
    let responder = c.challenge(json!({ "title": "Fixer" }), false).await;
    c.sql(
        "UPDATE challenge SET responder = 1 WHERE id = ?",
        &[responder],
    )
    .await;
    let (alice, alice_id) = c.player("alice").await;
    c.register(&alice).await;
    c.live().await;
    c.submit(&alice, plain, "KYMO{plain}").await;
    // What the judge and the Verifier flow write when they pass: one solve each.
    for id in [code, responder] {
        sqlx::query("INSERT INTO solve (event_id, challenge_id, participant_id, user_id, at, hints_cost) VALUES (?, ?, ?, ?, 1, 0)")
            .bind(c.event_id)
            .bind(id)
            .bind(alice_id)
            .bind(alice_id)
            .execute(&c.pool)
            .await
            .unwrap();
    }
    let board = c.board().await;
    assert_eq!(
        (board["total"].clone(), board["unit"].clone()),
        (json!(3), json!("flags"))
    );
    assert_eq!(row_of(&board, "alice")["done"], 3);
    let p = c.progress(&alice).await;
    for title in ["Plain", "Code", "Fixer"] {
        let line = line_of(&p, title);
        assert_eq!(
            (line["done"].clone(), line["total"].clone()),
            (json!(1), json!(1)),
            "{title}"
        );
    }

    // Solved challenges that stop counting take their done units with them, so done never
    // goes above the total, whatever is hidden or held back.
    let cases: [(&'static str, Vec<i64>, u64); 3] = [
        (
            "UPDATE challenge SET release_at = ? WHERE id = ?",
            vec![LATER, plain],
            2,
        ),
        (
            "UPDATE challenge SET state = 'draft' WHERE id = ?",
            vec![code],
            1,
        ),
        (
            "UPDATE challenge SET release_at = NULL WHERE id = ?",
            vec![plain],
            2,
        ),
    ];
    for (statement, binds, total) in cases {
        c.sql(statement, &binds).await;
        let board = c.board().await;
        assert_eq!(board["total"], total, "{statement}");
        assert_eq!(row_of(&board, "alice")["done"], total, "{statement}");
        let p = c.progress(&alice).await;
        assert_eq!(
            (p["done"].clone(), p["total"].clone()),
            (json!(total), json!(total)),
            "{statement}"
        );
    }
}

#[tokio::test]
async fn team_progress_lists_each_members_answers_and_flags() {
    let c = Ctx::new("team").await;
    let boxed = c.two_flags().await;
    let (disk, items) = c.dfir(3).await;
    let (owner, _) = c.player("owner").await;
    let (mate, mate_id) = c.player("mate").await;
    let (_, red) = call(
        &c.app,
        "POST",
        "/teams",
        Some(&owner),
        Some(json!({ "name": "Red" })),
    )
    .await;
    let (status, _) = call(
        &c.app,
        "POST",
        "/teams/join",
        Some(&mate),
        Some(json!({ "invite_code": red["invite_code"] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    c.register(&owner).await;
    c.live().await;
    c.answer(&mate, disk, items[0], "a0").await;
    c.answer(&mate, disk, items[1], "a1").await;
    c.answer(&owner, disk, items[2], "a2").await;
    c.submit(&owner, boxed, "KYMO{two}").await;

    let board = c.board().await;
    assert_eq!(board["total"], 5);
    let row = row_of(&board, "Red");
    assert_eq!(
        (row["done"].clone(), row["points"].clone()),
        (json!(4), json!(80))
    );

    let (status, body) = call(
        &c.app,
        "GET",
        &format!("/teams/{}/progress?event={}", red["id"], c.slug),
        Some(&mate),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    bounded(&body["team"]);
    assert_eq!(
        (body["team"]["done"].clone(), body["team"]["total"].clone()),
        (json!(4), json!(5))
    );
    let members = body["members"].as_array().unwrap();
    let mate_row = members.iter().find(|m| m["user_id"] == mate_id).unwrap();
    assert_eq!(mate_row["points"], 20);
    let d = line_of(mate_row, "Disk");
    assert_eq!(
        (d["done"].clone(), d["total"].clone(), d["points"].clone()),
        (json!(2), json!(3), json!(20))
    );
    let owner_row = members.iter().find(|m| m["username"] == "owner").unwrap();
    assert_eq!(owner_row["points"], 60);
    let b = line_of(owner_row, "Box");
    assert_eq!(
        (b["done"].clone(), b["total"].clone(), b["points"].clone()),
        (json!(1), json!(2), json!(50))
    );
    assert_eq!(line_of(owner_row, "Disk")["done"], 1);
}

/// Requests that read the board share one build of it until something changes: `notify` (a
/// solve, an admin edit) makes the next reader build it again.
#[tokio::test]
async fn readers_share_one_board_until_a_change_is_announced() {
    use kymo_server::jeopardy_store::Board;
    let c = Ctx::new("solo").await;
    let event = kymo_server::event_store::by_slug(&c.pool, &c.slug)
        .await
        .unwrap();
    let first = Board::cached(&c.state, &event).await.unwrap();
    let second = Board::cached(&c.state, &event).await.unwrap();
    assert!(std::sync::Arc::ptr_eq(&first, &second), "one build shared");
    c.state.notify(&c.slug);
    let third = Board::cached(&c.state, &event).await.unwrap();
    assert!(
        !std::sync::Arc::ptr_eq(&first, &third),
        "rebuilt after a change"
    );
}
