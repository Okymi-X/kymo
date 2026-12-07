//! Storage of challenge instance runs. Rules live in kymo-instances.

use kymo_instances::{InstanceRecord, InstanceState};
use sqlx::{FromRow, SqlitePool};

use crate::error::ApiError;
use crate::jeopardy_store::Scorer;

#[derive(Debug, Clone, FromRow)]
pub struct InstanceRow {
    pub id: i64,
    pub event_id: i64,
    pub challenge_id: i64,
    pub scorer_kind: String,
    pub scorer_id: i64,
    pub user_id: i64,
    pub handle: Option<String>,
    pub host_port: Option<i64>,
    pub lab_ip: Option<String>,
    /// Players are given just the address, with every port open on it.
    pub machine: bool,
    pub failure: Option<String>,
    /// The lab host it runs on; none is this machine's own runtime.
    pub lab_host_id: Option<i64>,
    /// The name the platform built for it before asking for it to be started.
    pub name: Option<String>,
    /// The address players connect to, as it was when the run started.
    pub public_host: Option<String>,
    /// Further published services (JSON), for a machine that offers several.
    pub extra_ports: Option<String>,
    /// How long this run may take to answer; empty means the usual minute.
    pub ready_secs: Option<i64>,
    /// What the lab host reported for the run (machine, Verifier), as JSON.
    pub endpoints: Option<String>,
    /// The lab address allocated for the run's Verifier.
    pub verifier_ip: Option<String>,
    pub state: String,
    pub started_at: i64,
    pub expires_at: i64,
    pub stopped_at: Option<i64>,
}

/// Whose a run is: one participant's own, or the one instance of a challenge that every
/// participant of a shared event uses on one lab host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Participant(Scorer),
    /// Stored as scorer kind `shared` with the event's id, so nothing that looks a participant's
    /// runs up (budget, concurrency, the header) ever counts it.
    Shared {
        event_id: i64,
    },
}

impl Owner {
    pub const SHARED: &'static str = "shared";

    pub fn kind(self) -> &'static str {
        match self {
            Owner::Participant(s) => s.kind(),
            Owner::Shared { .. } => Self::SHARED,
        }
    }

    pub fn id(self) -> i64 {
        match self {
            Owner::Participant(s) => s.id(),
            Owner::Shared { event_id } => event_id,
        }
    }
}

impl InstanceRow {
    pub fn is_shared(&self) -> bool {
        self.scorer_kind == Owner::SHARED
    }

    pub fn record(&self) -> Result<InstanceRecord, ApiError> {
        Ok(InstanceRecord {
            state: InstanceState::parse(&self.state).ok_or(ApiError::Internal)?,
            started_at: self.started_at,
            expires_at: self.expires_at,
        })
    }
}

/// The participant's newest run on a challenge, whatever its state.
pub async fn latest(
    pool: &SqlitePool,
    challenge_id: i64,
    scorer: Scorer,
) -> Result<Option<InstanceRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT * FROM instance WHERE challenge_id = ? AND scorer_kind = ? AND scorer_id = ? ORDER BY id DESC LIMIT 1",
    )
    .bind(challenge_id)
    .bind(scorer.kind())
    .bind(scorer.id())
    .fetch_optional(pool)
    .await?)
}

/// Runs that count against the start budget: everything except failed starts.
pub async fn starts_used(
    pool: &SqlitePool,
    challenge_id: i64,
    scorer: Scorer,
) -> Result<u32, ApiError> {
    let n: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM instance WHERE challenge_id = ? AND scorer_kind = ? AND scorer_id = ? AND state <> 'failed'",
    )
    .bind(challenge_id)
    .bind(scorer.kind())
    .bind(scorer.id())
    .fetch_one(pool)
    .await?;
    Ok(u32::try_from(n).unwrap_or(u32::MAX))
}

/// Live runs of this participant in the event on challenges other than `challenge_id`.
/// Runs past their deadline do not count, even before the reaper has stopped them.
pub async fn live_elsewhere(
    pool: &SqlitePool,
    event_id: i64,
    challenge_id: i64,
    scorer: Scorer,
    now: i64,
) -> Result<u32, ApiError> {
    let n: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM instance WHERE event_id = ? AND challenge_id <> ? AND scorer_kind = ? AND scorer_id = ? AND state IN ('starting', 'running') AND expires_at > ?",
    )
    .bind(event_id)
    .bind(challenge_id)
    .bind(scorer.kind())
    .bind(scorer.id())
    .bind(now)
    .fetch_one(pool)
    .await?;
    Ok(u32::try_from(n).unwrap_or(u32::MAX))
}

