//! Storage and validation of Jeopardy categories, challenges, hints and attachments.
//! Rules about scoring and flags live in kymo-jeopardy; this module only checks and stores.

use kymo_jeopardy::dynamic::{self, DEFAULT_RANDOM_LEN, MAX_FLAGS, MAX_WEIGHT};
use kymo_jeopardy::{FlagSpec, Scoring};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{FromRow, SqlitePool};

use crate::error::ApiError;

static INSTANCE_CAPS: std::sync::OnceLock<kymo_instances::ResourceCaps> =
    std::sync::OnceLock::new();

/// The ceilings the platform allows a challenge to ask for. Set once at start-up from the
/// environment; a challenge is checked against them when it is saved.
pub fn set_instance_caps(caps: kymo_instances::ResourceCaps) {
    let _ = INSTANCE_CAPS.set(caps);
}

/// The ceilings in force: the ones set at start-up, else the built-in defaults.
pub fn instance_caps() -> kymo_instances::ResourceCaps {
    INSTANCE_CAPS.get().copied().unwrap_or_default()
}

/// `KYMO_INSTANCE_MAX_MEMORY_MB`: the most memory one instance may ask for. A Windows machine
/// needs more than the 2048 MB default, so the organizer raises it here (and on the lab host with
/// `KYMO_LAB_MAX_MEMORY_MB`, which caps what the lab host itself will run).
pub fn caps_from_env_value(
    memory_mb: Option<&str>,
) -> Result<kymo_instances::ResourceCaps, String> {
    let mut caps = kymo_instances::ResourceCaps::default();
    if let Some(text) = memory_mb.map(str::trim).filter(|t| !t.is_empty()) {
        let mb: u32 = text.parse().map_err(|_| {
            "KYMO_INSTANCE_MAX_MEMORY_MB must be a whole number of megabytes".to_owned()
        })?;
        if !(16..=262_144).contains(&mb) {
            return Err("KYMO_INSTANCE_MAX_MEMORY_MB is 16 to 262144".to_owned());
        }
        caps.max_memory_mb = mb;
    }
    Ok(caps)
}

pub const MAX_ATTACHMENT: usize = 10 * 1024 * 1024;
pub const MAX_TITLE: usize = 120;
pub const MAX_AUTHOR: usize = 80;
const MAX_CHALLENGE_DESCRIPTION: usize = 20_000;
const MAX_HINT: usize = 5_000;
const MAX_POINTS: i64 = 1_000_000;
const MAX_FORMAT: usize = 100;
const MAX_FLAG: usize = 500;
const MAX_INSTANCE_CONFIG: usize = 16 * 1024;
const MAX_FILENAME: usize = 100;
const EARLIEST: i64 = 946_684_800;
const LATEST: i64 = 4_102_444_800;

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct CategoryRow {
    pub id: i64,
    pub event_id: i64,
    pub name: String,
    pub position: i64,
}

/// A stored challenge. Deliberately not `Serialize`: it carries the flag, so every output goes
/// through an explicit struct.
#[derive(Debug, Clone, FromRow)]
pub struct ChallengeRow {
    pub id: i64,
    pub event_id: i64,
    pub category_id: i64,
    pub title: String,
    pub description: String,
    /// Who made it (credited to players); empty when nobody is.
    pub author: String,
    #[sqlx(json)]
    pub scoring: Scoring,
    #[sqlx(json)]
    pub flag: FlagSpec,
    pub flag_prefix: String,
    pub flag_suffix: String,
    pub case_sensitive: bool,
    pub max_attempts: Option<i64>,
    /// Starts plus restarts a player gets on this challenge's instance; none follows the event's default.
    pub max_starts: Option<i64>,
    pub state: String,
    pub release_at: Option<i64>,
    pub retire_at: Option<i64>,
    pub position: i64,
    pub requires_instance: bool,
    pub instance_config: Option<String>,
    /// `flag` (also instance backed) or `dfir` (question items, tournament events only).
    pub kind: String,
    pub created_at: i64,
    /// `static` (the flag above) or `dynamic` (generated for every run, see `challenge_flag`).
    pub flag_mode: String,
    /// More than one flag: the flags are rows of `challenge_flag`.
    pub multi_flag: bool,
    /// A Responder: players fix the machine and a Verifier releases the flag.
    pub responder: bool,
    /// Where this challenge's instances run when it is not the event's lab host; none follows the event.
    pub lab_host_id: Option<i64>,
    /// The challenge a participant must solve before this one opens for them.
    pub requires_challenge_id: Option<i64>,
    /// A tag the lab host must have to run it (`vm`, `windows` ...).
    pub requires_tag: Option<String>,
    /// A shared event may share its instance. Off by default.
    pub shareable: bool,
    /// Participants on one shared instance before another one starts; none is no limit.
    pub max_users_per_instance: Option<i64>,
}

impl ChallengeRow {
    /// The flags come from `challenge_flag` and the instance runs, not from the `flag` column.
    pub fn uses_flag_set(&self) -> bool {
        self.flag_mode == "dynamic" || self.multi_flag
    }

    /// The lab host this challenge's instances run on: its own choice, else the event's.
    pub fn host(&self, event_host: Option<i64>) -> Option<i64> {
        self.lab_host_id.or(event_host)
    }

