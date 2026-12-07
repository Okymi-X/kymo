use std::str::FromStr;

use kymo_core::{
    EventKind, EventSchedule, EventState, Mode, RegistrationPolicy, TeamRules, can_register_under,
    effective_state,
};
use serde::Serialize;
use sqlx::{FromRow, Sqlite, SqliteConnection, SqlitePool, Transaction};

use crate::error::ApiError;

const EARLIEST: i64 = 946_684_800;
const LATEST: i64 = 4_102_444_800;
const MAX_TEAM_SIZE: i64 = 50;
pub const MAX_NAME: usize = 80;
pub const MAX_DESCRIPTION: usize = 2000;

#[derive(Debug, Clone, FromRow)]
pub struct EventRow {
    pub id: i64,
    pub kind: String,
    pub mode: String,
    pub name: String,
    pub slug: String,
    pub state: String,
    pub registration_opens: Option<i64>,
    pub registration_closes: Option<i64>,
    pub starts_at: Option<i64>,
    pub ends_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub scoreboard_public: bool,
    pub description: String,
    pub team_min: i64,
    pub team_max: i64,
    pub allow_invites: bool,
    pub roster_locked: bool,
    /// When registration stops: `at_start`, `at_time` or `manual`.
    pub registration_policy: String,
    /// The organizer's own switch: true ends registration under every policy.
    pub registration_closed: bool,
    /// When the event actually went live, which can be before `starts_at`.
    pub started_at: Option<i64>,
    /// `published` (a host port per instance) or `vpn` (a private lab reached through OpenVPN).
    pub network_mode: String,
    /// The lab host that runs this event's instances; none means this machine's own runtime.
    pub lab_host_id: Option<i64>,
    /// Starts plus restarts a participant gets on a challenge here, until its own override
    /// applies. The same default for a Jeopardy event or a tournament.
    pub max_starts: i64,
    pub created_at: i64,
    /// How participants are spread over the event's lab hosts: `single`, `load_balance` or
    /// `fill_first`.
    pub placement: String,
    /// For `fill_first`: how full a host gets before the next one takes players.
    pub fill_threshold_pct: i64,
    /// `dedicated` or `shared`.
    pub instance_mode: String,
    /// Whether participants may move to another host of the event themselves.
    pub host_switching: bool,
    /// Instances a player who has started nothing yet is expected to run, for placement.
    pub expected_instances_per_player: i64,
    /// Stop a participant's instance once they have finished its challenge.
    pub stop_on_solve: bool,
}

impl EventRow {
    /// True when the event spreads its participants over several lab hosts.
    pub fn pooled(&self) -> bool {
        self.placement != "single"
    }

    pub fn schedule(&self) -> EventSchedule {
        EventSchedule {
            registration_opens: self.registration_opens,
            registration_closes: self.registration_closes,
            starts: self.starts_at,
            ends: self.ends_at,
        }
    }

    pub fn stored_state(&self) -> Result<EventState, ApiError> {
        EventState::from_str(&self.state).map_err(|_| ApiError::Internal)
    }

    pub fn effective_state(&self, now: i64) -> Result<EventState, ApiError> {
        Ok(effective_state(self.stored_state()?, &self.schedule(), now))
    }

    pub fn policy(&self) -> RegistrationPolicy {
        RegistrationPolicy::parse(&self.registration_policy).unwrap_or_default()
    }

    /// Whether registration is open right now, or why not: the one rule the API and the pages share.
    pub fn registration(&self, now: i64) -> Result<(), kymo_core::Denied> {
        can_register_under(
            self.stored_state().unwrap_or(EventState::Draft),
            &self.schedule(),
            self.policy(),
            self.registration_closed,
            now,
        )
    }

    pub fn mode(&self) -> Result<Mode, ApiError> {
        Mode::from_str(&self.mode).map_err(|_| ApiError::Internal)
    }

