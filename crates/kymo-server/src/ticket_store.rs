//! Reports: problems a signed in player sends to the organizers, and the conversation about each.
//!
//! Everything a player may do is bound to the player's own user id in SQL, so another player's
//! report is "not found", never "forbidden". A staff only note (`internal`) is filtered out in the
//! queries that feed a player, not in the handlers. Staff are not members of a report: any
//! account holding the permission may read it, and `assignee_id` only says who is on it.

use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{FromRow, SqlitePool};

use crate::error::ApiError;

pub const CATEGORIES: [&str; 7] = [
    "instance",
    "vpn",
    "flag",
    "scoreboard",
    "account",
    "cheating",
    "other",
];
pub const SUBJECT_MAX: usize = 120;
pub const BODY_MAX: usize = 2000;
pub const NOTE_MAX: usize = 500;
/// A player may open this many reports an hour, and write this many messages an hour.
pub const NEW_PER_HOUR: i64 = 5;
pub const MESSAGES_PER_HOUR: i64 = 20;
/// A thread stops growing here, so one report cannot become an endless chat.
pub const MESSAGES_PER_REPORT: i64 = 200;
/// How long after a report is resolved its player may reopen it.
pub const REOPEN_WINDOW: i64 = 48 * 3600;
/// A report a staff member took, that the player has been waiting on this long, may be taken by
/// anyone else. Nobody's report is stuck because they went to lunch.
pub const STALE_AFTER: i64 = 15 * 60;
/// Reports one bulk action may touch.
pub const BULK_MAX: usize = 50;

/// The category as it is stored, or a 400.
pub fn category(raw: &str) -> Result<&'static str, ApiError> {
    CATEGORIES
        .into_iter()
        .find(|c| *c == raw.trim())
        .ok_or_else(|| ApiError::BadRequest("choose what the problem is about".into()))
}

/// Characters that change how text is laid out or hidden, used to disguise one name as another.
fn is_disguise(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// Text a person typed: trimmed, not empty, not longer than `max` characters, no control or
/// layout characters (a line break and a tab only when `multiline`).
pub fn clean(raw: &str, max: usize, what: &str, multiline: bool) -> Result<String, ApiError> {
    let text = raw.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim();
    if text.is_empty() {
        return Err(ApiError::BadRequest(format!("{what} cannot be empty")));
    }
    if text.chars().count() > max {
        return Err(ApiError::BadRequest(format!(
            "{what} is too long: at most {max} characters"
        )));
    }
    let bad = text
        .chars()
        .any(|c| is_disguise(c) || (c.is_control() && !(multiline && (c == '\n' || c == '\t'))));
    if bad {
        return Err(ApiError::BadRequest(format!(
            "{what} has characters that are not allowed"
        )));
    }
    Ok(text.to_owned())
}

#[derive(Debug, Clone, FromRow)]
pub struct Row {
    pub id: i64,
    pub user_id: i64,
    pub category: String,
    pub state: String,
    pub assignee_id: Option<i64>,
    pub claimed_at: Option<i64>,
    pub last_player_at: i64,
    pub resolved_at: Option<i64>,
    pub escalated_at: Option<i64>,
}

const ROW: &str = "id, user_id, category, state, assignee_id, claimed_at, last_player_at, resolved_at, escalated_at";

pub async fn by_id(pool: &SqlitePool, id: i64) -> Result<Row, ApiError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ROW} FROM ticket WHERE id = ?"
    )))
    .bind(id)
    .fetch_one(pool)
    .await?)
}

/// The player's own report, or not found.
pub async fn of_player(pool: &SqlitePool, user_id: i64, id: i64) -> Result<Row, ApiError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ROW} FROM ticket WHERE id = ? AND user_id = ?"
    )))
    .bind(id)
    .bind(user_id)
    .fetch_one(pool)
    .await?)
}