    /// Release and retire times for `kymo_core::can_submit`. A retired challenge is closed
    /// regardless of its schedule.
    pub fn window(&self) -> kymo_core::window::ChallengeWindow {
        let retire = if self.state == "retired" {
            Some(i64::MIN)
        } else {
            self.retire_at
        };
        (self.release_at, retire)
    }

    pub fn format(&self) -> kymo_jeopardy::FlagFormat {
        kymo_jeopardy::FlagFormat::new(self.flag_prefix.clone(), self.flag_suffix.clone())
    }

    pub fn attempt_cap(&self) -> kymo_jeopardy::AttemptCap {
        kymo_jeopardy::AttemptCap {
            max: self.max_attempts.and_then(|m| u32::try_from(m).ok()),
        }
    }

    /// This challenge's own start budget override, if an organizer set one.
    pub fn max_starts_override(&self) -> Option<u32> {
        self.max_starts.and_then(|m| u32::try_from(m).ok())
    }
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct HintRow {
    pub id: i64,
    pub challenge_id: i64,
    pub content: String,
    pub cost: i64,
    pub position: i64,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct AttachmentMeta {
    pub id: i64,
    pub challenge_id: i64,
    pub name: String,
    pub mime: String,
    pub size: i64,
    pub sha256: String,
    /// A text file whose `{{flag}}` tokens each downloader gets filled in.
    pub template: bool,
}

/// The editable part of a challenge, validated before it is written.
#[derive(Debug, Clone)]
pub struct ChallengeFields {
    pub category_id: i64,
    pub title: String,
    pub description: String,
    pub author: String,
    pub scoring: Scoring,
    pub flag: FlagSpec,
    pub flag_prefix: String,
    pub flag_suffix: String,
    pub case_sensitive: bool,
    pub max_attempts: Option<i64>,
    pub max_starts: Option<i64>,
    pub release_at: Option<i64>,
    pub retire_at: Option<i64>,
    pub position: i64,
    pub requires_instance: bool,
    pub instance_config: Option<Value>,
    pub kind: String,
    /// The parent challenge, solved before this one opens. None: open from its release.
    pub requires_challenge_id: Option<i64>,
}

impl From<&ChallengeRow> for ChallengeFields {
    fn from(row: &ChallengeRow) -> Self {
        ChallengeFields {
            category_id: row.category_id,
            title: row.title.clone(),
            description: row.description.clone(),
            author: row.author.clone(),
            scoring: row.scoring,
            flag: row.flag.clone(),
            flag_prefix: row.flag_prefix.clone(),
            flag_suffix: row.flag_suffix.clone(),
            case_sensitive: row.case_sensitive,
            max_attempts: row.max_attempts,
            max_starts: row.max_starts,
            release_at: row.release_at,
            retire_at: row.retire_at,
            position: row.position,
            requires_instance: row.requires_instance,
            instance_config: row
                .instance_config
                .as_deref()
                .and_then(|raw| serde_json::from_str(raw).ok()),
            kind: row.kind.clone(),
            requires_challenge_id: row.requires_challenge_id,
        }
    }
}

fn bad(message: &str) -> ApiError {
    ApiError::BadRequest(message.into())
}

/// Checks a release and retire pair.
pub fn check_schedule(release: Option<i64>, retire: Option<i64>) -> Result<(), ApiError> {
    for t in [release, retire].into_iter().flatten() {
        if !(EARLIEST..=LATEST).contains(&t) {
            return Err(bad("times are unix seconds between 2000 and 2100"));
        }
    }
    if let (Some(a), Some(b)) = (release, retire)
        && a >= b
    {
        return Err(bad("a challenge must be released before it is retired"));
    }
    Ok(())
}

impl ChallengeFields {
    pub fn validate(&self) -> Result<(), ApiError> {
        use crate::text::{first_hidden, hidden_error};
        if let Some(found) = first_hidden(&self.title, &[]) {
            return Err(hidden_error("the title", &found));
        }
        if self.title.trim().is_empty() || self.title.chars().count() > MAX_TITLE {
            return Err(bad("the title is 1 to 120 characters"));
        }
        if let Some(found) = first_hidden(&self.description, &['\n', '\t']) {
            return Err(hidden_error("the description", &found));
        }
        if self.description.chars().count() > MAX_CHALLENGE_DESCRIPTION {
            return Err(bad("the description is at most 20000 characters"));
        }
        if let Some(found) = first_hidden(&self.author, &[]) {
            return Err(hidden_error("the author", &found));
        }
        if self.author.chars().count() > MAX_AUTHOR {
            return Err(bad("the author is at most 80 characters"));
        }
        self.scoring
            .validate()
            .map_err(|e| ApiError::BadRequest(e.to_string()))?;
        let too_big = match self.scoring {
            Scoring::Static { points } => points > MAX_POINTS,
            Scoring::Dynamic { initial, .. } => initial > MAX_POINTS,
        };
        if too_big {
            return Err(bad("points are at most 1000000"));
        }
        self.flag
            .validate()
            .map_err(|e| ApiError::BadRequest(e.to_string()))?;
        let text = match &self.flag {
            FlagSpec::Static { value } => value,
            FlagSpec::Regex { pattern } => pattern,
            FlagSpec::PerTeam { expected } => expected,
        };
        if text.trim().is_empty() || text.chars().count() > MAX_FLAG {
            return Err(bad("the flag is 1 to 500 characters"));
        }
        // A flag nobody can type: an invisible character pasted from a document, or spaces
        // around it that the answer box trims away.
        if let FlagSpec::Static { value } = &self.flag {
            if let Some(found) = crate::text::first_hidden(value, &[]) {
                return Err(crate::text::hidden_error("the flag", &found));
            }
            if value.trim() != value {
                return Err(bad("remove the spaces before or after the flag"));
            }
        }
        for part in [&self.flag_prefix, &self.flag_suffix] {
            if let Some(found) = crate::text::first_hidden(part, &[]) {
                return Err(crate::text::hidden_error(
                    "the flag prefix or suffix",
                    &found,
                ));
            }
            if part.chars().count() > MAX_FORMAT {
                return Err(bad("the flag prefix and suffix are at most 100 characters"));
            }
        }
        // Only a flag challenge's own flag is compared; coding, DFIR and several-flag challenges
        // store a placeholder that never is (several flags are checked one by one).
        if let FlagSpec::Static { value } | FlagSpec::PerTeam { expected: value } = &self.flag
            && self.kind == "flag"
            && value != ROWS_PLACEHOLDER
            && !fits_format(
                value,
                &self.flag_prefix,
                &self.flag_suffix,
                self.case_sensitive,
            )
        {
            return Err(bad(
                "the flag must fit the accepted prefix and suffix, or nobody can submit it",
            ));
        }
        if self
            .max_attempts
            .is_some_and(|m| !(1..=10_000).contains(&m))
        {
            return Err(bad("max_attempts is 1 to 10000, or null for unlimited"));
        }
        if self.max_starts.is_some_and(|m| !(1..=1000).contains(&m)) {
            return Err(bad(
                "max_starts is 1 to 1000, or null to use the event's default",
            ));
        }
        check_schedule(self.release_at, self.retire_at)?;
        if self
            .instance_config
            .as_ref()
            .is_some_and(|v| !v.is_object() || v.to_string().len() > MAX_INSTANCE_CONFIG)
        {
            return Err(bad("instance_config is a JSON object under 16 KB"));
        }
        if self.requires_instance {
            let config = self
                .instance_config
                .clone()
                .ok_or_else(|| bad("an instance challenge needs an instance_config"))?;
            let spec: kymo_instances::InstanceSpec = serde_json::from_value(config)
                .map_err(|_| bad("instance_config needs image, port, cpu_millis, memory_mb, pids and ttl_secs"))?;
            spec.validate(&instance_caps())
                .map_err(|e| bad(&e.to_string()))?;
        }
        Ok(())
    }
}

fn to_json<T: Serialize>(value: &T) -> Result<String, ApiError> {
    serde_json::to_string(value).map_err(|_| ApiError::Internal)
}

// Categories

pub async fn categories(pool: &SqlitePool, event_id: i64) -> Result<Vec<CategoryRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT id, event_id, name, position FROM category WHERE event_id = ? ORDER BY position, id",
    )
    .bind(event_id)
    .fetch_all(pool)
    .await?)
}