    /// Roster rules with the mode applied: a solo event always has size one and no invites.
    pub fn team_rules(&self) -> Result<TeamRules, ApiError> {
        let configured = TeamRules {
            min_size: u32::try_from(self.team_min).unwrap_or(1),
            max_size: u32::try_from(self.team_max).unwrap_or(1),
            allow_invites: self.allow_invites,
            roster_locked_after_start: self.roster_locked,
        };
        Ok(TeamRules::for_mode(self.mode()?, configured))
    }
}

/// An event as the API shows it.
#[derive(Debug, Serialize)]
pub struct EventOut {
    pub id: i64,
    pub kind: String,
    pub mode: String,
    pub name: String,
    pub slug: String,
    pub state: String,
    pub effective_state: EventState,
    pub registration_opens: Option<i64>,
    pub registration_closes: Option<i64>,
    pub starts_at: Option<i64>,
    pub ends_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub scoreboard_public: bool,
    pub description: String,
    pub team_min: i64,
    pub team_max: i64,
    pub allow_invites: bool,
    pub roster_locked: bool,
    pub registration_policy: String,
    pub registration_closed: bool,
    /// True when registration accepts players right now, by the same rule the join button uses.
    pub registration_open: bool,
    /// Why registration is not open, in plain words, or none while it is.
    pub registration_note: Option<String>,
    pub started_at: Option<i64>,
    /// True when an organizer started the event before its scheduled start.
    pub started_early: bool,
    pub network_mode: String,
    pub lab_host_id: Option<i64>,
    pub max_starts: i64,
    pub created_at: i64,
    pub placement: String,
    pub fill_threshold_pct: i64,
    pub instance_mode: String,
    pub host_switching: bool,
    pub expected_instances_per_player: i64,
    pub stop_on_solve: bool,
}

impl EventOut {
    pub fn new(row: EventRow, now: i64) -> Result<Self, ApiError> {
        let effective_state = row.effective_state(now)?;
        let ended_at = row.ended_at.or_else(|| {
            (matches!(effective_state, EventState::Ended | EventState::Archived))
                .then_some(row.ends_at)
                .flatten()
                .filter(|ends_at| *ends_at <= now)
        });
        let registration = row.registration(now);
        let started_early =
            matches!((row.started_at, row.starts_at), (Some(at), Some(planned)) if at < planned);
        Ok(EventOut {
            registration_open: registration.is_ok(),
            registration_note: registration.err().map(|d| d.message().to_owned()),
            started_early,
            registration_policy: row.registration_policy,
            registration_closed: row.registration_closed,
            started_at: row.started_at,
            effective_state,
            id: row.id,
            kind: row.kind,
            mode: row.mode,
            name: row.name,
            slug: row.slug,
            state: row.state,
            registration_opens: row.registration_opens,
            registration_closes: row.registration_closes,
            starts_at: row.starts_at,
            ends_at: row.ends_at,
            ended_at,
            scoreboard_public: row.scoreboard_public,
            description: row.description,
            team_min: row.team_min,
            team_max: row.team_max,
            allow_invites: row.allow_invites,
            roster_locked: row.roster_locked,
            network_mode: row.network_mode,
            lab_host_id: row.lab_host_id,
            max_starts: row.max_starts,
            created_at: row.created_at,
            placement: row.placement,
            fill_threshold_pct: row.fill_threshold_pct,
            instance_mode: row.instance_mode,
            host_switching: row.host_switching,
            expected_instances_per_player: row.expected_instances_per_player,
            stop_on_solve: row.stop_on_solve,
        })
    }
}

/// The editable part of an event, validated before it is written.
#[derive(Debug, Clone)]
pub struct EventFields {
    pub kind: EventKind,
    pub mode: Mode,
    pub name: String,
    pub description: String,
    pub registration_opens: Option<i64>,
    pub registration_closes: Option<i64>,
    pub starts_at: Option<i64>,
    pub ends_at: Option<i64>,
    pub scoreboard_public: bool,
    pub team_min: i64,
    pub team_max: i64,
    pub allow_invites: bool,
    pub roster_locked: bool,
    pub registration_policy: RegistrationPolicy,
}

