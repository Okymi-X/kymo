//! Storage of lab hosts. The token is write-only: it is stored, used and never sent back.

use kymo_lab::client::parse_fingerprint;
use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

use crate::error::ApiError;

#[derive(Debug, Clone, FromRow)]
pub struct LabHostRow {
    pub id: i64,
    pub name: String,
    pub api_url: String,
    pub token: String,
    pub fingerprint: Option<String>,
    pub public_host: String,
    pub enabled: bool,
    pub created_at: i64,
    pub last_checked_at: Option<i64>,
    pub last_ok_at: Option<i64>,
    pub last_error: Option<String>,
    pub vpn_host: Option<String>,
    pub vpn_port: Option<i64>,
    pub vpn_only: bool,
    /// What it can run, comma separated, lower case (`docker,vm,windows`).
    pub tags: String,
    /// Off drains the host: no new players, running instances stay.
    pub placement_enabled: bool,
    /// At or above it the host takes no new instance; none switches the guard off.
    pub guard_pct: Option<i64>,
    /// Memory kept for the machine itself; none is the larger of 4 GiB and 10 percent.
    pub headroom_mb: Option<i64>,
    /// `actual` or `manifest`.
    pub capacity_basis: String,
    pub alert_critical_pct: i64,
    pub settle_secs: Option<i64>,
    pub mem_total_mb: Option<i64>,
    pub mem_used_mb: Option<i64>,
    pub memory_starting_mb: Option<i64>,
    pub memory_reserved_mb: Option<i64>,
    pub disk_total_mb: Option<i64>,
    pub disk_free_mb: Option<i64>,
    pub cpu_pct: Option<i64>,
    pub running: Option<i64>,
    pub starting: Option<i64>,
    pub max_instances: Option<i64>,
    /// As the lab host computed it at the last check; none from an older lab host.
    pub fullness: Option<i64>,
    pub guard_active: bool,
}

/// A lab host as the admin API shows it: everything except the token.
#[derive(Debug, Serialize)]
pub struct LabHostOut {
    pub id: i64,
    pub name: String,
    pub api_url: String,
    pub fingerprint: Option<String>,
    pub public_host: String,
    pub enabled: bool,
    pub created_at: i64,
    pub last_checked_at: Option<i64>,
    pub last_ok_at: Option<i64>,
    pub last_error: Option<String>,
    /// The host's own VPN gateway as it last reported itself, if it has one.
    pub vpn: Option<LabVpnOut>,
    /// Events set to run their instances here.
    pub events: i64,
    /// Instances running here right now.
    pub live_instances: i64,
    pub tags: Vec<String>,
    pub settings: GuardSettings,
    /// The machine as it last reported itself, if it did.
    pub health: HealthOut,
}

#[derive(Debug, Serialize)]
pub struct LabVpnOut {
    pub host: String,
    pub port: i64,
    /// The host refuses to publish ports: every instance must go through the gateway.
    pub only: bool,
}

/// How the host is protected, as an organizer sets it.
#[derive(Debug, Clone, Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct GuardSettings {
    pub placement_enabled: bool,
    pub guard_pct: Option<i64>,
    pub headroom_mb: Option<i64>,
    pub capacity_basis: String,
    pub alert_critical_pct: i64,
    pub settle_secs: Option<i64>,
}

/// The last health report, for pages and placement.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Default)]
pub struct HealthOut {
    pub mem_total_mb: Option<i64>,
    pub mem_used_mb: Option<i64>,
    pub memory_starting_mb: Option<i64>,
    pub disk_total_mb: Option<i64>,
    pub disk_free_mb: Option<i64>,
    pub cpu_pct: Option<i64>,
    pub running: Option<i64>,
    pub starting: Option<i64>,
    pub max_instances: Option<i64>,
    pub fullness: Option<i64>,
    pub guard_active: bool,
    /// True when the host reports no memory: fullness is estimated from its instance count.
    pub estimated: bool,
}