pub async fn category_by_id(pool: &SqlitePool, id: i64) -> Result<CategoryRow, ApiError> {
    Ok(
        sqlx::query_as("SELECT id, event_id, name, position FROM category WHERE id = ?")
            .bind(id)
            .fetch_one(pool)
            .await?,
    )
}

fn category_conflict(err: sqlx::Error) -> ApiError {
    match &err {
        sqlx::Error::Database(db) if db.is_unique_violation() => {
            ApiError::Conflict("this event already has a category with that name".into())
        }
        _ => err.into(),
    }
}

/// Whether another category of the event has this name, ignoring case: the board shows them in
/// capitals, so "web" and "WEB" would look like one category.
pub async fn category_name_taken(
    pool: &SqlitePool,
    event_id: i64,
    name: &str,
    except: Option<i64>,
) -> Result<bool, ApiError> {
    let rows: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, name FROM category WHERE event_id = ?")
            .bind(event_id)
            .fetch_all(pool)
            .await?;
    let wanted = name.to_lowercase();
    Ok(rows
        .iter()
        .any(|(id, n)| Some(*id) != except && n.to_lowercase() == wanted))
}

pub async fn category_insert(
    pool: &SqlitePool,
    event_id: i64,
    name: &str,
    position: i64,
) -> Result<i64, ApiError> {
    let done = sqlx::query("INSERT INTO category (event_id, name, position) VALUES (?, ?, ?)")
        .bind(event_id)
        .bind(name)
        .bind(position)
        .execute(pool)
        .await
        .map_err(category_conflict)?;
    Ok(done.last_insert_rowid())
}

pub async fn category_update(
    pool: &SqlitePool,
    id: i64,
    name: &str,
    position: i64,
) -> Result<(), ApiError> {
    sqlx::query("UPDATE category SET name = ?, position = ? WHERE id = ?")
        .bind(name)
        .bind(position)
        .bind(id)
        .execute(pool)
        .await
        .map_err(category_conflict)?;
    Ok(())
}