impl EventFields {
    pub fn validate(&self) -> Result<(), ApiError> {
        let bad = |m: &str| Err(ApiError::BadRequest(m.into()));
        for t in [
            self.registration_opens,
            self.registration_closes,
            self.starts_at,
            self.ends_at,
        ]
        .into_iter()
        .flatten()
        {
            if !(EARLIEST..=LATEST).contains(&t) {
                return bad("times are unix seconds between 2000 and 2100");
            }
        }
        if let (Some(a), Some(b)) = (self.registration_opens, self.registration_closes)
            && a >= b
        {
            return bad("registration must open before it closes");
        }
        if let (Some(a), Some(b)) = (self.starts_at, self.ends_at)
            && a >= b
        {
            return bad("the event must start before it ends");
        }
        if let (Some(opens), Some(starts)) = (self.registration_opens, self.starts_at)
            && opens >= starts
        {
            return bad("registration must open before the event starts");
        }
        if let (Some(closes), Some(ends)) = (self.registration_closes, self.ends_at)
            && closes > ends
        {
            return bad("registration cannot close after the event ends");
        }
        if self.registration_policy == RegistrationPolicy::AtTime
            && self.registration_closes.is_none()
        {
            return bad("set a closing time, or choose another registration policy");
        }
        if !(1..=MAX_TEAM_SIZE).contains(&self.team_min)
            || !(1..=MAX_TEAM_SIZE).contains(&self.team_max)
            || self.team_min > self.team_max
        {
            return bad("team sizes are 1 to 50 and the minimum cannot exceed the maximum");
        }
        if let Some(found) = crate::text::first_hidden(&self.description, &['\n']) {
            return Err(crate::text::hidden_error("the description", &found));
        }
        if self.description.chars().count() > MAX_DESCRIPTION {
            return bad("the description is at most 2000 characters");
        }
        Ok(())
    }
}

impl From<&EventRow> for EventFields {
    fn from(row: &EventRow) -> Self {
        EventFields {
            kind: EventKind::from_str(&row.kind).unwrap_or(EventKind::Tournament),
            mode: Mode::from_str(&row.mode).unwrap_or(Mode::Team),
            name: row.name.clone(),
            description: row.description.clone(),
            registration_opens: row.registration_opens,
            registration_closes: row.registration_closes,
            starts_at: row.starts_at,
            ends_at: row.ends_at,
            scoreboard_public: row.scoreboard_public,
            team_min: row.team_min,
            team_max: row.team_max,
            allow_invites: row.allow_invites,
            roster_locked: row.roster_locked,
            registration_policy: row.policy(),
        }
    }
}

/// Picks `base`, `base-2`, `base-3`... until the slug is free.
async fn free_slug(conn: &mut SqliteConnection, base: &str) -> Result<String, ApiError> {
    let mut candidate = base.to_owned();
    let mut n = 2;
    loop {
        let taken: Option<i64> = sqlx::query_scalar("SELECT id FROM event WHERE slug = ?")
            .bind(&candidate)
            .fetch_optional(&mut *conn)
            .await?;
        if taken.is_none() {
            return Ok(candidate);
        }
        candidate = format!("{base}-{n}");
        n += 1;
    }
}

