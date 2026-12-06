//! Lab hosts as the platform uses them: a database row becomes a `RemoteRuntime`, cached so the
//! connection pool is reused, and rebuilt when the row changes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kymo_instances::{
    InstanceRuntime, Managed, RuntimeError, RuntimeStatus, StartRequest, Started,
};
use kymo_lab::RemoteRuntime;

use crate::error::ApiError;
use crate::lab_store::{self, LabHostRow};
use crate::state::{AppState, InstanceSetup};

#[derive(Default)]
pub struct LabRegistry {
    clients: Mutex<HashMap<i64, (String, Arc<RemoteRuntime>)>>,
}

/// A runtime together with the address players are told to use for it.
pub struct Target {
    pub runtime: Arc<dyn InstanceRuntime>,
    pub host: String,
}

/// The runtime of a platform with no containers of its own: every lab host does the work.
pub struct NoLocalRuntime;

fn none() -> RuntimeError {
    RuntimeError::Unavailable(
        "this server runs no containers itself: pick a lab host for the event".into(),
    )
}

#[async_trait]
impl InstanceRuntime for NoLocalRuntime {
    async fn start(&self, _: &StartRequest) -> Result<Started, RuntimeError> {
        Err(none())
    }
    async fn stop(&self, _: &str) -> Result<(), RuntimeError> {
        Ok(())
    }
    async fn status(&self, _: &str) -> Result<RuntimeStatus, RuntimeError> {
        Err(none())
    }
    async fn list_managed(&self) -> Result<Vec<Managed>, RuntimeError> {
        Ok(Vec::new())
    }
    async fn ensure_lab(&self, _: &str, _: &str) -> Result<(), RuntimeError> {
        Err(none())
    }
    async fn remove_lab(&self, _: &str) -> Result<(), RuntimeError> {
        Ok(())
    }
    async fn reachable(&self, _: u16) -> bool {
        false
    }
    fn can_start(&self) -> bool {
        false
    }
}

/// The gateway of a platform with none of its own: players use the one on a lab host.
pub struct NoLocalGateway;

#[async_trait]
impl kymo_vpn::Gateway for NoLocalGateway {
    async fn ensure_running(
        &self,
        _: &kymo_vpn::GatewayConfig,
    ) -> Result<(), kymo_vpn::GatewayError> {
        Err(no_gateway())
    }
    async fn attach(&self, _: &str) -> Result<(), kymo_vpn::GatewayError> {
        Err(no_gateway())
    }
    async fn detach(&self, _: &str) -> Result<(), kymo_vpn::GatewayError> {
        Ok(())
    }
    async fn apply_rules(&self) -> Result<(), kymo_vpn::GatewayError> {
        Err(no_gateway())
    }
    async fn kick(&self, _: &str) -> Result<(), kymo_vpn::GatewayError> {
        Ok(())
    }
    async fn status(&self) -> Result<kymo_vpn::GatewayStatus, kymo_vpn::GatewayError> {
        Err(no_gateway())
    }
    async fn connected(&self) -> Result<Vec<String>, kymo_vpn::GatewayError> {
        Ok(Vec::new())
    }
    async fn reachable(
        &self,
        _: std::net::Ipv4Addr,
        _: u16,
    ) -> Result<bool, kymo_vpn::GatewayError> {
        Ok(false)
    }
}

fn no_gateway() -> kymo_vpn::GatewayError {
    kymo_vpn::GatewayError::Unavailable(
        "this server has no gateway of its own: use a lab host's".into(),
    )
}

fn key(row: &LabHostRow) -> String {
    format!(
        "{}|{}|{}|{}|{:?}",
        row.api_url,
        row.token,
        row.fingerprint.as_deref().unwrap_or(""),
        row.public_host,
        row.admission()
    )
}

impl LabRegistry {
    /// The client for a lab host row, reused while the row is unchanged.
    pub fn client(&self, row: &LabHostRow) -> Result<Arc<RemoteRuntime>, ApiError> {
        let key = key(row);
        let mut clients = self.clients.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((seen, client)) = clients.get(&row.id)
            && *seen == key
        {
            return Ok(Arc::clone(client));
        }
        let client = Arc::new(
            RemoteRuntime::new(
                &row.api_url,
                &row.token,
                row.fingerprint.as_deref(),
                &row.public_host,
            )
            .map_err(|e| ApiError::Unavailable(format!("lab host {}: {e}", row.name)))?
            .with_admission(row.admission()),
        );
        clients.insert(row.id, (key, Arc::clone(&client)));
        Ok(client)
    }

