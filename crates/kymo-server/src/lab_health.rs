//! Lab host health over time and the alerts it raises.
//!
//! Every health check (the reaper's round) may store a sample: at most one per host every 30
//! seconds. Raw samples are kept 48 hours, then folded into 5 minute averages kept 30 days.
//!
//! Alerts, for the users who hold the monitor right:
//! - `lab_host_warning`: the host reached its guard and takes no new instance;
//! - `lab_host_critical`: at its critical percentage, or almost out of disk or memory; told
//!   again every 15 minutes while it lasts, and shown as a banner;
//! - `lab_host_down`: the host does not answer (banner);
//! - `lab_host_recovered`: a critical or down condition ended;
//! - `all_hosts_full`: no VPN of an event takes players.
//!
//! Each condition is told once, when it starts (deduplicated per host and kind in
//! `lab_alert_state`), and critical clears only 5 points below its threshold.

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::error::ApiError;
use crate::event_store::EventRow;
use crate::lab_store::LabHostRow;
use crate::state::AppState;

/// Seconds between two raw samples of a host.
pub const SAMPLE_SECS: i64 = 30;
/// Raw samples are kept this long, then averaged.
pub const RAW_KEEP_SECS: i64 = 48 * 3600;
/// Width of an averaged sample.
pub const AVERAGE_STEP: i64 = 300;
/// Averages are kept this long.
pub const AVERAGE_KEEP_SECS: i64 = 30 * 24 * 3600;
/// A critical alert is told again this often while it lasts.
pub const RENOTIFY_SECS: i64 = 15 * 60;
/// Points below a threshold at which an alert ends.
pub const HYSTERESIS: i64 = 5;
/// Free disk or memory below which a host is critical whatever its percentage.
pub const LOW_MB: i64 = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertKind {
    LabHostWarning,
    LabHostCritical,
    LabHostDown,
    LabHostRecovered,
    AllHostsFull,
}

impl AlertKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AlertKind::LabHostWarning => "lab_host_warning",
            AlertKind::LabHostCritical => "lab_host_critical",
            AlertKind::LabHostDown => "lab_host_down",
            AlertKind::LabHostRecovered => "lab_host_recovered",
            AlertKind::AllHostsFull => "all_hosts_full",
        }
    }

    /// Shown as a banner until it ends, not only in the inbox.
    pub fn banner(self) -> bool {
        matches!(self, AlertKind::LabHostCritical | AlertKind::LabHostDown)
    }
}

/// What one check says about a host, for the alert rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Reading {
    pub reachable: bool,
    pub guard_active: bool,
    pub fullness: Option<i64>,
    pub disk_free_mb: Option<i64>,
    /// Total minus used, when the host reports memory.
    pub mem_free_mb: Option<i64>,
}

/// Whether the host is critical now, given whether it already was (hysteresis).
pub fn critical(r: &Reading, critical_pct: i64, was: bool) -> bool {
    if !r.reachable {
        return was;
    }
    let low =
        r.disk_free_mb.is_some_and(|d| d < LOW_MB) || r.mem_free_mb.is_some_and(|m| m < LOW_MB);
    let pct = r.fullness.unwrap_or(0);
    low || pct >= critical_pct || (was && pct >= critical_pct - HYSTERESIS)
}

/// What to tell, given which conditions were on before and are on now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Conditions {
    pub down: bool,
    pub warning: bool,
    pub critical: bool,
}

/// Each condition that starts is told; critical again after `RENOTIFY_SECS`; the end of down
/// or critical is told as recovered.
pub fn transitions(
    before: Conditions,
    now: Conditions,
    critical_last_told: Option<i64>,
    at: i64,
) -> Vec<AlertKind> {
    let mut out = Vec::new();
    if now.down && !before.down {
        out.push(AlertKind::LabHostDown);
    }
    if now.warning && !before.warning {
        out.push(AlertKind::LabHostWarning);
    }
    if now.critical
        && (!before.critical || critical_last_told.is_some_and(|t| at - t >= RENOTIFY_SECS))
    {
        out.push(AlertKind::LabHostCritical);
    }
    if (before.down && !now.down) || (before.critical && !now.critical && !now.down) {
        out.push(AlertKind::LabHostRecovered);
    }
    out
}