pub async fn insert(
    tx: &mut Transaction<'_, Sqlite>,
    fields: &EventFields,
    slug_base: &str,
    now: i64,
) -> Result<i64, ApiError> {
    let slug = free_slug(tx, slug_base).await?;
    let done = sqlx::query(
        "INSERT INTO event (kind, mode, name, slug, registration_opens, registration_closes, starts_at, ends_at, scoreboard_public, description, team_min, team_max, allow_invites, roster_locked, registration_policy, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(fields.kind.as_str())
    .bind(fields.mode.as_str())
    .bind(&fields.name)
    .bind(&slug)
    .bind(fields.registration_opens)
    .bind(fields.registration_closes)
    .bind(fields.starts_at)
    .bind(fields.ends_at)
    .bind(fields.scoreboard_public)
    .bind(&fields.description)
    .bind(fields.team_min)
    .bind(fields.team_max)
    .bind(fields.allow_invites)
    .bind(fields.roster_locked)
    .bind(fields.registration_policy.as_str())
    .bind(now)
    .execute(&mut **tx)
    .await?;
    Ok(done.last_insert_rowid())
}

/// The event row a new tournament gets: team mode, defaults everywhere else.
pub fn tournament_fields(name: &str) -> EventFields {
    EventFields {
        kind: EventKind::Tournament,
        mode: Mode::Team,
        name: name.to_owned(),
        description: String::new(),
        registration_opens: None,
        registration_closes: None,
        starts_at: None,
        ends_at: None,
        scoreboard_public: false,
        team_min: 1,
        team_max: 4,
        allow_invites: true,
        roster_locked: true,
        registration_policy: RegistrationPolicy::AtStart,
    }
}

pub async fn update(pool: &SqlitePool, id: i64, fields: &EventFields) -> Result<(), ApiError> {
    let done = sqlx::query(
        "UPDATE event SET mode = ?, name = ?, registration_opens = ?, registration_closes = ?, starts_at = ?, ends_at = ?, scoreboard_public = ?, description = ?, team_min = ?, team_max = ?, allow_invites = ?, roster_locked = ?, registration_policy = ? WHERE id = ?",
    )
    .bind(fields.mode.as_str())
    .bind(&fields.name)
    .bind(fields.registration_opens)
    .bind(fields.registration_closes)
    .bind(fields.starts_at)
    .bind(fields.ends_at)
    .bind(fields.scoreboard_public)
    .bind(&fields.description)
    .bind(fields.team_min)
    .bind(fields.team_max)
    .bind(fields.allow_invites)
    .bind(fields.roster_locked)
    .bind(fields.registration_policy.as_str())
    .bind(id)
    .execute(pool)
    .await?;
    if done.rows_affected() == 0 {
        Err(ApiError::NotFound)
    } else {
        Ok(())
    }
}

pub async fn set_state(
    pool: &SqlitePool,
    id: i64,
    state: EventState,
    at: i64,
) -> Result<(), ApiError> {
    sqlx::query(
        "UPDATE event SET state = ?, ended_at = CASE \
         WHEN ? = 'ended' THEN ? \
         WHEN ? IN ('draft', 'registration_open', 'live') THEN NULL \
         ELSE ended_at END, \
         started_at = CASE \
         WHEN ? = 'live' THEN COALESCE(started_at, ?) \
         WHEN ? IN ('draft', 'registration_open') THEN NULL \
         ELSE started_at END WHERE id = ?",
    )
    .bind(state.as_str())
    .bind(state.as_str())
    .bind(at)
    .bind(state.as_str())
    .bind(state.as_str())
    .bind(at)
    .bind(state.as_str())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn by_id(pool: &SqlitePool, id: i64) -> Result<EventRow, ApiError> {
    Ok(sqlx::query_as("SELECT * FROM event WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await?)
}

pub async fn by_slug(pool: &SqlitePool, slug: &str) -> Result<EventRow, ApiError> {
    Ok(sqlx::query_as("SELECT * FROM event WHERE slug = ?")
        .bind(slug)
        .fetch_one(pool)
        .await?)
}

/// `public` hides drafts and archived events.
pub async fn list(pool: &SqlitePool, public: bool) -> Result<Vec<EventRow>, ApiError> {
    let sql = if public {
        "SELECT * FROM event WHERE state NOT IN ('draft', 'archived') ORDER BY id DESC"
    } else {
        "SELECT * FROM event ORDER BY id DESC"
    };
    Ok(sqlx::query_as(sql).fetch_all(pool).await?)
}

/// Whether another event has this name, ignoring case, so two events cannot pass for one.
pub async fn name_taken(
    pool: &SqlitePool,
    name: &str,
    except: Option<i64>,
) -> Result<bool, ApiError> {
    let rows: Vec<(i64, String)> = sqlx::query_as("SELECT id, name FROM event")
        .fetch_all(pool)
        .await?;
    let wanted = name.to_lowercase();
    Ok(rows
        .iter()
        .any(|(id, n)| Some(*id) != except && n.to_lowercase() == wanted))
}

pub async fn delete(pool: &SqlitePool, id: i64) -> Result<(), ApiError> {
    sqlx::query("DELETE FROM event WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn participant_count(pool: &SqlitePool, event_id: i64) -> Result<i64, ApiError> {
    Ok(
        sqlx::query_scalar("SELECT COUNT(*) FROM event_participant WHERE event_id = ?")
            .bind(event_id)
            .fetch_one(pool)
            .await?,
    )
}

#[derive(Debug, Serialize, FromRow)]
pub struct Participant {
    pub id: i64,
    pub user_id: Option<i64>,
    pub team_id: Option<i64>,
    pub name: String,
    pub members: i64,
    pub registered_at: i64,
    /// When an organizer disqualified this participant from the event, if they did.
    pub disqualified_at: Option<i64>,
    pub disqualified_reason: String,
    /// When an organizer locked this participant out of the challenges (rounds), if they did.
    pub locked_at: Option<i64>,
    pub locked_after_round: Option<i64>,
}

pub async fn participants(pool: &SqlitePool, event_id: i64) -> Result<Vec<Participant>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT p.id, p.user_id, p.team_id, COALESCE(u.display_name, t.name) AS name, \
         CASE WHEN p.team_id IS NULL THEN 1 ELSE (SELECT COUNT(*) FROM player_team_member m WHERE m.team_id = p.team_id) END AS members, \
         p.registered_at, p.disqualified_at, p.disqualified_reason, p.locked_at, p.locked_after_round \
         FROM event_participant p LEFT JOIN user u ON u.id = p.user_id LEFT JOIN player_team t ON t.id = p.team_id \
         WHERE p.event_id = ? ORDER BY p.id",
    )
    .bind(event_id)
    .fetch_all(pool)
    .await?)
}

/// One page of an event's participants, oldest registration first, and how many there are in all.
/// `text` narrows the list to names that contain it.
pub async fn participants_page(
    pool: &SqlitePool,
    event_id: i64,
    text: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<(Vec<Participant>, i64), ApiError> {
    const FROM: &str = "FROM event_participant p LEFT JOIN user u ON u.id = p.user_id \
        LEFT JOIN player_team t ON t.id = p.team_id \
        WHERE p.event_id = ?1 \
          AND (?2 IS NULL OR COALESCE(u.display_name, t.name) LIKE ?2 ESCAPE '\\' \
               OR u.username LIKE ?2 ESCAPE '\\')";
    let like = text.map(str::trim).filter(|t| !t.is_empty()).map(|t| {
        let escaped = t
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        format!("%{escaped}%")
    });
    let rows = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT p.id, p.user_id, p.team_id, COALESCE(u.display_name, t.name) AS name, \
         CASE WHEN p.team_id IS NULL THEN 1 ELSE (SELECT COUNT(*) FROM player_team_member m WHERE m.team_id = p.team_id) END AS members, \
         p.registered_at, p.disqualified_at, p.disqualified_reason, p.locked_at, p.locked_after_round \
         {FROM} ORDER BY p.id LIMIT ?3 OFFSET ?4"
    )))
    .bind(event_id)
    .bind(like.clone())
    .bind(limit.clamp(1, 100))
    .bind(offset.max(0))
    .fetch_all(pool)
    .await?;
    let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) {FROM}")))
        .bind(event_id)
        .bind(like)
        .fetch_one(pool)
        .await?;
    Ok((rows, total))
}