/// What the platform knows about the player when a report is made. Only things the server saw
/// itself, never what the browser says about itself.
async fn context_of(pool: &SqlitePool, user_id: i64) -> Result<String, ApiError> {
    let last: Option<(String, i64, Option<i64>, String)> = sqlx::query_as(
        "SELECT i.state, i.started_at, i.stopped_at, c.title FROM instance i JOIN challenge c ON c.id = i.challenge_id WHERE i.user_id = ? ORDER BY i.id DESC LIMIT 1",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    let context = match last {
        Some((state, started_at, stopped_at, title)) => json!({
            "instance": { "state": state, "started_at": started_at, "stopped_at": stopped_at, "challenge": title }
        }),
        None => json!({}),
    };
    Ok(context.to_string())
}

pub struct NewReport {
    pub category: &'static str,
    pub subject: String,
    pub body: String,
    pub event_id: Option<i64>,
    pub challenge_id: Option<i64>,
}

/// What opening a report did: a new one, or a message added to the open one about the same thing.
pub struct Opened {
    pub id: i64,
    pub existing: bool,
}

/// The seconds until the oldest of `times` leaves the one hour window, at least one.
fn wait_for(now: i64, oldest: Option<i64>) -> i64 {
    (oldest.unwrap_or(now) + 3600 - now).max(1)
}

async fn hourly_messages(
    tx: &mut sqlx::SqliteConnection,
    now: i64,
    author: i64,
) -> Result<(), ApiError> {
    let (count, oldest): (i64, Option<i64>) = sqlx::query_as(
        "SELECT COUNT(*), MIN(created_at) FROM ticket_message WHERE author_id = ? AND kind = 'player' AND created_at > ?",
    )
    .bind(author)
    .bind(now - 3600)
    .fetch_one(&mut *tx)
    .await?;
    if count >= MESSAGES_PER_HOUR {
        return Err(ApiError::TooMany {
            what: "messages",
            retry_after: wait_for(now, oldest),
        });
    }
    Ok(())
}

/// Opens a report. A player has one open report per category: a second one about the same thing
/// is added to it as a message, so the organizers never see duplicates.
pub async fn open(
    pool: &SqlitePool,
    now: i64,
    user_id: i64,
    new: NewReport,
) -> Result<Opened, ApiError> {
    if let Some(event_id) = new.event_id {
        let found: Option<i64> = sqlx::query_scalar("SELECT id FROM event WHERE id = ?")
            .bind(event_id)
            .fetch_optional(pool)
            .await?;
        if found.is_none() {
            return Err(ApiError::BadRequest("that event does not exist".into()));
        }
    }
    if let Some(challenge_id) = new.challenge_id {
        let found: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM challenge WHERE id = ? AND (?2 IS NULL OR event_id = ?2)",
        )
        .bind(challenge_id)
        .bind(new.event_id)
        .fetch_optional(pool)
        .await?;
        if found.is_none() {
            return Err(ApiError::BadRequest("that challenge does not exist".into()));
        }
    }
    let context = context_of(pool, user_id).await?;
    let mut tx = crate::db::begin_write(pool).await?;
    let open: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM ticket WHERE user_id = ? AND category = ? AND state != 'resolved' ORDER BY id DESC LIMIT 1",
    )
    .bind(user_id)
    .bind(new.category)
    .fetch_optional(&mut *tx)
    .await?;
    hourly_messages(&mut tx, now, user_id).await?;
    if let Some(id) = open {
        add_player_message_in(&mut tx, now, user_id, id, &new.body).await?;
        tx.commit().await?;
        return Ok(Opened { id, existing: true });
    }
    let (count, oldest): (i64, Option<i64>) = sqlx::query_as(
        "SELECT COUNT(*), MIN(created_at) FROM ticket WHERE user_id = ? AND created_at > ?",
    )
    .bind(user_id)
    .bind(now - 3600)
    .fetch_one(&mut *tx)
    .await?;
    if count >= NEW_PER_HOUR {
        return Err(ApiError::TooMany {
            what: "reports",
            retry_after: wait_for(now, oldest),
        });
    }
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO ticket (user_id, event_id, challenge_id, category, subject, context, created_at, updated_at, last_player_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?7) RETURNING id",
    )
    .bind(user_id)
    .bind(new.event_id)
    .bind(new.challenge_id)
    .bind(new.category)
    .bind(&new.subject)
    .bind(&context)
    .bind(now)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO ticket_message (ticket_id, author_id, kind, internal, body, created_at) VALUES (?, ?, 'player', 0, ?, ?)",
    )
    .bind(id)
    .bind(user_id)
    .bind(&new.body)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Opened {
        id,
        existing: false,
    })
}

async fn message_count(tx: &mut sqlx::SqliteConnection, id: i64) -> Result<i64, ApiError> {
    Ok(
        sqlx::query_scalar("SELECT COUNT(*) FROM ticket_message WHERE ticket_id = ?")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?,
    )
}