    pub fn forget(&self, id: i64) {
        self.clients
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id);
    }
}

/// Where a run lives: the lab host it was started on, or this machine's own runtime.
pub async fn target(
    state: &AppState,
    setup: &InstanceSetup,
    lab_host_id: Option<i64>,
) -> Result<Target, ApiError> {
    match lab_host_id {
        None => Ok(Target {
            runtime: Arc::clone(&setup.runtime),
            host: setup.public_host.clone(),
        }),
        Some(id) => {
            let row = lab_store::get(&state.pool, id).await?;
            let client = state.labs().client(&row)?;
            Ok(Target {
                host: row.public_host,
                runtime: client,
            })
        }
    }
}

/// A lab host that may take new instances: it exists and is switched on.
pub async fn usable(state: &AppState, id: i64) -> Result<LabHostRow, ApiError> {
    let row = lab_store::get(&state.pool, id).await?;
    if !row.enabled {
        return Err(ApiError::Unavailable(format!(
            "the lab host {} is switched off",
            row.name
        )));
    }
    Ok(row)
}

/// The first lab host version that hands out flags and starts a Verifier.
const FLAGS_SINCE: (u64, u64, u64) = (0, 4, 0);

/// The first lab host version that can judge coding submissions.
const JUDGE_SINCE: (u64, u64, u64) = (0, 5, 0);

/// Whether a lab host version is too old to judge code.
fn too_old_to_judge(version: &str) -> bool {
    !matches!(parse_version(version), Some(v) if v >= JUDGE_SINCE)
}

/// After a failed judge call: say so plainly when the lab host is simply too old to have one.
pub async fn judge_version_hint(state: &AppState, id: i64) -> Option<String> {
    let row = lab_store::get(&state.pool, id).await.ok()?;
    let health = state.labs().client(&row).ok()?.health().await.ok()?;
    too_old_to_judge(&health.version).then(|| {
        format!(
            "the lab host {} runs version {}; coding challenges need 0.5.0 or later",
            row.name, health.version
        )
    })
}

/// Parses `major.minor.patch`, ignoring anything after the patch number (`0.4.0-rc1`).
fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.split('.');
    let number = |p: Option<&str>| {
        p?.chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse()
            .ok()
    };
    Some((
        number(parts.next())?,
        number(parts.next())?,
        number(parts.next())?,
    ))
}

/// A lab host that can hand out the flags of a run and start a Verifier. An older one would
/// ignore them and start an instance without its flag, so it is refused up front.
pub async fn require_flag_support(state: &AppState, id: i64) -> Result<(), ApiError> {
    let row = lab_store::get(&state.pool, id).await?;
    let client = state
        .labs()
        .client(&row)
        .map_err(|_| ApiError::Unavailable("the lab host cannot be reached".into()))?;
    let health = client
        .health()
        .await
        .map_err(|_| ApiError::Unavailable("the lab host cannot be reached".into()))?;
    match parse_version(&health.version) {
        Some(v) if v >= FLAGS_SINCE => Ok(()),
        _ => Err(ApiError::Unavailable(format!(
            "the lab host {} runs version {}; this challenge needs 0.4.0 or later",
            row.name, health.version
        ))),
    }
}

/// Asks every enabled lab host how it is and remembers the answer, so the admin pages and
/// placement have it without calling out themselves. Called by the reaper.
pub async fn refresh_health(state: &AppState) {
    let Ok(rows) = lab_store::enabled(&state.pool).await else {
        return;
    };
    for row in rows {
        check_row(state, &row).await;
        pull_log(state, row.id).await;
    }
    // Fold old samples about every ten minutes.
    static LAST_CLEANUP: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    let now = state.now();
    let last = LAST_CLEANUP.load(std::sync::atomic::Ordering::Relaxed);
    if now - last >= 600 {
        LAST_CLEANUP.store(now, std::sync::atomic::Ordering::Relaxed);
        if let Err(e) = crate::lab_health::cleanup(&state.pool, now).await {
            tracing::warn!("lab host sample cleanup: {e:?}");
        }
        if let Err(e) = sqlx::query("DELETE FROM lab_host_log WHERE at < ?")
            .bind(now - LAB_LOG_KEEP_SECS)
            .execute(&state.pool)
            .await
        {
            tracing::warn!("lab host log cleanup: {e}");
        }
    }
}