/// Events a team is registered in, which bound what its roster may do.
pub async fn of_team(pool: &SqlitePool, team_id: i64) -> Result<Vec<EventRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT e.* FROM event e JOIN event_participant p ON p.event_id = e.id WHERE p.team_id = ?",
    )
    .bind(team_id)
    .fetch_all(pool)
    .await?)
}

pub async fn register(
    pool: &SqlitePool,
    event_id: i64,
    user_id: Option<i64>,
    team_id: Option<i64>,
    now: i64,
) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO event_participant (event_id, user_id, team_id, registered_at) VALUES (?, ?, ?, ?)",
    )
    .bind(event_id)
    .bind(user_id)
    .bind(team_id)
    .bind(now)
    .execute(pool)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(db) if db.is_unique_violation() => {
            ApiError::Conflict("already registered for this event".into())
        }
        _ => e.into(),
    })?;
    Ok(())
}

pub async fn unregister(
    pool: &SqlitePool,
    event_id: i64,
    user_id: Option<i64>,
    team_id: Option<i64>,
) -> Result<(), ApiError> {
    let done = sqlx::query(
        "DELETE FROM event_participant WHERE event_id = ?1 AND (user_id = ?2 OR team_id = ?3)",
    )
    .bind(event_id)
    .bind(user_id)
    .bind(team_id)
    .execute(pool)
    .await?;
    if done.rows_affected() == 0 {
        Err(ApiError::NotFound)
    } else {
        Ok(())
    }
}