async fn add_player_message_in(
    tx: &mut sqlx::SqliteConnection,
    now: i64,
    user_id: i64,
    id: i64,
    body: &str,
) -> Result<(), ApiError> {
    if message_count(tx, id).await? >= MESSAGES_PER_REPORT {
        return Err(ApiError::Conflict(
            "this report is full: open a new one if there is more to say".into(),
        ));
    }
    sqlx::query(
        "INSERT INTO ticket_message (ticket_id, author_id, kind, internal, body, created_at) VALUES (?, ?, 'player', 0, ?, ?)",
    )
    .bind(id)
    .bind(user_id)
    .bind(body)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE ticket SET state = 'open', last_player_at = ?1, updated_at = ?1 WHERE id = ?2",
    )
    .bind(now)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// The player writes in one of their own reports. Returns the report so the caller can tell its owner.
pub async fn player_message(
    pool: &SqlitePool,
    now: i64,
    user_id: i64,
    id: i64,
    body: &str,
) -> Result<Row, ApiError> {
    let mut tx = crate::db::begin_write(pool).await?;
    let row: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ROW} FROM ticket WHERE id = ? AND user_id = ?"
    )))
    .bind(id)
    .bind(user_id)
    .fetch_one(&mut *tx)
    .await?;
    if row.state == "resolved" {
        return Err(ApiError::Conflict(
            "this report is resolved: reopen it to write again".into(),
        ));
    }
    hourly_messages(&mut tx, now, user_id).await?;
    add_player_message_in(&mut tx, now, user_id, id, body).await?;
    tx.commit().await?;
    by_id(pool, id).await
}

/// Staff write in a report: a reply the player reads, or an internal note they never see.
pub async fn staff_message(
    pool: &SqlitePool,
    now: i64,
    staff_id: Option<i64>,
    id: i64,
    body: &str,
    internal: bool,
) -> Result<Row, ApiError> {
    let mut tx = crate::db::begin_write(pool).await?;
    let row: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ROW} FROM ticket WHERE id = ?"
    )))
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if row.state == "resolved" {
        return Err(ApiError::Conflict(
            "this report is resolved: reopen it first".into(),
        ));
    }
    if message_count(&mut tx, id).await? >= MESSAGES_PER_REPORT {
        return Err(ApiError::Conflict("this report is full".into()));
    }
    sqlx::query(
        "INSERT INTO ticket_message (ticket_id, author_id, kind, internal, body, created_at) VALUES (?, ?, 'staff', ?, ?, ?)",
    )
    .bind(id)
    .bind(staff_id)
    .bind(internal)
    .bind(body)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    if internal {
        sqlx::query("UPDATE ticket SET updated_at = ? WHERE id = ?")
            .bind(now)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    } else {
        sqlx::query(
            "UPDATE ticket SET state = 'answered', last_staff_at = ?1, updated_at = ?1 WHERE id = ?2",
        )
        .bind(now)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    by_id(pool, id).await
}

/// A line the platform writes into the thread. Staff only unless `internal` is false.
async fn system_line(
    tx: &mut sqlx::SqliteConnection,
    now: i64,
    id: i64,
    who: Option<i64>,
    internal: bool,
    body: &str,
) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO ticket_message (ticket_id, author_id, kind, internal, body, created_at) VALUES (?, ?, 'system', ?, ?, ?)",
    )
    .bind(id)
    .bind(who)
    .bind(internal)
    .bind(body)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn name_of(pool: &SqlitePool, user_id: i64) -> String {
    sqlx::query_scalar::<_, String>(
        "SELECT CASE WHEN display_name != '' THEN display_name ELSE username END FROM user WHERE id = ?",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .unwrap_or_default()
}

/// Takes a report. Atomic: of two staff members pressing at once, one wins and the other is told
/// who has it. A report that has waited on its owner past `STALE_AFTER` can be taken over.
pub async fn take(pool: &SqlitePool, now: i64, staff_id: i64, id: i64) -> Result<Row, ApiError> {
    let mut tx = crate::db::begin_write(pool).await?;
    let done = sqlx::query(
        "UPDATE ticket SET assignee_id = ?1, claimed_at = ?2, updated_at = ?2 WHERE id = ?3 AND state != 'resolved' AND (assignee_id IS NULL OR assignee_id = ?1 OR (state = 'open' AND MAX(COALESCE(claimed_at, 0), last_player_at) <= ?4))",
    )
    .bind(staff_id)
    .bind(now)
    .bind(id)
    .bind(now - STALE_AFTER)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if done == 0 {
        let row: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {ROW} FROM ticket WHERE id = ?"
        )))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        tx.rollback().await?;
        return Err(match (row.state.as_str(), row.assignee_id) {
            ("resolved", _) => ApiError::Conflict("this report is already resolved".into()),
            (_, Some(owner)) => {
                ApiError::Conflict(format!("already taken by {}", name_of(pool, owner).await))
            }
            _ => ApiError::Conflict("this report could not be taken".into()),
        });
    }
    system_line(&mut tx, now, id, Some(staff_id), true, "took this report").await?;
    tx.commit().await?;
    by_id(pool, id).await
}