pub struct NewRun<'a> {
    pub event_id: i64,
    pub challenge_id: i64,
    pub owner: Owner,
    pub user_id: i64,
    pub started_at: i64,
    pub expires_at: i64,
    pub state: &'a str,
    /// The address inside the player's lab, for VPN mode events.
    pub lab_ip: Option<&'a str>,
    pub lab_host_id: Option<i64>,
    pub name: &'a str,
    pub public_host: &'a str,
    /// The address allocated for the run's Verifier, for a Responder.
    pub verifier_ip: Option<&'a str>,
}

pub async fn insert(pool: &SqlitePool, run: &NewRun<'_>) -> Result<i64, ApiError> {
    let done = sqlx::query(
        "INSERT INTO instance (event_id, challenge_id, scorer_kind, scorer_id, user_id, state, started_at, expires_at, lab_ip, lab_host_id, name, public_host, verifier_ip) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(run.event_id)
    .bind(run.challenge_id)
    .bind(run.owner.kind())
    .bind(run.owner.id())
    .bind(run.user_id)
    .bind(run.state)
    .bind(run.started_at)
    .bind(run.expires_at)
    .bind(run.lab_ip)
    .bind(run.lab_host_id)
    .bind(run.name)
    .bind(run.public_host)
    .bind(run.verifier_ip)
    .execute(pool)
    .await?;
    Ok(done.last_insert_rowid())
}

/// The live shared instances of a challenge on one lab host (none is this server), oldest
/// first, with how many participants use each.
pub async fn live_shared(
    pool: &SqlitePool,
    event_id: i64,
    challenge_id: i64,
    lab_host_id: Option<i64>,
) -> Result<Vec<(InstanceRow, i64)>, ApiError> {
    let rows: Vec<InstanceRow> = sqlx::query_as(
        "SELECT * FROM instance WHERE event_id = ? AND challenge_id = ? AND scorer_kind = 'shared' AND lab_host_id IS ? AND state IN ('starting', 'running') ORDER BY id",
    )
    .bind(event_id)
    .bind(challenge_id)
    .bind(lab_host_id)
    .fetch_all(pool)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let users = users_of(pool, row.id).await?;
        out.push((row, users));
    }
    Ok(out)
}

pub async fn users_of(pool: &SqlitePool, instance_id: i64) -> Result<i64, ApiError> {
    Ok(
        sqlx::query_scalar("SELECT COUNT(*) FROM instance_user WHERE instance_id = ?")
            .bind(instance_id)
            .fetch_one(pool)
            .await?,
    )
}

/// The live shared instance of a challenge this participant is attached to, if any.
pub async fn joined_shared(
    pool: &SqlitePool,
    challenge_id: i64,
    scorer: Scorer,
) -> Result<Option<InstanceRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT i.* FROM instance i JOIN instance_user u ON u.instance_id = i.id WHERE i.challenge_id = ? AND u.scorer_kind = ? AND u.scorer_id = ? AND i.state IN ('starting', 'running') ORDER BY i.id DESC LIMIT 1",
    )
    .bind(challenge_id)
    .bind(scorer.kind())
    .bind(scorer.id())
    .fetch_optional(pool)
    .await?)
}

/// Attaches a participant to a shared instance.
pub async fn join(
    pool: &SqlitePool,
    instance_id: i64,
    scorer: Scorer,
    now: i64,
) -> Result<(), ApiError> {
    sqlx::query("INSERT OR IGNORE INTO instance_user (instance_id, scorer_kind, scorer_id, joined_at) VALUES (?, ?, ?, ?)")
        .bind(instance_id)
        .bind(scorer.kind())
        .bind(scorer.id())
        .bind(now)
        .execute(pool)
        .await?;
    Ok(())
}