pub async fn category_delete(pool: &SqlitePool, id: i64) -> Result<(), ApiError> {
    let used: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM challenge WHERE category_id = ?")
        .bind(id)
        .fetch_one(pool)
        .await?;
    if used > 0 {
        return Err(ApiError::Conflict(
            "move or delete the challenges of this category first".into(),
        ));
    }
    sqlx::query("DELETE FROM category WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

// Challenges

/// A coding challenge is stored with kind `flag` (the column only allows `flag` and `dfir`, and a
/// table's CHECK cannot be changed in place) and told apart by its `challenge_code` row, which is
/// created with it. Every read goes through here, so the rest of the code just sees `code`.
pub async fn challenge_by_id(pool: &SqlitePool, id: i64) -> Result<ChallengeRow, ApiError> {
    let mut row: ChallengeRow = sqlx::query_as("SELECT * FROM challenge WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await?;
    let coding: Option<i64> =
        sqlx::query_scalar("SELECT challenge_id FROM challenge_code WHERE challenge_id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    if coding.is_some() {
        row.kind = "code".into();
    }
    Ok(row)
}

pub async fn challenges(pool: &SqlitePool, event_id: i64) -> Result<Vec<ChallengeRow>, ApiError> {
    let mut rows: Vec<ChallengeRow> =
        sqlx::query_as("SELECT * FROM challenge WHERE event_id = ? ORDER BY position, id")
            .bind(event_id)
            .fetch_all(pool)
            .await?;
    let coding: Vec<i64> = sqlx::query_scalar(
        "SELECT c.challenge_id FROM challenge_code c JOIN challenge ch ON ch.id = c.challenge_id WHERE ch.event_id = ?",
    )
    .bind(event_id)
    .fetch_all(pool)
    .await?;
    for row in &mut rows {
        if coding.contains(&row.id) {
            row.kind = "code".into();
        }
    }
    Ok(rows)
}

/// The category must belong to the same event as the challenge.
async fn check_category(
    pool: &SqlitePool,
    event_id: i64,
    category_id: i64,
) -> Result<(), ApiError> {
    let found: Option<i64> =
        sqlx::query_scalar("SELECT id FROM category WHERE id = ? AND event_id = ?")
            .bind(category_id)
            .bind(event_id)
            .fetch_optional(pool)
            .await?;
    found
        .map(|_| ())
        .ok_or_else(|| bad("that category does not belong to this event"))
}

/// The longest chain of dependencies a challenge can sit at the end of.
const MAX_CHAIN: usize = 64;

/// A parent must be another challenge of the same event, and following parents from it must
/// never come back to `child`: a loop would lock every challenge in it for good.
pub async fn check_parent(
    pool: &SqlitePool,
    event_id: i64,
    child: Option<i64>,
    parent: Option<i64>,
) -> Result<(), ApiError> {
    let Some(parent) = parent else {
        return Ok(());
    };
    if child == Some(parent) {
        return Err(bad("a challenge cannot require itself"));
    }
    let mut seen = std::collections::HashSet::new();
    let mut next = Some(parent);
    while let Some(id) = next {
        let found: Option<(i64, Option<i64>)> =
            sqlx::query_as("SELECT event_id, requires_challenge_id FROM challenge WHERE id = ?")
                .bind(id)
                .fetch_optional(pool)
                .await?;
        let Some((owner, grand)) = found else {
            return Err(bad("the required challenge does not exist"));
        };
        if owner != event_id {
            return Err(bad("the required challenge belongs to another event"));
        }
        if child == Some(id) {
            return Err(bad(
                "a challenge cannot require one of its own children: that would lock both for good",
            ));
        }
        if !seen.insert(id) || seen.len() > MAX_CHAIN {
            return Err(bad("the required challenges form a loop"));
        }
        next = grand;
    }
    Ok(())
}

/// Sets or clears the parent of a challenge, with the same checks as a full update.
pub async fn set_parent(pool: &SqlitePool, id: i64, parent: Option<i64>) -> Result<(), ApiError> {
    let row = challenge_by_id(pool, id).await?;
    check_parent(pool, row.event_id, Some(id), parent).await?;
    sqlx::query("UPDATE challenge SET requires_challenge_id = ? WHERE id = ?")
        .bind(parent)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn challenge_insert(
    pool: &SqlitePool,
    event_id: i64,
    fields: &ChallengeFields,
    now: i64,
) -> Result<i64, ApiError> {
    check_category(pool, event_id, fields.category_id).await?;
    check_parent(pool, event_id, None, fields.requires_challenge_id).await?;
    let done = sqlx::query(
        "INSERT INTO challenge (event_id, category_id, title, description, author, scoring, flag, flag_prefix, flag_suffix, case_sensitive, max_attempts, max_starts, release_at, retire_at, position, requires_instance, instance_config, kind, created_at, requires_challenge_id) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(event_id)
    .bind(fields.category_id)
    .bind(&fields.title)
    .bind(&fields.description)
    .bind(&fields.author)
    .bind(to_json(&fields.scoring)?)
    .bind(to_json(&fields.flag)?)
    .bind(&fields.flag_prefix)
    .bind(&fields.flag_suffix)
    .bind(fields.case_sensitive)
    .bind(fields.max_attempts)
    .bind(fields.max_starts)
    .bind(fields.release_at)
    .bind(fields.retire_at)
    .bind(fields.position)
    .bind(fields.requires_instance)
    .bind(fields.instance_config.as_ref().map(Value::to_string))
    // The kind column only allows flag and dfir; a coding challenge is marked by its code row.
    .bind(if fields.kind == "code" { "flag" } else { fields.kind.as_str() })
    .bind(now)
    .bind(fields.requires_challenge_id)
    .execute(pool)
    .await?;
    Ok(done.last_insert_rowid())
}

pub async fn challenge_update(
    pool: &SqlitePool,
    row: &ChallengeRow,
    fields: &ChallengeFields,
) -> Result<(), ApiError> {
    check_category(pool, row.event_id, fields.category_id).await?;
    check_parent(
        pool,
        row.event_id,
        Some(row.id),
        fields.requires_challenge_id,
    )
    .await?;
    sqlx::query(
        "UPDATE challenge SET category_id = ?, title = ?, description = ?, author = ?, scoring = ?, flag = ?, flag_prefix = ?, flag_suffix = ?, case_sensitive = ?, max_attempts = ?, max_starts = ?, release_at = ?, retire_at = ?, position = ?, requires_instance = ?, instance_config = ?, requires_challenge_id = ? WHERE id = ?",
    )
    .bind(fields.category_id)
    .bind(&fields.title)
    .bind(&fields.description)
    .bind(&fields.author)
    .bind(to_json(&fields.scoring)?)
    .bind(to_json(&fields.flag)?)
    .bind(&fields.flag_prefix)
    .bind(&fields.flag_suffix)
    .bind(fields.case_sensitive)
    .bind(fields.max_attempts)
    .bind(fields.max_starts)
    .bind(fields.release_at)
    .bind(fields.retire_at)
    .bind(fields.position)
    .bind(fields.requires_instance)
    .bind(fields.instance_config.as_ref().map(Value::to_string))
    .bind(fields.requires_challenge_id)
    .bind(row.id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn set_challenge_state(pool: &SqlitePool, id: i64, state: &str) -> Result<(), ApiError> {
    sqlx::query("UPDATE challenge SET state = ? WHERE id = ?")
        .bind(state)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn set_schedule(
    pool: &SqlitePool,
    id: i64,
    release_at: Option<i64>,
    retire_at: Option<i64>,
) -> Result<(), ApiError> {
    check_schedule(release_at, retire_at)?;
    sqlx::query("UPDATE challenge SET release_at = ?, retire_at = ? WHERE id = ?")
        .bind(release_at)
        .bind(retire_at)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Refused once it was played: a Jeopardy solve, an answered DFIR question, or a tournament
/// match it was assigned to or answered in. Every one of those rows would go with the challenge
/// (they cascade), so scores and match history would change; retire the challenge instead.
pub async fn challenge_delete(pool: &SqlitePool, id: i64) -> Result<(), ApiError> {
    const PLAYED: [(&str, &str); 4] = [
        ("solve", "has solves"),
        ("item_solve", "has answered questions"),
        ("duel_answer", "was answered in a tournament match"),
        ("duel_assignment", "is part of a tournament match"),
    ];
    for (table, what) in PLAYED {
        let used: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT COUNT(*) FROM {table} WHERE challenge_id = ?"
        )))
        .bind(id)
        .fetch_one(pool)
        .await?;
        if used > 0 {
            return Err(ApiError::Conflict(format!(
                "this challenge {what}, retire it instead of deleting it"
            )));
        }
    }
    sqlx::query("DELETE FROM challenge WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

// Dynamic and multi flag settings

const MAX_FLAG_NAME: usize = 32;
const MAX_FLAG_LABEL: usize = 60;

/// One flag of a challenge that has a flag set.
#[derive(Debug, Clone, Serialize, FromRow)]
pub struct FlagRow {
    pub id: i64,
    pub challenge_id: i64,
    pub position: i64,
    pub name: String,
    pub label: String,
    pub value: String,
    pub random_len: i64,
    pub closing: String,
    pub weight: i64,
}

fn default_random_len() -> i64 {
    DEFAULT_RANDOM_LEN as i64
}

fn one() -> i64 {
    1
}

/// What an admin sends for one flag. `value` is the whole flag when the mode is static and
/// the prefix when it is dynamic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlagInput {
    pub name: String,
    #[serde(default)]
    pub label: String,
    pub value: String,
    #[serde(default = "default_random_len")]
    pub random_len: i64,
    #[serde(default)]
    pub closing: String,
    #[serde(default = "one")]
    pub weight: i64,
}

impl From<&FlagRow> for FlagInput {
    fn from(row: &FlagRow) -> Self {
        FlagInput {
            name: row.name.clone(),
            label: row.label.clone(),
            value: row.value.clone(),
            random_len: row.random_len,
            closing: row.closing.clone(),
            weight: row.weight,
        }
    }
}

/// The dynamic, multi flag and Responder settings of a challenge, validated together with the
/// rest of it. The default is the classic single static flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlagSet {
    pub mode: String,
    pub responder: bool,
    pub flags: Vec<FlagInput>,
}

impl Default for FlagSet {
    fn default() -> Self {
        FlagSet {
            mode: "static".into(),
            responder: false,
            flags: Vec::new(),
        }
    }
}

impl FlagSet {
    pub fn from_rows(row: &ChallengeRow, flags: &[FlagRow]) -> Self {
        FlagSet {
            mode: row.flag_mode.clone(),
            responder: row.responder,
            flags: flags.iter().map(FlagInput::from).collect(),
        }
    }

    /// More than one flag.
    pub fn multi(&self) -> bool {
        self.flags.len() > 1
    }

    /// The flags come from `challenge_flag`, not from the challenge's own flag.
    pub fn uses_rows(&self) -> bool {
        self.mode == "dynamic" || self.multi()
    }

    /// Checks the settings against the rest of the challenge. `tournament` is true when the
    /// event is a tournament, where each flag's weight is its points.
    pub fn validate(&self, fields: &ChallengeFields, _tournament: bool) -> Result<(), ApiError> {
        if !matches!(self.mode.as_str(), "static" | "dynamic") {
            return Err(bad("the flag mode is static or dynamic"));
        }
        let special = self.mode == "dynamic" || self.responder || self.flags.len() > 1;
        if !special {
            return Ok(());
        }
        if fields.kind != "flag" {
            return Err(bad("only a single flag challenge can have these settings"));
        }
        // A dynamic flag needs somewhere to go. With no instance it goes into template files
        // (text files with {{flag}} tokens) the author attaches; that is checked when they are added.
        if self.responder {
            if !fields.requires_instance {
                return Err(bad("a Responder needs an instance"));
            }
            if self.flags.len() > 1 {
                return Err(bad("a Responder has exactly one flag"));
            }
            if self.mode == "static" && !matches!(fields.flag, FlagSpec::Static { .. }) {
                return Err(bad("a static Responder flag must be a plain flag"));
            }
        }
        if !self.uses_rows() {
            return Ok(());
        }
        if self.flags.is_empty() || self.flags.len() > MAX_FLAGS {
            return Err(bad("a challenge has 1 to 8 flags"));
        }
        if self.multi() && !matches!(fields.scoring, Scoring::Static { .. }) {
            return Err(bad(
                "a challenge with several flags uses static points, split by weight",
            ));
        }
        let format =
            kymo_jeopardy::FlagFormat::new(fields.flag_prefix.clone(), fields.flag_suffix.clone());
        let mut seen = std::collections::BTreeSet::new();
        for flag in &self.flags {
            check_flag_input(flag, &self.mode, &format, fields.case_sensitive)?;
            if !seen.insert(flag.name.as_str()) {
                return Err(bad("flag names must be different from each other"));
            }
        }
        Ok(())
    }
}

fn check_flag_input(
    flag: &FlagInput,
    mode: &str,
    format: &kymo_jeopardy::FlagFormat,
    case_sensitive: bool,
) -> Result<(), ApiError> {
    let name_ok = !flag.name.is_empty()
        && flag.name.len() <= MAX_FLAG_NAME
        && flag
            .name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !name_ok {
        return Err(bad(
            "a flag name is 1 to 32 characters: lowercase letters, digits and underscores",
        ));
    }
    if flag.label.chars().count() > MAX_FLAG_LABEL
        || crate::text::screened(&flag.label).any(crate::text::is_hidden_char)
    {
        return Err(bad("a flag label is at most 60 characters of plain text"));
    }
    if !(1..=MAX_WEIGHT).contains(&flag.weight) {
        return Err(bad("a flag weight is 1 to 1000"));
    }
    if crate::text::screened(&flag.value).any(crate::text::is_hidden_char)
        || crate::text::screened(&flag.closing).any(crate::text::is_hidden_char)
    {
        return Err(bad("a flag is plain text"));
    }
    if mode == "dynamic" {
        let random_len = usize::try_from(flag.random_len).unwrap_or(0);
        dynamic::validate_shape(
            &flag.value,
            &flag.closing,
            random_len,
            format,
            case_sensitive,
        )
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    } else {
        if flag.value.trim().is_empty() || flag.value.chars().count() > MAX_FLAG {
            return Err(bad("a flag is 1 to 500 characters"));
        }
        if !fits_format(&flag.value, &format.prefix, &format.suffix, case_sensitive) {
            return Err(bad(
                "a flag must fit the accepted prefix and suffix, or nobody can submit it",
            ));
        }
    }
    Ok(())
}

/// The flag stored for a challenge whose flags are its rows: never compared.
pub const ROWS_PLACEHOLDER: &str = "set for each run";

/// Whether a written flag starts with the accepted prefix and ends with the accepted suffix,
/// as the answer box checks before it compares: a flag that does not could never be submitted.
fn fits_format(value: &str, prefix: &str, suffix: &str, case_sensitive: bool) -> bool {
    let fold = |s: &str| {
        if case_sensitive {
            s.to_owned()
        } else {
            s.to_lowercase()
        }
    };
    let shown = fold(value);
    shown.starts_with(&fold(prefix)) && shown.ends_with(&fold(suffix))
}

/// The flags of every challenge of an event, for the admin listing.
pub async fn flag_rows_of_event(
    pool: &SqlitePool,
    event_id: i64,
) -> Result<Vec<FlagRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT f.* FROM challenge_flag f JOIN challenge c ON c.id = f.challenge_id WHERE c.event_id = ? ORDER BY f.challenge_id, f.position, f.id",
    )
    .bind(event_id)
    .fetch_all(pool)
    .await?)
}

pub async fn flag_rows(pool: &SqlitePool, challenge_id: i64) -> Result<Vec<FlagRow>, ApiError> {
    Ok(
        sqlx::query_as("SELECT * FROM challenge_flag WHERE challenge_id = ? ORDER BY position, id")
            .bind(challenge_id)
            .fetch_all(pool)
            .await?,
    )
}

/// Whether a run or a solve exists (a start that failed never ran, so it does not count), after which the flag settings can no longer change (only
/// the labels).
pub async fn flags_locked(pool: &SqlitePool, challenge_id: i64) -> Result<bool, ApiError> {
    let used: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM instance WHERE challenge_id = ?1 AND (failure IS NULL OR failure <> 'start_failed')) + (SELECT COUNT(*) FROM solve WHERE challenge_id = ?1) + (SELECT COUNT(*) FROM flag_solve WHERE challenge_id = ?1) + (SELECT COUNT(*) FROM participant_flag WHERE challenge_id = ?1)",
    )
    .bind(challenge_id)
    .fetch_one(pool)
    .await?;
    Ok(used > 0)
}

/// Writes the settings of a challenge. Once the challenge is locked only labels may differ;
/// anything else is refused, so a half played challenge cannot end up inconsistent.
pub async fn apply_flag_set(
    pool: &SqlitePool,
    challenge_id: i64,
    set: &FlagSet,
) -> Result<(), ApiError> {
    let row = challenge_by_id(pool, challenge_id).await?;
    let current = FlagSet::from_rows(&row, &flag_rows(pool, challenge_id).await?);
    let wanted = if set.uses_rows() {
        set.clone()
    } else {
        FlagSet {
            flags: Vec::new(),
            ..set.clone()
        }
    };
    if current == wanted {
        return Ok(());
    }
    if flags_locked(pool, challenge_id).await? {
        return apply_labels_only(pool, challenge_id, &current, &wanted).await;
    }
    let mut tx = crate::db::begin_write(pool).await?;
    sqlx::query("UPDATE challenge SET flag_mode = ?, multi_flag = ?, responder = ? WHERE id = ?")
        .bind(&wanted.mode)
        .bind(wanted.multi())
        .bind(wanted.responder)
        .bind(challenge_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM challenge_flag WHERE challenge_id = ?")
        .bind(challenge_id)
        .execute(&mut *tx)
        .await?;
    for (position, flag) in wanted.flags.iter().enumerate() {
        sqlx::query(
            "INSERT INTO challenge_flag (challenge_id, position, name, label, value, random_len, closing, weight) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(challenge_id)
        .bind(position as i64)
        .bind(&flag.name)
        .bind(&flag.label)
        .bind(&flag.value)
        .bind(flag.random_len)
        .bind(&flag.closing)
        .bind(flag.weight)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn apply_labels_only(
    pool: &SqlitePool,
    challenge_id: i64,
    current: &FlagSet,
    wanted: &FlagSet,
) -> Result<(), ApiError> {
    let strip = |set: &FlagSet| FlagSet {
        flags: set
            .flags
            .iter()
            .map(|f| FlagInput {
                label: String::new(),
                ..f.clone()
            })
            .collect(),
        ..set.clone()
    };
    if strip(current) != strip(wanted) {
        return Err(ApiError::Conflict(
            "the flags can no longer change once the challenge has a run or a solve, only their labels".into(),
        ));
    }
    for flag in &wanted.flags {
        sqlx::query("UPDATE challenge_flag SET label = ? WHERE challenge_id = ? AND name = ?")
            .bind(&flag.label)
            .bind(challenge_id)
            .bind(&flag.name)
            .execute(pool)
            .await?;
    }
    Ok(())
}

// Hints

pub fn check_hint(content: &str, cost: i64) -> Result<String, ApiError> {
    let content = content.trim();
    if content.is_empty()
        || content.chars().count() > MAX_HINT
        || crate::text::screened(content)
            .any(|c| crate::text::is_hidden_char(c) && !matches!(c, '\n' | '\t'))
    {
        return Err(bad("a hint is 1 to 5000 characters of text"));
    }
    if !(0..=MAX_POINTS).contains(&cost) {
        return Err(bad("a hint costs 0 to 1000000 points"));
    }
    Ok(content.to_owned())
}

pub async fn hints(pool: &SqlitePool, challenge_id: i64) -> Result<Vec<HintRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT id, challenge_id, content, cost, position FROM hint WHERE challenge_id = ? ORDER BY position, id",
    )
    .bind(challenge_id)
    .fetch_all(pool)
    .await?)
}

pub async fn hints_of_event(pool: &SqlitePool, event_id: i64) -> Result<Vec<HintRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT h.id, h.challenge_id, h.content, h.cost, h.position FROM hint h JOIN challenge c ON c.id = h.challenge_id WHERE c.event_id = ? ORDER BY h.position, h.id",
    )
    .bind(event_id)
    .fetch_all(pool)
    .await?)
}