/// Forwards a report to the admins. Whoever holds it, or anyone if nobody does, may; it is released,
/// marked waiting again, and from then on only an admin can act on it.
pub async fn escalate(
    pool: &SqlitePool,
    now: i64,
    staff_id: Option<i64>,
    id: i64,
    note: &str,
) -> Result<Row, ApiError> {
    let mut tx = crate::db::begin_write(pool).await?;
    let done = sqlx::query(
        "UPDATE ticket SET escalated_at = ?1, escalated_by = ?2, state = 'open', assignee_id = NULL, claimed_at = NULL, updated_at = ?1 WHERE id = ?3 AND state != 'resolved' AND escalated_at IS NULL AND (assignee_id IS NULL OR assignee_id = ?2)",
    )
    .bind(now)
    .bind(staff_id)
    .bind(id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if done == 0 {
        tx.rollback().await?;
        let row = by_id(pool, id).await?;
        return Err(if row.state == "resolved" {
            ApiError::Conflict("this report is already resolved".into())
        } else if row.escalated_at.is_some() {
            ApiError::Conflict("this report is already with the admins".into())
        } else {
            ApiError::Conflict("someone else has this report".into())
        });
    }
    let line = if note.is_empty() {
        "forwarded this report to the admins".to_owned()
    } else {
        format!("forwarded this report to the admins: {note}")
    };
    system_line(&mut tx, now, id, staff_id, true, &line).await?;
    tx.commit().await?;
    by_id(pool, id).await
}

/// Lets go of a report. The owner may; so may anyone when `force` (an organizer).
pub async fn release(
    pool: &SqlitePool,
    now: i64,
    staff_id: i64,
    id: i64,
    force: bool,
) -> Result<Row, ApiError> {
    let mut tx = crate::db::begin_write(pool).await?;
    let done = sqlx::query(
        "UPDATE ticket SET assignee_id = NULL, claimed_at = NULL, updated_at = ?1 WHERE id = ?2 AND assignee_id IS NOT NULL AND (assignee_id = ?3 OR ?4)",
    )
    .bind(now)
    .bind(id)
    .bind(staff_id)
    .bind(force)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if done == 0 {
        tx.rollback().await?;
        let row = by_id(pool, id).await?;
        return Err(match row.assignee_id {
            None => ApiError::Conflict("nobody has this report".into()),
            Some(_) => {
                ApiError::Denied("only the person who took this report can release it".into())
            }
        });
    }
    system_line(
        &mut tx,
        now,
        id,
        Some(staff_id),
        true,
        "released this report",
    )
    .await?;
    tx.commit().await?;
    by_id(pool, id).await
}

/// Hands a report to `to`. The owner may, anyone may for an unassigned report, and an organizer
/// (`force`) may always.
pub async fn assign(
    pool: &SqlitePool,
    now: i64,
    staff_id: i64,
    id: i64,
    to: i64,
    force: bool,
) -> Result<Row, ApiError> {
    let mut tx = crate::db::begin_write(pool).await?;
    let done = sqlx::query(
        "UPDATE ticket SET assignee_id = ?1, claimed_at = ?2, updated_at = ?2 WHERE id = ?3 AND state != 'resolved' AND (assignee_id IS NULL OR assignee_id = ?4 OR ?5)",
    )
    .bind(to)
    .bind(now)
    .bind(id)
    .bind(staff_id)
    .bind(force)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if done == 0 {
        tx.rollback().await?;
        let row = by_id(pool, id).await?;
        return Err(if row.state == "resolved" {
            ApiError::Conflict("this report is already resolved".into())
        } else {
            ApiError::Denied("only the person who took this report can hand it over".into())
        });
    }
    let line = format!("handed this report to {}", name_of(pool, to).await);
    system_line(&mut tx, now, id, Some(staff_id), true, &line).await?;
    tx.commit().await?;
    by_id(pool, id).await
}

/// Who finishes a report. A staff member without an account (the organizer's password session)
/// is still staff: `Staff(None)`.
#[derive(Debug, Clone, Copy)]
pub enum Resolver {
    Player,
    Staff(Option<i64>),
}

/// Finishes a report. A staff note stays staff only; the player is told in the thread.
pub async fn resolve(
    pool: &SqlitePool,
    now: i64,
    id: i64,
    by: Resolver,
    note: &str,
) -> Result<Row, ApiError> {
    let who = match by {
        Resolver::Player => None,
        Resolver::Staff(id) => id,
    };
    let mut tx = crate::db::begin_write(pool).await?;
    let done = sqlx::query(
        "UPDATE ticket SET state = 'resolved', resolved_at = ?1, resolved_by = ?2, updated_at = ?1 WHERE id = ?3 AND state != 'resolved'",
    )
    .bind(now)
    .bind(who)
    .bind(id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if done == 0 {
        return Err(ApiError::Conflict("this report is already resolved".into()));
    }
    // The player reads this line: it is how a resolved report shows as unread.
    let line = match by {
        Resolver::Player => "The player marked this report as resolved.",
        Resolver::Staff(_) => "An organizer marked this report as resolved.",
    };
    system_line(&mut tx, now, id, who, false, line).await?;
    if !note.is_empty() {
        system_line(&mut tx, now, id, who, true, &format!("note: {note}")).await?;
    }
    tx.commit().await?;
    by_id(pool, id).await
}

/// Opens a resolved report again. The player may for `REOPEN_WINDOW` after it was resolved;
/// staff (`player` is none) at any time.
pub async fn reopen(
    pool: &SqlitePool,
    now: i64,
    id: i64,
    player: Option<i64>,
    staff_id: Option<i64>,
) -> Result<Row, ApiError> {
    let mut tx = crate::db::begin_write(pool).await?;
    let done = sqlx::query(
        "UPDATE ticket SET state = 'open', resolved_at = NULL, resolved_by = NULL, last_player_at = ?1, updated_at = ?1 WHERE id = ?2 AND state = 'resolved' AND (?3 IS NULL OR (user_id = ?3 AND resolved_at >= ?4))",
    )
    .bind(now)
    .bind(id)
    .bind(player)
    .bind(now - REOPEN_WINDOW)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if done == 0 {
        tx.rollback().await?;
        let row = match player {
            Some(user) => of_player(pool, user, id).await?,
            None => by_id(pool, id).await?,
        };
        return Err(if row.state != "resolved" {
            ApiError::Conflict("this report is not resolved".into())
        } else {
            ApiError::Conflict(
                "this report was resolved more than two days ago: open a new one".into(),
            )
        });
    }
    system_line(&mut tx, now, id, staff_id, true, "reopened this report").await?;
    tx.commit().await?;
    by_id(pool, id).await
}

/// One message as it is shown. The author's name is only given to staff.
#[derive(Debug, Clone, FromRow, Serialize)]
pub struct MessageOut {
    pub id: i64,
    pub kind: String,
    pub internal: bool,
    pub body: String,
    pub created_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
}

/// The thread. A player never gets an internal note, and never gets a staff member's name.
pub async fn thread(
    pool: &SqlitePool,
    id: i64,
    for_staff: bool,
) -> Result<Vec<MessageOut>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT m.id, m.kind, m.internal, m.body, m.created_at, CASE WHEN ?2 THEN CASE WHEN u.display_name != '' THEN u.display_name ELSE u.username END END AS author FROM ticket_message m LEFT JOIN user u ON u.id = m.author_id WHERE m.ticket_id = ?1 AND (?2 OR m.internal = 0) ORDER BY m.id LIMIT 500",
    )
    .bind(id)
    .bind(for_staff)
    .fetch_all(pool)
    .await?)
}