async fn active(pool: &SqlitePool, subject: &str) -> Result<Vec<(String, i64)>, ApiError> {
    Ok(
        sqlx::query_as("SELECT kind, last_notified_at FROM lab_alert_state WHERE subject = ?")
            .bind(subject)
            .fetch_all(pool)
            .await?,
    )
}

async fn set_active(
    pool: &SqlitePool,
    subject: &str,
    kind: &str,
    on: bool,
    now: i64,
) -> Result<(), ApiError> {
    if on {
        sqlx::query("INSERT INTO lab_alert_state (subject, kind, since, last_notified_at) VALUES (?, ?, ?, ?) ON CONFLICT (subject, kind) DO NOTHING")
            .bind(subject)
            .bind(kind)
            .bind(now)
            .bind(now)
            .execute(pool)
            .await?;
    } else {
        sqlx::query("DELETE FROM lab_alert_state WHERE subject = ? AND kind = ?")
            .bind(subject)
            .bind(kind)
            .execute(pool)
            .await?;
    }
    Ok(())
}

async fn told(pool: &SqlitePool, subject: &str, kind: &str, now: i64) -> Result<(), ApiError> {
    sqlx::query("UPDATE lab_alert_state SET last_notified_at = ? WHERE subject = ? AND kind = ?")
        .bind(now)
        .bind(subject)
        .bind(kind)
        .execute(pool)
        .await?;
    Ok(())
}

/// Hands one alert to the users who hold the monitor right, with a link to the host's monitor
/// page; critical and down show as banners until read. Also kept in the audit log, so it is on
/// record whatever the delivery.
pub async fn deliver(
    state: &AppState,
    kind: AlertKind,
    host: Option<&LabHostRow>,
    event: Option<&EventRow>,
    text: &str,
) -> Result<(), ApiError> {
    use crate::notify::{NoticeSpec, Recipients, Severity};
    let severity = match kind {
        AlertKind::LabHostRecovered => Severity::Success,
        AlertKind::LabHostWarning | AlertKind::AllHostsFull => Severity::Warning,
        AlertKind::LabHostCritical | AlertKind::LabHostDown => Severity::Error,
    };
    let mut spec = NoticeSpec::new(kind.as_str(), severity);
    if let Some(h) = host {
        spec = spec
            .link(format!("/organizer/monitor?tab=lab-hosts&host={}", h.id))
            .param("host", h.name.clone())
            .param("percent", h.fullness.unwrap_or(0))
            .dedupe(format!("{}:host:{}", kind.as_str(), h.id));
    }
    if let Some(e) = event {
        spec = spec
            .event(e.id)
            .param("event", e.name.clone())
            .link("/organizer/monitor?tab=lab-hosts")
            .dedupe(format!("{}:event:{}", kind.as_str(), e.id));
    }
    if kind.banner() {
        spec = spec.banner();
    }
    crate::notify::notify(
        state,
        Recipients::Permission(kymo_core::Permission::Monitor),
        spec,
    )
    .await;
    tracing::warn!(kind = kind.as_str(), "{text}");
    crate::monitor_store::audit_from(
        &state.pool,
        state.now(),
        None,
        "system",
        None,
        kind.as_str(),
        if host.is_some() { "lab_host" } else { "event" },
        host.map_or_else(|| event.map_or(0, |e| e.id), |h| h.id),
        text,
    )
    .await
}

fn text_for(kind: AlertKind, row: &LabHostRow, fullness: Option<i64>) -> String {
    let pct = fullness.map_or_else(|| "unknown".into(), |f| format!("{f}%"));
    match kind {
        AlertKind::LabHostWarning => format!(
            "Lab host {} reached its guard at {pct}: it takes no new instances until it is 5 points below.",
            row.name
        ),
        AlertKind::LabHostCritical => format!(
            "Lab host {} is critical at {pct}, or almost out of disk or memory.",
            row.name
        ),
        AlertKind::LabHostDown => format!("Lab host {} does not answer.", row.name),
        AlertKind::LabHostRecovered => format!("Lab host {} is back to normal at {pct}.", row.name),
        AlertKind::AllHostsFull => format!("Every VPN is full, last {}.", row.name),
    }
}