/// Detaches a participant. Returns how many still use the instance.
pub async fn leave(pool: &SqlitePool, instance_id: i64, scorer: Scorer) -> Result<i64, ApiError> {
    sqlx::query(
        "DELETE FROM instance_user WHERE instance_id = ? AND scorer_kind = ? AND scorer_id = ?",
    )
    .bind(instance_id)
    .bind(scorer.kind())
    .bind(scorer.id())
    .execute(pool)
    .await?;
    users_of(pool, instance_id).await
}

/// The shared instances running in an event that this participant is attached to.
pub async fn live_shared_of(
    pool: &SqlitePool,
    event_id: i64,
    scorer: Scorer,
) -> Result<Vec<ListRow>, ApiError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {LIST_COLUMNS} FROM instance i JOIN challenge c ON c.id = i.challenge_id JOIN instance_user u ON u.instance_id = i.id WHERE i.event_id = ? AND i.scorer_kind = 'shared' AND u.scorer_kind = ? AND u.scorer_id = ? AND i.state IN ('starting', 'running') ORDER BY i.id DESC",
    )))
    .bind(event_id)
    .bind(scorer.kind())
    .bind(scorer.id())
    .fetch_all(pool)
    .await?)
}

/// Gives a live run more time. Never shortens it.
pub async fn extend(pool: &SqlitePool, id: i64, expires_at: i64) -> Result<(), ApiError> {
    sqlx::query("UPDATE instance SET expires_at = MAX(expires_at, ?) WHERE id = ? AND state IN ('starting', 'running')")
        .bind(expires_at)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// The container exists: remember its handle and port. The run stays `starting` until the
/// service answers.
pub async fn mark_started(
    pool: &SqlitePool,
    id: i64,
    started: &kymo_instances::Started,
) -> Result<(), ApiError> {
    let extra = if started.extra_ports.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&started.extra_ports).map_err(|_| ApiError::Internal)?)
    };
    sqlx::query("UPDATE instance SET handle = ?, host_port = ?, extra_ports = ?, ready_secs = ?, machine = ? WHERE id = ?")
        .bind(&started.handle)
        .bind(i64::from(started.host_port))
        .bind(extra)
        .bind(started.ready_secs.map(i64::from))
        .bind(started.machine)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// The service answers: only now does the player get an address.
pub async fn mark_ready(pool: &SqlitePool, id: i64) -> Result<(), ApiError> {
    sqlx::query("UPDATE instance SET state = 'running' WHERE id = ? AND state = 'starting'")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Ends a run as failed and says why.
pub async fn mark_failed(
    pool: &SqlitePool,
    id: i64,
    now: i64,
    reason: &str,
) -> Result<(), ApiError> {
    let done = sqlx::query("UPDATE instance SET state = 'failed', stopped_at = ?, failure = ? WHERE id = ? AND state IN ('starting', 'running')")
        .bind(now)
        .bind(reason)
        .bind(id)
        .execute(pool)
        .await?;
    if done.rows_affected() > 0 {
        // Said in the audit trail, so the monitor and the SIEM see why a player's run never came up.
        let _ = crate::monitor_store::audit(
            pool,
            now,
            None,
            "instance_failed",
            "instance",
            id,
            &format!("reason={reason}"),
        )
        .await;
    }
    Ok(())
}

/// Ends a run: `state` is stopped, expired or failed.
pub async fn mark_ended(
    pool: &SqlitePool,
    id: i64,
    state: InstanceState,
    now: i64,
) -> Result<(), ApiError> {
    sqlx::query("UPDATE instance SET state = ?, stopped_at = ? WHERE id = ?")
        .bind(state.as_str())
        .bind(now)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn by_id(pool: &SqlitePool, id: i64) -> Result<InstanceRow, ApiError> {
    Ok(sqlx::query_as("SELECT * FROM instance WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await?)
}

/// Every run of one challenge that is starting or running, for every player and team.
pub async fn live_of_challenge(
    pool: &SqlitePool,
    challenge_id: i64,
) -> Result<Vec<InstanceRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT * FROM instance WHERE challenge_id = ? AND state IN ('starting', 'running') ORDER BY id",
    )
    .bind(challenge_id)
    .fetch_all(pool)
    .await?)
}

pub async fn live(pool: &SqlitePool) -> Result<Vec<InstanceRow>, ApiError> {
    Ok(
        sqlx::query_as("SELECT * FROM instance WHERE state IN ('starting', 'running')")
            .fetch_all(pool)
            .await?,
    )
}

/// Live runs on one place: a lab host, or this server when `None`.
pub async fn live_on(
    pool: &SqlitePool,
    lab_host_id: Option<i64>,
) -> Result<Vec<InstanceRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT * FROM instance WHERE state IN ('starting', 'running') AND lab_host_id IS ?",
    )
    .bind(lab_host_id)
    .fetch_all(pool)
    .await?)
}