/// The player has read up to the newest message written for them.
pub async fn mark_seen(pool: &SqlitePool, user_id: i64, id: i64) -> Result<(), ApiError> {
    sqlx::query(
        "UPDATE ticket SET player_seen = COALESCE((SELECT MAX(m.id) FROM ticket_message m WHERE m.ticket_id = ticket.id AND m.kind != 'player' AND m.internal = 0), 0) WHERE id = ? AND user_id = ?",
    )
    .bind(id)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(())
}

const UNREAD: &str = "EXISTS (SELECT 1 FROM ticket_message m WHERE m.ticket_id = r.id AND m.kind != 'player' AND m.internal = 0 AND m.id > r.player_seen)";

pub async fn unread_count(pool: &SqlitePool, user_id: i64) -> Result<i64, ApiError> {
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) FROM ticket r WHERE r.user_id = ? AND {UNREAD}"
    )))
    .bind(user_id)
    .fetch_one(pool)
    .await?)
}

/// A report as the player sees it in a list.
#[derive(Debug, Clone, FromRow, Serialize)]
pub struct PlayerListed {
    pub id: i64,
    pub category: String,
    pub subject: String,
    pub state: String,
    pub event_name: Option<String>,
    pub challenge_title: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub resolved_at: Option<i64>,
    pub unread: bool,
}