/// How long the lab hosts' log lines are kept here: 30 days.
const LAB_LOG_KEEP_SECS: i64 = 30 * 86_400;

/// Copies the lab host's own log (what it created, injected, removed) into the platform, so it
/// outlives the host's short in memory list and reaches the SIEM. Only asked of a host whose last
/// check passed, and with a short timeout, so a host that is down never holds the caller up.
async fn pull_log(state: &AppState, id: i64) {
    let Ok(row) = lab_store::get(&state.pool, id).await else {
        return;
    };
    if row.last_error.is_some() || row.last_ok_at.is_none() {
        return;
    }
    let Ok(client) = state.labs().client(&row) else {
        return;
    };
    let Ok(Ok(lines)) =
        tokio::time::timeout(std::time::Duration::from_secs(5), client.log()).await
    else {
        return;
    };
    // The host lists the newest first; stored oldest first, so ids follow time.
    for line in lines.iter().rev() {
        let stored = sqlx::query(
            "INSERT OR IGNORE INTO lab_host_log (lab_host_id, at, action, name, detail) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(line.at)
        .bind(&line.action)
        .bind(&line.name)
        .bind(&line.detail)
        .execute(&state.pool)
        .await;
        if let Err(e) = stored {
            tracing::warn!("storing a lab host log line: {e}");
            return;
        }
    }
}

/// Checks one lab host now, after its guard refused a start, so placement sees it at once.
pub async fn refresh_one(state: &AppState, id: i64) -> Result<(), ApiError> {
    let row = lab_store::get(&state.pool, id).await?;
    check_row(state, &row).await;
    Ok(())
}

async fn check_row(state: &AppState, row: &LabHostRow) {
    let Ok(client) = state.labs().client(row) else {
        return;
    };
    let health = client.health().await;
    let error = health.as_ref().err().map(|e| e.to_string());
    let _ = lab_store::record_check(&state.pool, row.id, state.now(), error.as_deref()).await;
    if row.last_error.is_some() && health.is_ok() {
        let settled = crate::instances::resync_lab_host(state, row.id).await;
        tracing::info!(
            "lab host {} answers again; {settled} run(s) settled",
            row.id
        );
    }
    if let Ok(h) = &health {
        let _ = lab_store::record_vpn(&state.pool, row.id, h.vpn.as_ref(), h.vpn_only).await;
        let _ = lab_store::record_health(&state.pool, row.id, h).await;
    }
    if let Err(e) = crate::lab_health::after_check(state, row, health.as_ref().ok()).await {
        tracing::warn!("lab host {} health record: {e:?}", row.id);
    }
}

/// Every VPN of an event is full: the organizers hear of it (once per condition).
pub async fn all_hosts_full(state: &AppState, event: &crate::event_store::EventRow) {
    if let Err(e) = crate::lab_health::all_hosts_full(state, event).await {
        tracing::warn!("all_hosts_full alert for event {}: {e:?}", event.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number_and_ignore_a_suffix() {
        assert_eq!(parse_version("0.4.0"), Some((0, 4, 0)));
        assert_eq!(parse_version("0.10.2-rc1"), Some((0, 10, 2)));
        assert!(parse_version("0.3.9") < Some(FLAGS_SINCE));
        assert!(parse_version("0.4.0") >= Some(FLAGS_SINCE));
        assert!(too_old_to_judge("0.4.0") && too_old_to_judge("nonsense"));
        assert!(
            !too_old_to_judge("0.5.0")
                && !too_old_to_judge("0.5.1-rc1")
                && !too_old_to_judge("1.0.0")
        );
        assert!(parse_version("1.0.0") >= Some(FLAGS_SINCE));
        assert_eq!(parse_version("dev"), None);
        assert_eq!(parse_version("0.4"), None);
    }
}