/// After one health check: store a sample if one is due, and tell what changed.
pub async fn after_check(
    state: &AppState,
    row: &LabHostRow,
    health: Option<&kymo_lab::HealthInfo>,
) -> Result<(), ApiError> {
    let now = state.now();
    // The row as the check left it.
    let fresh = crate::lab_store::get(&state.pool, row.id).await?;
    sample(&state.pool, &fresh, health.is_some(), now).await?;
    let subject = format!("host:{}", row.id);
    let on = active(&state.pool, &subject).await?;
    let has = |k: AlertKind| on.iter().any(|(kind, _)| kind == k.as_str());
    let before = Conditions {
        down: has(AlertKind::LabHostDown),
        warning: has(AlertKind::LabHostWarning),
        critical: has(AlertKind::LabHostCritical),
    };
    let reading = Reading {
        reachable: health.is_some(),
        guard_active: fresh.guard_active,
        fullness: fresh.fullness,
        disk_free_mb: fresh.disk_free_mb,
        mem_free_mb: fresh
            .mem_total_mb
            .zip(fresh.mem_used_mb)
            .map(|(t, u)| t - u),
    };
    let now_on = Conditions {
        down: !reading.reachable,
        warning: (reading.reachable && reading.guard_active)
            || (!reading.reachable && before.warning),
        critical: critical(&reading, fresh.alert_critical_pct, before.critical),
    };
    let last_critical = on
        .iter()
        .find(|(k, _)| k == AlertKind::LabHostCritical.as_str())
        .map(|(_, t)| *t);
    for (kind, was, is) in [
        (AlertKind::LabHostDown, before.down, now_on.down),
        (AlertKind::LabHostWarning, before.warning, now_on.warning),
        (AlertKind::LabHostCritical, before.critical, now_on.critical),
    ] {
        if was != is {
            set_active(&state.pool, &subject, kind.as_str(), is, now).await?;
        }
    }
    for kind in transitions(before, now_on, last_critical, now) {
        deliver(
            state,
            kind,
            Some(&fresh),
            None,
            &text_for(kind, &fresh, fresh.fullness),
        )
        .await?;
        if kind == AlertKind::LabHostCritical {
            told(&state.pool, &subject, kind.as_str(), now).await?;
        }
    }
    Ok(())
}

/// No VPN of an event takes players. Told once until a host has room again, which the next
/// placement that finds one clears.
pub async fn all_hosts_full(state: &AppState, event: &EventRow) -> Result<(), ApiError> {
    let subject = format!("event:{}", event.id);
    let kind = AlertKind::AllHostsFull;
    if active(&state.pool, &subject).await?.is_empty() {
        set_active(&state.pool, &subject, kind.as_str(), true, state.now()).await?;
        deliver(
            state,
            kind,
            None,
            Some(event),
            &format!(
                "Every VPN of {} is full: players cannot start instances. Add a lab host or raise a guard.",
                event.name
            ),
        )
        .await?;
    }
    Ok(())
}

/// A host of the event has room again.
pub async fn hosts_have_room(state: &AppState, event_id: i64) -> Result<(), ApiError> {
    set_active(
        &state.pool,
        &format!("event:{event_id}"),
        AlertKind::AllHostsFull.as_str(),
        false,
        state.now(),
    )
    .await
}