/// One of the player's own reports, as it is listed.
pub async fn player_one(
    pool: &SqlitePool,
    user_id: i64,
    id: i64,
) -> Result<PlayerListed, ApiError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT r.id, r.category, r.subject, r.state, e.name AS event_name, c.title AS challenge_title, r.created_at, r.updated_at, r.resolved_at, {UNREAD} AS unread FROM ticket r LEFT JOIN event e ON e.id = r.event_id LEFT JOIN challenge c ON c.id = r.challenge_id WHERE r.id = ?1 AND r.user_id = ?2"
    )))
    .bind(id)
    .bind(user_id)
    .fetch_one(pool)
    .await?)
}

pub struct Page<T> {
    pub items: Vec<T>,
    pub total: i64,
}

pub async fn player_list(
    pool: &SqlitePool,
    user_id: i64,
    history: bool,
    limit: i64,
    offset: i64,
) -> Result<Page<PlayerListed>, ApiError> {
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ticket WHERE user_id = ? AND ((state = 'resolved') = ?)",
    )
    .bind(user_id)
    .bind(history)
    .fetch_one(pool)
    .await?;
    let items = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT r.id, r.category, r.subject, r.state, e.name AS event_name, c.title AS challenge_title, r.created_at, r.updated_at, r.resolved_at, {UNREAD} AS unread FROM ticket r LEFT JOIN event e ON e.id = r.event_id LEFT JOIN challenge c ON c.id = r.challenge_id WHERE r.user_id = ?1 AND ((r.state = 'resolved') = ?2) ORDER BY r.updated_at DESC, r.id DESC LIMIT ?3 OFFSET ?4"
    )))
    .bind(user_id)
    .bind(history)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await?;
    Ok(Page { items, total })
}

/// A report as staff see it in the inbox.
#[derive(Debug, Clone, FromRow, Serialize)]
pub struct StaffListed {
    pub id: i64,
    pub user_id: i64,
    pub username: String,
    pub display_name: String,
    pub category: String,
    pub subject: String,
    pub state: String,
    pub event_id: Option<i64>,
    pub event_name: Option<String>,
    pub challenge_id: Option<i64>,
    pub challenge_title: Option<String>,
    pub assignee_id: Option<i64>,
    pub assignee_name: Option<String>,
    pub claimed_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_player_at: i64,
    pub resolved_at: Option<i64>,
    pub context: String,
    /// When a referee or monitor forwarded it to the admins, and who: only an admin may act on it then.
    pub escalated_at: Option<i64>,
    pub escalated_by_name: Option<String>,
    /// True when the owner has not answered for `STALE_AFTER`: anyone may take it.
    #[sqlx(default)]
    pub stale: bool,
}

#[derive(Debug, Default)]
pub struct Filter {
    pub view: View,
    pub event_id: Option<i64>,
    pub challenge_id: Option<i64>,
    pub category: Option<String>,
    pub q: Option<String>,
    pub me: i64,
    /// An admin also sees forwarded reports among the unassigned ones: they are theirs.
    pub admin: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Mine,
    Unassigned,
    #[default]
    All,
    Escalated,
    History,
}