impl LabHostRow {
    pub fn tag_list(&self) -> Vec<String> {
        self.tags
            .split(',')
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .collect()
    }

    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.split(',').any(|t| t == tag)
    }

    pub fn health(&self) -> HealthOut {
        HealthOut {
            mem_total_mb: self.mem_total_mb,
            mem_used_mb: self.mem_used_mb,
            memory_starting_mb: self.memory_starting_mb,
            disk_total_mb: self.disk_total_mb,
            disk_free_mb: self.disk_free_mb,
            cpu_pct: self.cpu_pct,
            running: self.running,
            starting: self.starting,
            max_instances: self.max_instances,
            fullness: self.fullness,
            guard_active: self.guard_active,
            estimated: self.mem_total_mb.is_none(),
        }
    }

    pub fn settings(&self) -> GuardSettings {
        GuardSettings {
            placement_enabled: self.placement_enabled,
            guard_pct: self.guard_pct,
            headroom_mb: self.headroom_mb,
            capacity_basis: self.capacity_basis.clone(),
            alert_critical_pct: self.alert_critical_pct,
            settle_secs: self.settle_secs,
        }
    }

    /// What the lab host is told to enforce with every start.
    pub fn admission(&self) -> kymo_lab::guard::Admission {
        kymo_lab::guard::Admission {
            guard_pct: self.guard_pct.and_then(|g| u32::try_from(g).ok()),
            headroom_mb: self.headroom_mb.and_then(|h| u64::try_from(h).ok()),
            basis: if self.capacity_basis == "manifest" {
                kymo_lab::guard::Basis::Manifest
            } else {
                kymo_lab::guard::Basis::Actual
            },
            settle_secs: self.settle_secs.and_then(|s| u32::try_from(s).ok()),
        }
    }

    pub fn out(self, events: i64, live_instances: i64) -> LabHostOut {
        let tags = self.tag_list();
        let settings = self.settings();
        let health = self.health();
        LabHostOut {
            tags,
            settings,
            health,
            id: self.id,
            name: self.name,
            api_url: self.api_url,
            fingerprint: self.fingerprint,
            public_host: self.public_host,
            enabled: self.enabled,
            created_at: self.created_at,
            last_checked_at: self.last_checked_at,
            last_ok_at: self.last_ok_at,
            last_error: self.last_error,
            vpn: self.vpn_host.map(|host| LabVpnOut {
                host,
                port: self.vpn_port.unwrap_or(1194),
                only: self.vpn_only,
            }),
            events,
            live_instances,
        }
    }
}

/// What an admin may set. `token` left out on an update keeps the stored one.
#[derive(Debug, Clone, Default)]
pub struct LabFields {
    pub name: Option<String>,
    pub api_url: Option<String>,
    pub token: Option<String>,
    /// `Some("")` clears the pin.
    pub fingerprint: Option<String>,
    pub public_host: Option<String>,
    pub enabled: Option<bool>,
    pub tags: Option<Vec<String>>,
    pub settings: Option<GuardSettings>,
}

pub fn check_name(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    let ok = (2..=40).contains(&name.chars().count())
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || " ._-".contains(c));
    if ok {
        Ok(name.to_owned())
    } else {
        Err(ApiError::BadRequest(
            "the name is 2 to 40 characters: letters, digits, spaces, dots, dashes and underscores"
                .into(),
        ))
    }
}

/// Tags as stored: lower case, sorted, without repeats. Each is 1 to 24 letters, digits, `-` or
/// `_`; at most 12.
pub fn check_tags(tags: &[String]) -> Result<String, ApiError> {
    let mut out: Vec<String> = Vec::new();
    for tag in tags {
        let tag = check_tag(tag)?;
        if !out.contains(&tag) {
            out.push(tag);
        }
    }
    if out.len() > 12 {
        return Err(ApiError::BadRequest(
            "a lab host has at most 12 tags".into(),
        ));
    }
    out.sort();
    Ok(out.join(","))
}