/// Stores a raw sample when the last one of the host is at least 30 seconds old.
async fn sample(
    pool: &SqlitePool,
    row: &LabHostRow,
    reachable: bool,
    now: i64,
) -> Result<(), ApiError> {
    let last: Option<i64> = sqlx::query_scalar(
        "SELECT MAX(at) FROM lab_host_sample WHERE lab_host_id = ? AND step = 0",
    )
    .bind(row.id)
    .fetch_one(pool)
    .await?;
    if last.is_some_and(|t| now - t < SAMPLE_SECS) {
        return Ok(());
    }
    let r = |v: Option<i64>| if reachable { v } else { None };
    sqlx::query("INSERT INTO lab_host_sample (lab_host_id, at, step, reachable, mem_used_mb, mem_total_mb, cpu_pct, disk_free_mb, disk_total_mb, running, starting, fullness, guard_active) VALUES (?, ?, 0, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)")
        .bind(row.id)
        .bind(now)
        .bind(reachable)
        .bind(r(row.mem_used_mb))
        .bind(r(row.mem_total_mb))
        .bind(r(row.cpu_pct))
        .bind(r(row.disk_free_mb))
        .bind(r(row.disk_total_mb))
        .bind(r(row.running))
        .bind(r(row.starting))
        .bind(r(row.fullness))
        .bind(reachable && row.guard_active)
        .execute(pool)
        .await?;
    Ok(())
}

/// Folds raw samples older than 48 hours into 5 minute averages and drops averages older than
/// 30 days. Safe to run at any time: a bucket already folded is not folded again.
pub async fn cleanup(pool: &SqlitePool, now: i64) -> Result<(), ApiError> {
    let cut = now - RAW_KEEP_SECS;
    let mut tx = crate::db::begin_write(pool).await?;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO lab_host_sample (lab_host_id, at, step, reachable, mem_used_mb, mem_total_mb, cpu_pct, disk_free_mb, disk_total_mb, running, starting, fullness, guard_active) \
         SELECT lab_host_id, (at / {AVERAGE_STEP}) * {AVERAGE_STEP}, {AVERAGE_STEP}, MAX(reachable), \
                CAST(AVG(mem_used_mb) AS INTEGER), MAX(mem_total_mb), CAST(AVG(cpu_pct) AS INTEGER), \
                MIN(disk_free_mb), MAX(disk_total_mb), MAX(running), MAX(starting), MAX(fullness), MAX(guard_active) \
         FROM lab_host_sample WHERE step = 0 AND at < ? GROUP BY lab_host_id, at / {AVERAGE_STEP}"
    )))
    .bind(cut)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM lab_host_sample WHERE step = 0 AND at < ?")
        .bind(cut)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM lab_host_sample WHERE step = ? AND at < ?")
        .bind(AVERAGE_STEP)
        .bind(now - AVERAGE_KEEP_SECS)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// One point of a host's history.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Point {
    pub at: i64,
    pub reachable: bool,
    pub mem_used_mb: Option<i64>,
    pub mem_total_mb: Option<i64>,
    pub cpu_pct: Option<i64>,
    pub disk_free_mb: Option<i64>,
    pub disk_total_mb: Option<i64>,
    pub running: Option<i64>,
    pub starting: Option<i64>,
    pub fullness: Option<i64>,
    pub guard_active: bool,
}

/// A moment worth a marker on the chart.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Marker {
    pub at: i64,
    /// `guard_on`, `guard_off`, `down` or `up`.
    pub kind: &'static str,
}

pub fn markers(points: &[Point]) -> Vec<Marker> {
    let mut out = Vec::new();
    for pair in points.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if a.reachable != b.reachable {
            out.push(Marker {
                at: b.at,
                kind: if b.reachable { "up" } else { "down" },
            });
        }
        if b.reachable && a.reachable && a.guard_active != b.guard_active {
            out.push(Marker {
                at: b.at,
                kind: if b.guard_active {
                    "guard_on"
                } else {
                    "guard_off"
                },
            });
        }
    }
    out
}