impl View {
    pub fn parse(raw: Option<&str>) -> Result<View, ApiError> {
        match raw {
            None | Some("all") => Ok(View::All),
            Some("mine") => Ok(View::Mine),
            Some("unassigned") => Ok(View::Unassigned),
            Some("history") => Ok(View::History),
            Some("escalated") => Ok(View::Escalated),
            Some(_) => Err(ApiError::BadRequest(
                "view is mine, unassigned, all, escalated or history".into(),
            )),
        }
    }
}

fn like(term: &str) -> String {
    format!(
        "%{}%",
        term.replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    )
}

/// Reports for the inbox. Active ones come longest waiting first; history by when it was resolved.
pub async fn staff_list(
    pool: &SqlitePool,
    now: i64,
    filter: &Filter,
    limit: i64,
    offset: i64,
) -> Result<Page<StaffListed>, ApiError> {
    // A fixed fragment, with every value bound.
    const WHERE: &str = "((?1 = 'history' AND r.state = 'resolved') OR (?1 != 'history' AND r.state != 'resolved' AND (?1 = 'all' OR (?1 = 'escalated' AND r.escalated_at IS NOT NULL) OR (?1 = 'mine' AND r.assignee_id = ?2) OR (?1 = 'unassigned' AND r.assignee_id IS NULL AND (r.escalated_at IS NULL OR ?7))))) AND (?3 IS NULL OR r.event_id = ?3) AND (?4 IS NULL OR r.challenge_id = ?4) AND (?5 IS NULL OR r.category = ?5) AND (?6 IS NULL OR r.subject LIKE ?6 ESCAPE '\\' OR u.username LIKE ?6 ESCAPE '\\' OR u.display_name LIKE ?6 ESCAPE '\\')";
    let view = match filter.view {
        View::Mine => "mine",
        View::Unassigned => "unassigned",
        View::All => "all",
        View::Escalated => "escalated",
        View::History => "history",
    };
    let term = filter.q.as_deref().map(like);
    let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) FROM ticket r JOIN user u ON u.id = r.user_id WHERE {WHERE}"
    )))
    .bind(view)
    .bind(filter.me)
    .bind(filter.event_id)
    .bind(filter.challenge_id)
    .bind(filter.category.as_deref())
    .bind(term.as_deref())
    .bind(filter.admin)
    .fetch_one(pool)
    .await?;
    let mut items: Vec<StaffListed> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT r.id, r.user_id, u.username, u.display_name, r.category, r.subject, r.state, r.event_id, e.name AS event_name, r.challenge_id, c.title AS challenge_title, r.assignee_id, CASE WHEN a.display_name != '' THEN a.display_name ELSE a.username END AS assignee_name, r.claimed_at, r.created_at, r.updated_at, r.last_player_at, r.resolved_at, r.context, r.escalated_at, CASE WHEN x.display_name != '' THEN x.display_name ELSE x.username END AS escalated_by_name FROM ticket r JOIN user u ON u.id = r.user_id LEFT JOIN user a ON a.id = r.assignee_id LEFT JOIN user x ON x.id = r.escalated_by LEFT JOIN event e ON e.id = r.event_id LEFT JOIN challenge c ON c.id = r.challenge_id WHERE {WHERE} ORDER BY CASE WHEN ?1 = 'history' THEN 0 WHEN r.state = 'open' THEN 0 ELSE 1 END, CASE WHEN ?1 = 'history' THEN -COALESCE(r.resolved_at, 0) ELSE r.last_player_at END, r.id LIMIT ?8 OFFSET ?9"
    )))
    .bind(view)
    .bind(filter.me)
    .bind(filter.event_id)
    .bind(filter.challenge_id)
    .bind(filter.category.as_deref())
    .bind(term.as_deref())
    .bind(filter.admin)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await?;
    for item in &mut items {
        item.stale = item.assignee_id.is_some()
            && item.state == "open"
            && now - item.claimed_at.unwrap_or(0).max(item.last_player_at) >= STALE_AFTER;
    }
    Ok(Page { items, total })
}