/// One capability tag, normalised to lower case.
pub fn check_tag(tag: &str) -> Result<String, ApiError> {
    let tag = tag.trim().to_ascii_lowercase();
    let ok = (1..=24).contains(&tag.len())
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(tag)
    } else {
        Err(ApiError::BadRequest(
            "a tag is 1 to 24 letters, digits, dashes or underscores, such as docker, vm or windows"
                .into(),
        ))
    }
}

/// Guard settings within their ranges.
pub fn check_settings(g: &GuardSettings) -> Result<GuardSettings, ApiError> {
    if g.guard_pct.is_some_and(|p| !(1..=100).contains(&p)) {
        return Err(ApiError::BadRequest(
            "the guard is 1 to 100 percent, or off".into(),
        ));
    }
    if g.headroom_mb.is_some_and(|h| h < 0) {
        return Err(ApiError::BadRequest(
            "the headroom cannot be negative".into(),
        ));
    }
    if !["actual", "manifest"].contains(&g.capacity_basis.as_str()) {
        return Err(ApiError::BadRequest(
            "the capacity basis is actual or manifest".into(),
        ));
    }
    if !(1..=100).contains(&g.alert_critical_pct) {
        return Err(ApiError::BadRequest(
            "the critical alert is 1 to 100 percent".into(),
        ));
    }
    if g.settle_secs.is_some_and(|s| !(0..=3600).contains(&s)) {
        return Err(ApiError::BadRequest(
            "the settle time is 0 to 3600 seconds".into(),
        ));
    }
    Ok(g.clone())
}

pub fn check_url(url: &str) -> Result<String, ApiError> {
    let url = url.trim().trim_end_matches('/').to_owned();
    // The client builder knows what it accepts; reuse it so the form and the connection agree.
    kymo_lab::RemoteRuntime::new(&url, "x", None, "x").map_err(ApiError::BadRequest)?;
    if url.len() > 200 || url.contains(char::is_whitespace) {
        return Err(ApiError::BadRequest("the lab URL is not valid".into()));
    }
    Ok(url)
}

pub fn check_token(token: &str) -> Result<String, ApiError> {
    let token = token.trim();
    if !(16..=200).contains(&token.len()) || token.chars().any(char::is_control) {
        return Err(ApiError::BadRequest(
            "the token is 16 to 200 characters".into(),
        ));
    }
    Ok(token.to_owned())
}

/// A pinned fingerprint, normalised to `AB:CD:...`, or None for no pin.
pub fn check_fingerprint(text: &str) -> Result<Option<String>, ApiError> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let bytes = parse_fingerprint(text).map_err(ApiError::BadRequest)?;
    Ok(Some(
        bytes
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(":"),
    ))
}

pub fn check_host(host: &str) -> Result<String, ApiError> {
    let host = host.trim();
    let ok = (1..=253).contains(&host.len())
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".:-".contains(c))
        && !host.starts_with(['-', '.']);
    if ok {
        Ok(host.to_owned())
    } else {
        Err(ApiError::BadRequest(
            "the public host is a name or address players can reach, such as ctf.example.org or 203.0.113.7".into(),
        ))
    }
}

pub async fn list(pool: &SqlitePool) -> Result<Vec<LabHostRow>, ApiError> {
    Ok(sqlx::query_as("SELECT * FROM lab_host ORDER BY name")
        .fetch_all(pool)
        .await?)
}

pub async fn enabled(pool: &SqlitePool) -> Result<Vec<LabHostRow>, ApiError> {
    Ok(
        sqlx::query_as("SELECT * FROM lab_host WHERE enabled = 1 ORDER BY id")
            .fetch_all(pool)
            .await?,
    )
}

pub async fn get(pool: &SqlitePool, id: i64) -> Result<LabHostRow, ApiError> {
    sqlx::query_as("SELECT * FROM lab_host WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(ApiError::NotFound)
}

pub async fn counts(pool: &SqlitePool, id: i64) -> Result<(i64, i64), ApiError> {
    let events: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM event WHERE lab_host_id = ? OR id IN (SELECT event_id FROM challenge WHERE lab_host_id = ?) OR id IN (SELECT event_id FROM event_lab_host WHERE lab_host_id = ?)",
    )
    .bind(id)
    .bind(id)
    .bind(id)
    .fetch_one(pool)
    .await?;
    let live: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM instance WHERE lab_host_id = ? AND state IN ('starting', 'running')",
    )
    .bind(id)
    .fetch_one(pool)
    .await?;
    Ok((events, live))
}