/// The samples of a host between `from` and `to`. `step` 0 asks for raw samples (only kept for
/// 48 hours), 300 for the averages; none picks raw for a range that is still raw.
pub async fn history(
    pool: &SqlitePool,
    id: i64,
    from: i64,
    to: i64,
    step: Option<i64>,
    now: i64,
) -> Result<(i64, Vec<Point>), ApiError> {
    let step = step.unwrap_or(if from >= now - RAW_KEEP_SECS {
        0
    } else {
        AVERAGE_STEP
    });
    if step != 0 && step != AVERAGE_STEP {
        return Err(ApiError::BadRequest("step is 0 (raw) or 300".into()));
    }
    // Averages cover what raw samples no longer do; show both for a range across the cut.
    let points = sqlx::query_as(
        "SELECT at, reachable, mem_used_mb, mem_total_mb, cpu_pct, disk_free_mb, disk_total_mb, running, starting, fullness, guard_active FROM lab_host_sample WHERE lab_host_id = ? AND at BETWEEN ? AND ? AND (step = ? OR (? = 0 AND step = 300)) ORDER BY at LIMIT 10000",
    )
    .bind(id)
    .bind(from)
    .bind(to)
    .bind(step)
    .bind(step)
    .fetch_all(pool)
    .await?;
    Ok((step, points))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up(fullness: i64) -> Reading {
        Reading {
            reachable: true,
            fullness: Some(fullness),
            disk_free_mb: Some(50_000),
            mem_free_mb: Some(50_000),
            ..Reading::default()
        }
    }

    #[test]
    fn critical_starts_at_its_threshold_and_ends_five_points_below() {
        assert!(critical(&up(95), 95, false));
        assert!(!critical(&up(94), 95, false));
        assert!(critical(&up(91), 95, true), "inside the band");
        assert!(!critical(&up(89), 95, true));
        let low_disk = Reading {
            disk_free_mb: Some(100),
            ..up(10)
        };
        assert!(critical(&low_disk, 95, false));
    }

    #[test]
    fn each_condition_is_told_once_and_critical_again_after_fifteen_minutes() {
        let off = Conditions::default();
        let crit = Conditions {
            critical: true,
            ..off
        };
        assert_eq!(
            transitions(off, crit, None, 0),
            vec![AlertKind::LabHostCritical]
        );
        assert!(transitions(crit, crit, Some(0), 60).is_empty());
        assert_eq!(
            transitions(crit, crit, Some(0), RENOTIFY_SECS),
            vec![AlertKind::LabHostCritical]
        );
        assert_eq!(
            transitions(crit, off, Some(0), 60),
            vec![AlertKind::LabHostRecovered]
        );
        let warn = Conditions {
            warning: true,
            ..off
        };
        assert_eq!(
            transitions(off, warn, None, 0),
            vec![AlertKind::LabHostWarning]
        );
        assert!(
            transitions(warn, warn, None, 9_999).is_empty(),
            "warning never repeats"
        );
        assert!(
            transitions(warn, off, None, 0).is_empty(),
            "a warning ending is not told"
        );
    }

    #[test]
    fn down_and_back_are_told() {
        let off = Conditions::default();
        let down = Conditions { down: true, ..off };
        assert_eq!(
            transitions(off, down, None, 0),
            vec![AlertKind::LabHostDown]
        );
        assert!(transitions(down, down, None, 9_999).is_empty());
        assert_eq!(
            transitions(down, off, None, 0),
            vec![AlertKind::LabHostRecovered]
        );
    }

    fn point(at: i64, reachable: bool, guard: bool) -> Point {
        Point {
            at,
            reachable,
            mem_used_mb: None,
            mem_total_mb: None,
            cpu_pct: None,
            disk_free_mb: None,
            disk_total_mb: None,
            running: None,
            starting: None,
            fullness: None,
            guard_active: guard,
        }
    }

    #[test]
    fn markers_show_the_guard_and_downtime() {
        let points = [
            point(0, true, false),
            point(30, true, true),
            point(60, false, false),
            point(90, true, false),
            point(120, true, false),
        ];
        assert_eq!(
            markers(&points),
            vec![
                Marker {
                    at: 30,
                    kind: "guard_on"
                },
                Marker {
                    at: 60,
                    kind: "down"
                },
                Marker { at: 90, kind: "up" },
            ]
        );
    }
}