pub async fn hint_by_id(pool: &SqlitePool, id: i64) -> Result<HintRow, ApiError> {
    Ok(
        sqlx::query_as("SELECT id, challenge_id, content, cost, position FROM hint WHERE id = ?")
            .bind(id)
            .fetch_one(pool)
            .await?,
    )
}

pub async fn hint_insert(
    pool: &SqlitePool,
    challenge_id: i64,
    content: &str,
    cost: i64,
    position: i64,
) -> Result<i64, ApiError> {
    let done =
        sqlx::query("INSERT INTO hint (challenge_id, content, cost, position) VALUES (?, ?, ?, ?)")
            .bind(challenge_id)
            .bind(content)
            .bind(cost)
            .bind(position)
            .execute(pool)
            .await?;
    Ok(done.last_insert_rowid())
}

pub async fn hint_update(
    pool: &SqlitePool,
    id: i64,
    content: &str,
    cost: i64,
    position: i64,
) -> Result<(), ApiError> {
    sqlx::query("UPDATE hint SET content = ?, cost = ?, position = ? WHERE id = ?")
        .bind(content)
        .bind(cost)
        .bind(position)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn hint_delete(pool: &SqlitePool, id: i64) -> Result<(), ApiError> {
    sqlx::query("DELETE FROM hint WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

// Attachments

/// Keeps letters, digits, dot, dash and underscore, so the name is safe in a header and on disk.
pub fn clean_filename(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    // Letters and digits of any script stay, so a name in Arabic or Japanese is kept.
    let cleaned: String = base
        .chars()
        .map(|c| {
            if (c.is_alphanumeric() && !crate::text::is_hidden_char(c))
                || matches!(c, '.' | '-' | '_')
            {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_start_matches('.');
    if trimmed.is_empty() {
        return "file".to_owned();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= MAX_FILENAME {
        return trimmed.to_owned();
    }
    // Too long: shorten the name and keep a short extension, so the file still opens right.
    let ext: String = match trimmed.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && (1..=10).contains(&ext.chars().count()) => {
            format!(".{ext}")
        }
        _ => String::new(),
    };
    let keep = MAX_FILENAME - ext.chars().count();
    let stem: String = chars.iter().take(keep).collect();
    format!("{stem}{ext}")
}

/// A plain `type/subtype` media type, or the generic binary type.
pub fn clean_mime(raw: &str) -> String {
    let base = raw.split(';').next().unwrap_or("").trim().to_lowercase();
    let valid = base.len() <= 100
        && base.split_once('/').is_some_and(|(a, b)| {
            [a, b].iter().all(|part| {
                !part.is_empty()
                    && part
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
            })
        });
    if valid {
        base
    } else {
        "application/octet-stream".to_owned()
    }
}

pub async fn attachment_insert(
    pool: &SqlitePool,
    challenge_id: i64,
    name: &str,
    mime: &str,
    data: &[u8],
    template: bool,
) -> Result<AttachmentMeta, ApiError> {
    let sha = Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let size = i64::try_from(data.len()).map_err(|_| ApiError::Internal)?;
    let done = sqlx::query(
        "INSERT INTO attachment (challenge_id, name, mime, size, sha256, data, template) VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(challenge_id)
    .bind(name)
    .bind(mime)
    .bind(size)
    .bind(&sha)
    .bind(data)
    .bind(template)
    .execute(pool)
    .await?;
    Ok(AttachmentMeta {
        id: done.last_insert_rowid(),
        challenge_id,
        name: name.to_owned(),
        mime: mime.to_owned(),
        size,
        sha256: sha,
        template,
    })
}

pub async fn attachments_of_challenge(
    pool: &SqlitePool,
    challenge_id: i64,
) -> Result<Vec<AttachmentMeta>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT id, challenge_id, name, mime, size, sha256, template FROM attachment WHERE challenge_id = ? ORDER BY id",
    )
    .bind(challenge_id)
    .fetch_all(pool)
    .await?)
}

pub async fn attachments_of_event(
    pool: &SqlitePool,
    event_id: i64,
) -> Result<Vec<AttachmentMeta>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT a.id, a.challenge_id, a.name, a.mime, a.size, a.sha256, a.template FROM attachment a JOIN challenge c ON c.id = a.challenge_id WHERE c.event_id = ? ORDER BY a.id",
    )
    .bind(event_id)
    .fetch_all(pool)
    .await?)
}

pub async fn attachment_meta(pool: &SqlitePool, id: i64) -> Result<AttachmentMeta, ApiError> {
    Ok(sqlx::query_as(
        "SELECT id, challenge_id, name, mime, size, sha256, template FROM attachment WHERE id = ?",
    )
    .bind(id)
    .fetch_one(pool)
    .await?)
}

pub async fn attachment_data(pool: &SqlitePool, id: i64) -> Result<Vec<u8>, ApiError> {
    Ok(
        sqlx::query_scalar("SELECT data FROM attachment WHERE id = ?")
            .bind(id)
            .fetch_one(pool)
            .await?,
    )
}

pub async fn attachment_delete(pool: &SqlitePool, id: i64) -> Result<(), ApiError> {
    sqlx::query("DELETE FROM attachment WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct Base64Upload {
    pub name: String,
    pub mime: Option<String>,
    pub data_base64: String,
}

/// Why a challenge cannot be marked shareable, if it cannot.
pub fn not_shareable(challenge: &ChallengeRow) -> Option<&'static str> {
    if challenge.responder {
        Some("a Responder is always dedicated: every participant fixes their own machine")
    } else if challenge.flag_mode == "dynamic"
        || challenge.uses_flag_set()
        || matches!(challenge.flag, kymo_jeopardy::FlagSpec::PerTeam { .. })
    {
        Some("shared instances need a static flag")
    } else {
        None
    }
}

/// What one challenge needs from a host and whether a shared event may share it.
pub async fn set_placement(
    pool: &SqlitePool,
    id: i64,
    requires_tag: Option<&str>,
    shareable: bool,
    max_users_per_instance: Option<i64>,
) -> Result<(), ApiError> {
    sqlx::query("UPDATE challenge SET requires_tag = ?, shareable = ?, max_users_per_instance = ? WHERE id = ?")
        .bind(requires_tag)
        .bind(shareable)
        .bind(max_users_per_instance)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn set_lab_host(
    pool: &SqlitePool,
    id: i64,
    lab_host_id: Option<i64>,
) -> Result<(), ApiError> {
    sqlx::query("UPDATE challenge SET lab_host_id = ? WHERE id = ?")
        .bind(lab_host_id)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}