pub async fn insert(
    pool: &SqlitePool,
    name: &str,
    url: &str,
    token: &str,
    fingerprint: Option<&str>,
    host: &str,
    now: i64,
) -> Result<i64, ApiError> {
    let taken: Option<i64> = sqlx::query_scalar("SELECT id FROM lab_host WHERE name = ?")
        .bind(name)
        .fetch_optional(pool)
        .await?;
    if taken.is_some() {
        return Err(ApiError::Conflict(
            "a lab host with that name already exists".into(),
        ));
    }
    let done = sqlx::query("INSERT INTO lab_host (name, api_url, token, fingerprint, public_host, created_at) VALUES (?, ?, ?, ?, ?, ?)")
        .bind(name)
        .bind(url)
        .bind(token)
        .bind(fingerprint)
        .bind(host)
        .bind(now)
        .execute(pool)
        .await?;
    Ok(done.last_insert_rowid())
}

pub async fn update(pool: &SqlitePool, id: i64, fields: &LabFields) -> Result<(), ApiError> {
    let current = get(pool, id).await?;
    let name = match &fields.name {
        Some(n) => check_name(n)?,
        None => current.name.clone(),
    };
    if name != current.name {
        let taken: Option<i64> =
            sqlx::query_scalar("SELECT id FROM lab_host WHERE name = ? AND id <> ?")
                .bind(&name)
                .bind(id)
                .fetch_optional(pool)
                .await?;
        if taken.is_some() {
            return Err(ApiError::Conflict(
                "a lab host with that name already exists".into(),
            ));
        }
    }
    let url = match &fields.api_url {
        Some(u) => check_url(u)?,
        None => current.api_url.clone(),
    };
    let token = match &fields.token {
        Some(t) if !t.trim().is_empty() => check_token(t)?,
        _ => current.token.clone(),
    };
    let fingerprint = match &fields.fingerprint {
        Some(f) => check_fingerprint(f)?,
        None => current.fingerprint.clone(),
    };
    if fingerprint.is_some() && !url.starts_with("https://") {
        return Err(ApiError::BadRequest(
            "a pinned fingerprint needs an https:// URL".into(),
        ));
    }
    let host = match &fields.public_host {
        Some(h) => check_host(h)?,
        None => current.public_host.clone(),
    };
    let enabled = fields.enabled.unwrap_or(current.enabled);
    let tags = match &fields.tags {
        Some(t) => check_tags(t)?,
        None => current.tags.clone(),
    };
    let settings = match &fields.settings {
        Some(g) => check_settings(g)?,
        None => current.settings(),
    };
    sqlx::query("UPDATE lab_host SET name = ?, api_url = ?, token = ?, fingerprint = ?, public_host = ?, enabled = ?, tags = ?, placement_enabled = ?, guard_pct = ?, headroom_mb = ?, capacity_basis = ?, alert_critical_pct = ?, settle_secs = ? WHERE id = ?")
        .bind(name)
        .bind(url)
        .bind(token)
        .bind(fingerprint)
        .bind(host)
        .bind(enabled)
        .bind(tags)
        .bind(settings.placement_enabled)
        .bind(settings.guard_pct)
        .bind(settings.headroom_mb)
        .bind(&settings.capacity_basis)
        .bind(settings.alert_critical_pct)
        .bind(settings.settle_secs)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn delete(pool: &SqlitePool, id: i64) -> Result<(), ApiError> {
    get(pool, id).await?;
    let (_, live) = counts(pool, id).await?;
    // Events that are over no longer need a lab host: they are let go. One that is still to
    // come, open, live or paused keeps it, and is named.
    let active: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM event WHERE state NOT IN ('ended', 'archived') AND (lab_host_id = ?1 OR id IN (SELECT event_id FROM challenge WHERE lab_host_id = ?1) OR id IN (SELECT event_id FROM event_lab_host WHERE lab_host_id = ?1)) ORDER BY id",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;
    if !active.is_empty() {
        return Err(ApiError::Conflict(format!(
            "still used by {}: move {} to another lab host first",
            active.join(", "),
            if active.len() == 1 { "it" } else { "them" }
        )));
    }
    if live > 0 {
        return Err(ApiError::Conflict(
            "instances are still running here: stop them first".into(),
        ));
    }
    // Its VPN state goes with it: labs, player profiles and revocations that live on this host.
    // Left behind, they would point at a host that no longer exists.
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE event SET lab_host_id = NULL WHERE lab_host_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE challenge SET lab_host_id = NULL WHERE lab_host_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    for table in [
        "event_lab_host",
        "event_host_assignment",
        "vpn_lab",
        "vpn_client",
        "vpn_revoked",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE lab_host_id = ?"
        )))
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("DELETE FROM lab_host WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// What the last health check found.
pub async fn record_check(
    pool: &SqlitePool,
    id: i64,
    now: i64,
    error: Option<&str>,
) -> Result<(), ApiError> {
    sqlx::query("UPDATE lab_host SET last_checked_at = ?, last_ok_at = CASE WHEN ? IS NULL THEN ? ELSE last_ok_at END, last_error = ? WHERE id = ?")
        .bind(now)
        .bind(error)
        .bind(now)
        .bind(error)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Remembers what the lab host said about its gateway (or that it has none).
pub async fn record_vpn(
    pool: &SqlitePool,
    id: i64,
    vpn: Option<&kymo_lab::VpnInfo>,
    only: bool,
) -> Result<(), ApiError> {
    sqlx::query("UPDATE lab_host SET vpn_host = ?, vpn_port = ?, vpn_only = ? WHERE id = ?")
        .bind(vpn.map(|v| v.host.as_str()))
        .bind(vpn.map(|v| i64::from(v.port)))
        .bind(vpn.is_some() && only)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Remembers what the lab host said about its machine, load and guard. A host too old to report
/// them keeps none, and is measured by its instance count. A host with no tags yet gets the
/// runtimes it reports (`docker`, `vm`) as a start.
pub async fn record_health(
    pool: &SqlitePool,
    id: i64,
    health: &kymo_lab::HealthInfo,
) -> Result<(), ApiError> {
    let n = |v: Option<u64>| v.map(|n| i64::try_from(n).unwrap_or(i64::MAX));
    let count = |v: usize| i64::try_from(v).unwrap_or(i64::MAX);
    let fullness = health.fullness.map(i64::from).or_else(|| {
        // An older host: its instance slots are all there is to go by.
        (health.max_instances > 0).then(|| {
            i64::try_from(
                (health.running * 100)
                    .div_ceil(health.max_instances)
                    .min(100),
            )
            .unwrap_or(100)
        })
    });
    sqlx::query("UPDATE lab_host SET mem_total_mb = ?, mem_used_mb = ?, memory_starting_mb = ?, memory_reserved_mb = ?, disk_total_mb = ?, disk_free_mb = ?, cpu_pct = ?, running = ?, starting = ?, max_instances = ?, fullness = ?, guard_active = ? WHERE id = ?")
        .bind(n(health.mem_total_mb))
        .bind(n(health.mem_used_mb))
        .bind(n(health.memory_starting_mb))
        .bind(n(health.memory_reserved_mb))
        .bind(n(health.disk_total_mb))
        .bind(n(health.disk_free_mb))
        .bind(health.cpu_load.map(i64::from))
        .bind(count(health.running))
        .bind(health.starting.map(count))
        .bind(count(health.max_instances))
        .bind(fullness)
        .bind(health.guard_active)
        .bind(id)
        .execute(pool)
        .await?;
    let tags = check_tags(&health.runtimes)?;
    sqlx::query("UPDATE lab_host SET tags = ? WHERE id = ? AND tags = ''")
        .bind(tags)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}