pub async fn list_for_event(
    pool: &SqlitePool,
    event_id: i64,
) -> Result<Vec<InstanceRow>, ApiError> {
    Ok(
        sqlx::query_as("SELECT * FROM instance WHERE event_id = ? ORDER BY id DESC LIMIT 500")
            .bind(event_id)
            .fetch_all(pool)
            .await?,
    )
}

/// What an organizer can narrow the instances of an event by.
#[derive(Debug, Default, Clone)]
pub struct Search {
    /// Only runs the platform still counts as live (starting or running), expired or not.
    pub live_only: bool,
    /// Runs that were going at some point of [from, to] (unix seconds). Either end may be open.
    pub from: Option<i64>,
    pub to: Option<i64>,
    /// Part of a player or team name, a challenge title, or a run number.
    pub text: Option<String>,
    /// Only runs that read as this state: starting, running, expired, stopped or failed.
    pub state: Option<String>,
    /// The time now (unix seconds): what "expired" is measured against.
    pub now: i64,
    pub limit: i64,
    /// Rows to skip, for the next page.
    pub offset: i64,
}

/// A run with the names the admin list shows, read in the same query as the run itself.
#[derive(Debug, Clone, FromRow)]
pub struct AdminRun {
    #[sqlx(flatten)]
    pub row: InstanceRow,
    pub username: Option<String>,
    pub team_name: Option<String>,
    pub challenge_title: Option<String>,
}

/// What a search found: one page of runs, how many match in all, and how many of those the
/// platform still counts as live (what "stop all active" would stop).
pub struct Found {
    pub rows: Vec<AdminRun>,
    pub total: i64,
    pub live: i64,
}

/// The runs of an event that match a search, newest first, one page at a time. `total` is how
/// many match before the page is cut.
pub async fn search_for_event(
    pool: &SqlitePool,
    event_id: i64,
    search: &Search,
) -> Result<Found, ApiError> {
    // ?7 is the time now and ?8 a state to show: "expired" is a live run past its time, which the
    // row itself does not say yet.
    const FILTER: &str = "FROM instance i \
        JOIN challenge c ON c.id = i.challenge_id \
        LEFT JOIN user u ON u.id = i.user_id \
        LEFT JOIN player_team t ON i.scorer_kind = 'team' AND t.id = i.scorer_id \
        WHERE i.event_id = ?1 \
          AND (?2 = 0 OR i.state IN ('starting', 'running')) \
          AND (?3 IS NULL OR i.stopped_at IS NULL OR i.stopped_at >= ?3) \
          AND (?4 IS NULL OR i.started_at <= ?4) \
          AND (?5 IS NULL OR u.username LIKE ?5 ESCAPE '\\' OR t.name LIKE ?5 ESCAPE '\\' \
               OR c.title LIKE ?5 ESCAPE '\\' OR CAST(i.id AS TEXT) = ?6) \
          AND (?8 IS NULL \
               OR (?8 = 'expired' AND ((i.state IN ('starting', 'running') AND i.expires_at <= ?7) \
                                       OR i.state = 'expired')) \
               OR (?8 IN ('starting', 'running') AND i.state = ?8 AND i.expires_at > ?7) \
               OR (?8 NOT IN ('expired', 'starting', 'running') AND i.state = ?8))";
    let text = search
        .text
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty());
    let like = text.map(|t| {
        let escaped = t
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        format!("%{escaped}%")
    });
    let exact = text.map(|t| t.trim_start_matches('#').to_string());
    let shown = search
        .state
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let limit = search.limit.clamp(1, 2000);
    let rows = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT i.*, u.username AS username, t.name AS team_name, c.title AS challenge_title \
         {FILTER} ORDER BY i.id DESC LIMIT ?9 OFFSET ?10"
    )))
    .bind(event_id)
    .bind(i64::from(search.live_only))
    .bind(search.from)
    .bind(search.to)
    .bind(like.clone())
    .bind(exact.clone())
    .bind(search.now)
    .bind(shown.clone())
    .bind(limit)
    .bind(search.offset.max(0))
    .fetch_all(pool)
    .await?;
    let count = format!("SELECT COUNT(*) {FILTER}");
    let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(count.clone()))
        .bind(event_id)
        .bind(i64::from(search.live_only))
        .bind(search.from)
        .bind(search.to)
        .bind(like.clone())
        .bind(exact.clone())
        .bind(search.now)
        .bind(shown)
        .fetch_one(pool)
        .await?;
    // The live ones among the matches, whatever state the list is narrowed to.
    let live: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(count))
        .bind(event_id)
        .bind(1_i64)
        .bind(search.from)
        .bind(search.to)
        .bind(like)
        .bind(exact)
        .bind(search.now)
        .bind(None::<String>)
        .fetch_one(pool)
        .await?;
    Ok(Found { rows, total, live })
}