pub async fn staff_one(pool: &SqlitePool, now: i64, id: i64) -> Result<StaffListed, ApiError> {
    let mut items: Vec<StaffListed> = sqlx::query_as(
        "SELECT r.id, r.user_id, u.username, u.display_name, r.category, r.subject, r.state, r.event_id, e.name AS event_name, r.challenge_id, c.title AS challenge_title, r.assignee_id, CASE WHEN a.display_name != '' THEN a.display_name ELSE a.username END AS assignee_name, r.claimed_at, r.created_at, r.updated_at, r.last_player_at, r.resolved_at, r.context, r.escalated_at, CASE WHEN x.display_name != '' THEN x.display_name ELSE x.username END AS escalated_by_name FROM ticket r JOIN user u ON u.id = r.user_id LEFT JOIN user a ON a.id = r.assignee_id LEFT JOIN user x ON x.id = r.escalated_by LEFT JOIN event e ON e.id = r.event_id LEFT JOIN challenge c ON c.id = r.challenge_id WHERE r.id = ?",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;
    let mut item = items.pop().ok_or(ApiError::NotFound)?;
    item.stale = item.assignee_id.is_some()
        && item.state == "open"
        && now - item.claimed_at.unwrap_or(0).max(item.last_player_at) >= STALE_AFTER;
    Ok(item)
}

#[derive(Debug, Serialize)]
pub struct Summary {
    pub waiting: i64,
    pub unassigned: i64,
    pub mine: i64,
    pub active: i64,
    /// Forwarded to the admins and not resolved.
    pub escalated: i64,
}

/// What the viewer has to do: a report forwarded to the admins is not waiting for anyone else.
pub async fn summary(pool: &SqlitePool, staff_id: i64, admin: bool) -> Result<Summary, ApiError> {
    let (waiting, unassigned, mine, active, escalated): (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT COALESCE(SUM(state = 'open' AND (escalated_at IS NULL OR ?2)), 0), COALESCE(SUM(assignee_id IS NULL AND (escalated_at IS NULL OR ?2)), 0), COALESCE(SUM(assignee_id = ?1), 0), COUNT(*), COALESCE(SUM(escalated_at IS NOT NULL), 0) FROM ticket WHERE state != 'resolved'",
    )
    .bind(staff_id)
    .bind(admin)
    .fetch_one(pool)
    .await?;
    Ok(Summary {
        waiting,
        unassigned,
        mine,
        active,
        escalated,
    })
}

/// Active reports that share a category and a challenge: one problem, many players.
#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Group {
    pub category: String,
    pub event_id: Option<i64>,
    pub event_name: Option<String>,
    pub challenge_id: Option<i64>,
    pub challenge_title: Option<String>,
    pub count: i64,
}

pub const GROUP_MIN: i64 = 3;

pub async fn groups(pool: &SqlitePool) -> Result<Vec<Group>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT r.category, r.event_id, e.name AS event_name, r.challenge_id, c.title AS challenge_title, COUNT(*) AS count FROM ticket r LEFT JOIN event e ON e.id = r.event_id LEFT JOIN challenge c ON c.id = r.challenge_id WHERE r.state != 'resolved' GROUP BY r.category, r.event_id, r.challenge_id HAVING COUNT(*) >= ? ORDER BY COUNT(*) DESC LIMIT 20",
    )
    .bind(GROUP_MIN)
    .fetch_all(pool)
    .await?)
}

/// The report's context as a JSON value.
pub fn context_value(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or_else(|_| json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_trimmed_and_checked() {
        assert_eq!(
            clean("  hello \r\nworld ", 20, "x", true).unwrap(),
            "hello \nworld"
        );
        assert!(clean("   ", 20, "x", true).is_err());
        assert!(clean(&"a".repeat(21), 20, "x", true).is_err());
        assert!(clean("a\nb", 20, "x", false).is_err());
        assert!(clean("a\u{0}b", 20, "x", true).is_err());
        assert!(clean("a\u{1b}[31mb", 20, "x", true).is_err());
        assert!(clean("admin\u{202e}txt.exe", 40, "x", true).is_err());
        assert!(clean("zero\u{200b}width", 40, "x", true).is_err());
        assert!(clean("café 日本", 20, "x", true).is_ok());
    }

    #[test]
    fn categories_are_a_fixed_list() {
        assert_eq!(category("vpn").unwrap(), "vpn");
        assert!(category("VPN; DROP TABLE report").is_err());
        assert!(category("").is_err());
    }

    #[test]
    fn views_parse_only_known_names() {
        assert_eq!(View::parse(None).unwrap(), View::All);
        assert_eq!(View::parse(Some("history")).unwrap(), View::History);
        assert!(View::parse(Some("everything")).is_err());
    }

    #[test]
    fn the_wait_is_at_least_a_second() {
        assert_eq!(wait_for(1000, Some(1000)), 3600);
        assert_eq!(wait_for(10_000, Some(1000)), 1);
    }
}