/// True when a tournament row points at this event.
pub async fn has_tournament(pool: &SqlitePool, event_id: i64) -> Result<bool, ApiError> {
    let found: Option<i64> = sqlx::query_scalar("SELECT id FROM tournament WHERE event_id = ?")
        .bind(event_id)
        .fetch_optional(pool)
        .await?;
    Ok(found.is_some())
}

pub async fn set_scoreboard_public(
    pool: &SqlitePool,
    id: i64,
    public: bool,
) -> Result<(), ApiError> {
    sqlx::query("UPDATE event SET scoreboard_public = ? WHERE id = ?")
        .bind(public)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub const NETWORK_MODES: [&str; 2] = ["published", "vpn"];

pub async fn set_network_mode(pool: &SqlitePool, id: i64, mode: &str) -> Result<(), ApiError> {
    if !NETWORK_MODES.contains(&mode) {
        return Err(ApiError::BadRequest(
            "network_mode is published or vpn".into(),
        ));
    }
    sqlx::query("UPDATE event SET network_mode = ? WHERE id = ?")
        .bind(mode)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// The default start budget (starts plus restarts) for this event's challenges; a challenge's
/// own `max_starts` overrides it. The same setting for a Jeopardy event or a tournament.
pub async fn set_max_starts(pool: &SqlitePool, id: i64, value: i64) -> Result<(), ApiError> {
    if !(1..=1000).contains(&value) {
        return Err(ApiError::BadRequest("max_starts is 1 to 1000".into()));
    }
    sqlx::query("UPDATE event SET max_starts = ? WHERE id = ?")
        .bind(value)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Picks the lab host that runs an event's instances, or none for this machine.
pub async fn set_lab_host(
    pool: &SqlitePool,
    id: i64,
    lab_host_id: Option<i64>,
) -> Result<(), ApiError> {
    sqlx::query("UPDATE event SET lab_host_id = ? WHERE id = ?")
        .bind(lab_host_id)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// How an event uses its lab hosts, as one validated write.
pub struct LabHosts<'a> {
    pub placement: &'a str,
    pub fill_threshold_pct: i64,
    pub instance_mode: &'a str,
    pub host_switching: bool,
    pub expected_instances_per_player: i64,
    pub stop_on_solve: bool,
    /// In order: `fill_first` fills the first one first. Empty for `single`.
    pub hosts: &'a [i64],
}

pub const PLACEMENTS: [&str; 3] = ["single", "load_balance", "fill_first"];
pub const INSTANCE_MODES: [&str; 2] = ["dedicated", "shared"];

/// Writes the host set and its settings. For an aggregated event the event's own lab host
/// becomes the first of the set, so what reads `lab_host_id` alone (code judging, the readiness
/// list) still finds a host. Assignments to hosts that left the set are dropped.
pub async fn set_lab_hosts(pool: &SqlitePool, id: i64, lab: &LabHosts<'_>) -> Result<(), ApiError> {
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE event SET placement = ?, fill_threshold_pct = ?, instance_mode = ?, host_switching = ?, expected_instances_per_player = ?, stop_on_solve = ? WHERE id = ?")
        .bind(lab.placement)
        .bind(lab.fill_threshold_pct)
        .bind(lab.instance_mode)
        .bind(lab.host_switching)
        .bind(lab.expected_instances_per_player)
        .bind(lab.stop_on_solve)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM event_lab_host WHERE event_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    for (position, host) in lab.hosts.iter().enumerate() {
        sqlx::query(
            "INSERT INTO event_lab_host (event_id, lab_host_id, position) VALUES (?, ?, ?)",
        )
        .bind(id)
        .bind(host)
        .bind(i64::try_from(position).unwrap_or(i64::MAX))
        .execute(&mut *tx)
        .await?;
    }
    if let Some(first) = lab.hosts.first() {
        sqlx::query("UPDATE event SET lab_host_id = ? WHERE id = ?")
            .bind(first)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("DELETE FROM event_host_assignment WHERE event_id = ? AND lab_host_id NOT IN (SELECT lab_host_id FROM event_lab_host WHERE event_id = ?)")
        .bind(id)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// The event's pool of lab hosts, in order.
pub async fn lab_pool(pool: &SqlitePool, id: i64) -> Result<Vec<i64>, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT lab_host_id FROM event_lab_host WHERE event_id = ? ORDER BY position",
    )
    .bind(id)
    .fetch_all(pool)
    .await?)
}

/// Someone who could be added to an event: an account in a solo event, a team in a team event.
#[derive(Debug, Serialize, FromRow)]
pub struct Candidate {
    pub id: i64,
    pub name: String,
    pub detail: String,
}

/// Accounts or teams matching `q` that are not registered yet, at most ten.
pub async fn candidates(
    pool: &SqlitePool,
    event: &EventRow,
    q: &str,
) -> Result<Vec<Candidate>, ApiError> {
    let like = crate::users::like_pattern(q.trim());
    let sql = if event.mode == "solo" {
        "SELECT u.id, COALESCE(NULLIF(u.display_name, ''), u.username) AS name, '@' || u.username AS detail \
         FROM user u WHERE u.banned = 0 AND u.username != 'kymo:organizer' \
         AND u.id NOT IN (SELECT user_id FROM event_participant WHERE event_id = ?1 AND user_id IS NOT NULL) \
         AND (u.username LIKE ?2 ESCAPE '\\' OR u.display_name LIKE ?2 ESCAPE '\\') ORDER BY u.username LIMIT 10"
    } else {
        "SELECT t.id, t.name AS name, (SELECT COUNT(*) FROM player_team_member m WHERE m.team_id = t.id) || ' members' AS detail \
         FROM player_team t \
         WHERE t.id NOT IN (SELECT team_id FROM event_participant WHERE event_id = ?1 AND team_id IS NOT NULL) \
         AND t.name LIKE ?2 ESCAPE '\\' ORDER BY t.name LIMIT 10"
    };
    Ok(sqlx::query_as(sql)
        .bind(event.id)
        .bind(like)
        .fetch_all(pool)
        .await?)
}

/// Removes one registration and returns its name. Everything the participant did stays on
/// record (submissions, solves, matches, audit); only the registration goes, so they leave the
/// current standings and receive nothing new. Live instances are told to expire so the reaper
/// stops them.
pub async fn remove_participant(
    pool: &SqlitePool,
    event_id: i64,
    participant_id: i64,
    now: i64,
) -> Result<Participant, ApiError> {
    let found = participants(pool, event_id)
        .await?
        .into_iter()
        .find(|p| p.id == participant_id)
        .ok_or(ApiError::NotFound)?;
    let (kind, scorer) = match (found.user_id, found.team_id) {
        (Some(user), _) => ("user", user),
        (_, Some(team)) => ("team", team),
        _ => return Err(ApiError::Internal),
    };
    let mut tx = crate::db::begin_write(pool).await?;
    sqlx::query("DELETE FROM event_participant WHERE id = ? AND event_id = ?")
        .bind(participant_id)
        .bind(event_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE instance SET expires_at = ? WHERE event_id = ? AND scorer_kind = ? AND scorer_id = ? AND state IN ('starting', 'running') AND expires_at > ?")
        .bind(now)
        .bind(event_id)
        .bind(kind)
        .bind(scorer)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(found)
}