/// A player's live instances in one event, with the challenge each belongs to.
#[derive(Debug, Clone, FromRow)]
pub struct ListRow {
    pub id: i64,
    pub challenge_id: i64,
    pub title: String,
    pub state: String,
    pub lab_ip: Option<String>,
    pub machine: bool,
    pub public_host: Option<String>,
    pub extra_ports: Option<String>,
    pub host_port: Option<i64>,
    pub started_at: i64,
    pub expires_at: i64,
    pub lab_host_id: Option<i64>,
    /// The event's shared instance of the challenge, not the participant's own.
    pub shared: bool,
}

const LIST_COLUMNS: &str = "i.id, i.challenge_id, c.title, i.state, i.lab_ip, i.machine, i.public_host, i.extra_ports, i.host_port, i.started_at, i.expires_at, i.lab_host_id, i.scorer_kind = 'shared' AS shared";

pub async fn live_of(
    pool: &SqlitePool,
    event_id: i64,
    scorer: Scorer,
) -> Result<Vec<ListRow>, ApiError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {LIST_COLUMNS} FROM instance i JOIN challenge c ON c.id = i.challenge_id WHERE i.event_id = ? AND i.scorer_kind = ? AND i.scorer_id = ? AND i.state IN ('starting', 'running') ORDER BY i.id DESC",
    )))
    .bind(event_id)
    .bind(scorer.kind())
    .bind(scorer.id())
    .fetch_all(pool)
    .await?)
}

/// The one run a player has going in any event, alone or through their team: the latest that is
/// starting or running and has not passed its time.
pub async fn live_of_user(
    pool: &SqlitePool,
    user_id: i64,
    now: i64,
) -> Result<Option<(i64, i64, String, String, String, i64)>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT i.id, i.challenge_id, c.title, i.state, e.slug, i.expires_at FROM instance i JOIN challenge c ON c.id = i.challenge_id JOIN event e ON e.id = i.event_id WHERE i.state IN ('starting', 'running') AND i.expires_at > ? AND ((i.scorer_kind = 'user' AND i.scorer_id = ?) OR (i.scorer_kind = 'team' AND i.scorer_id IN (SELECT team_id FROM player_team_member WHERE user_id = ?))) ORDER BY i.id DESC LIMIT 1",
    )
    .bind(now)
    .bind(user_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await?)
}

/// The extra services of a run, as stored.
pub fn extra_services(json: Option<&str>) -> Vec<kymo_instances::ExtraPort> {
    json.and_then(|j| serde_json::from_str(j).ok())
        .unwrap_or_default()
}

/// Remembers the endpoints the lab host reported for a run.
pub async fn set_endpoints(
    pool: &SqlitePool,
    id: i64,
    endpoints: &[kymo_instances::Endpoint],
) -> Result<(), ApiError> {
    if endpoints.is_empty() {
        return Ok(());
    }
    let json = serde_json::to_string(endpoints).map_err(|_| ApiError::Internal)?;
    sqlx::query("UPDATE instance SET endpoints = ? WHERE id = ?")
        .bind(json)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}
