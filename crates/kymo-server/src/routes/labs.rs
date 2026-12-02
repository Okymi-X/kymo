//! Lab hosts, for admins: add one, check it, see what it runs, clean it up, and choose which
//! one an event uses. The token is accepted here and never returned.

use std::collections::HashSet;
use std::time::Instant;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::{Require, needs};
use crate::challenge_store::ChallengeRow;
use crate::error::ApiError;
use crate::lab_store::{self as store, LabFields, LabHostRow};
use crate::state::AppState;
use crate::{event_store, instance_store, labs, monitor_store};

#[derive(Deserialize)]
pub struct CreateBody {
    name: String,
    api_url: String,
    token: String,
    #[serde(default)]
    fingerprint: String,
    public_host: String,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Deserialize)]
pub struct UpdateBody {
    name: Option<String>,
    api_url: Option<String>,
    /// Left out or empty keeps the stored token.
    token: Option<String>,
    /// Empty removes the pin.
    fingerprint: Option<String>,
    public_host: Option<String>,
    enabled: Option<bool>,
    /// What this host can run, matched against a challenge's required tag.
    tags: Option<Vec<String>>,
    /// Draining, guard, headroom, capacity basis, critical alert and settle time.
    settings: Option<store::GuardSettings>,
}

async fn show(state: &AppState, row: LabHostRow) -> Result<Value, ApiError> {
    let (events, live) = store::counts(&state.pool, row.id).await?;
    serde_json::to_value(row.out(events, live)).map_err(|_| ApiError::Internal)
}

pub async fn list(
    _: Require<needs::ManageSettings>,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    let mut out = Vec::new();
    for row in store::list(&state.pool).await? {
        out.push(show(&state, row).await?);
    }
    Ok(Json(json!({ "labs": out })))
}

/// The lab hosts for the monitor's tab: what each machine is doing, not how to reach it. The
/// address and the certificate fingerprint stay with whoever manages the settings.
pub async fn monitor_list(
    _: Require<needs::Monitor>,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    let mut out = Vec::new();
    for row in store::list(&state.pool).await? {
        let mut one = show(&state, row).await?;
        if let Some(fields) = one.as_object_mut() {
            for key in ["api_url", "fingerprint"] {
                fields.remove(key);
            }
        }
        out.push(one);
    }
    Ok(Json(json!({ "labs": out })))
}

/// Words for a connection failure that tell an operator what to change.
fn explain(error: &str) -> String {
    if error.contains("certificate") || error.contains("UnknownIssuer") {
        format!(
            "{error}. A lab host installed with the installer has a self-signed certificate: paste the fingerprint it printed (kymo-lab fingerprint)."
        )
    } else {
        error.to_owned()
    }
}

/// Asks the lab host for its health and what it will run, and remembers the answer.
async fn check(state: &AppState, row: &LabHostRow) -> Result<Value, ApiError> {
    let client = state.labs().client(row)?;
    let started = Instant::now();
    let result = client.health().await;
    let ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
    match result {
        Ok(health) => {
            let artifacts = client.artifacts().await.unwrap_or_default();
            store::record_check(&state.pool, row.id, state.now(), None).await?;
            store::record_vpn(&state.pool, row.id, health.vpn.as_ref(), health.vpn_only).await?;
            store::record_health(&state.pool, row.id, &health).await?;
            let mut notes = Vec::new();
            if health.mode == "manifest" && artifacts.is_empty() {
                notes.push("This lab host is in manifest mode and has no manifests, so it will refuse every start. Add manifest files on the lab host.".to_owned());
            }
            if row.api_url.starts_with("http://") {
                notes.push("This connection is not encrypted: the token and instance details cross the network in clear text.".to_owned());
            }
            Ok(
                json!({ "ok": true, "ms": ms, "health": health, "artifacts": artifacts, "notes": notes }),
            )
        }
        Err(e) => {
            let message = explain(&e.to_string());
            store::record_check(&state.pool, row.id, state.now(), Some(&message)).await?;
            Ok(json!({ "ok": false, "ms": ms, "error": message }))
        }
    }
}

pub async fn create(
    who: Require<needs::ManageSettings>,
    State(state): State<AppState>,
    Json(body): Json<CreateBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let name = store::check_name(&body.name)?;
    let url = store::check_url(&body.api_url)?;
    let token = store::check_token(&body.token)?;
    let fingerprint = store::check_fingerprint(&body.fingerprint)?;
    if fingerprint.is_some() && !url.starts_with("https://") {
        return Err(ApiError::BadRequest(
            "a pinned fingerprint needs an https:// URL".into(),
        ));
    }
    let host = store::check_host(&body.public_host)?;
    let tags = store::check_tags(&body.tags)?;
    let id = store::insert(
        &state.pool,
        &name,
        &url,
        &token,
        fingerprint.as_deref(),
        &host,
        state.now(),
    )
    .await?;
    if !tags.is_empty() {
        store::update(
            &state.pool,
            id,
            &LabFields {
                tags: Some(body.tags.clone()),
                ..LabFields::default()
            },
        )
        .await?;
    }
    monitor_store::audit(
        &state.pool,
        state.now(),
        Some(&who.0),
        "lab_create",
        "lab_host",
        id,
        &format!("{name} {url}"),
    )
    .await?;
    let row = store::get(&state.pool, id).await?;
    // Saved even if it cannot be reached yet: the answer says why, and it can be fixed in place.
    let checked = check(&state, &row).await?;
    let row = store::get(&state.pool, id).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "lab": show(&state, row).await?, "check": checked })),
    ))
}

pub async fn update(
    who: Require<needs::ManageSettings>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<UpdateBody>,
) -> Result<Json<Value>, ApiError> {
    let fields = LabFields {
        name: body.name,
        api_url: body.api_url,
        token: body.token,
        fingerprint: body.fingerprint,
        public_host: body.public_host,
        enabled: body.enabled,
        tags: body.tags,
        settings: body.settings,
    };
    store::update(&state.pool, id, &fields).await?;
    state.labs().forget(id);
    monitor_store::audit(
        &state.pool,
        state.now(),
        Some(&who.0),
        "lab_update",
        "lab_host",
        id,
        "",
    )
    .await?;
    Ok(Json(
        json!({ "lab": show(&state, store::get(&state.pool, id).await?).await? }),
    ))
}

pub async fn delete(
    who: Require<needs::ManageSettings>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let _guard = state.write_lock.lock().await;
    let row = store::get(&state.pool, id).await?;
    store::delete(&state.pool, id).await?;
    state.labs().forget(id);
    monitor_store::audit(
        &state.pool,
        state.now(),
        Some(&who.0),
        "lab_delete",
        "lab_host",
        id,
        &row.name,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn test(
    _: Require<needs::ManageSettings>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let row = store::get(&state.pool, id).await?;
    Ok(Json(check(&state, &row).await?))
}

/// The lab hosts a challenge may run on, for the challenge editor: names only, no addresses or
/// tokens, and open to whoever may edit challenges (the full list needs the settings permission).
pub async fn choices(
    _: Require<needs::ManageChallenges>,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    let labs: Vec<Value> = store::list(&state.pool)
        .await?
        .into_iter()
        .map(|r| json!({ "id": r.id, "name": r.name, "enabled": r.enabled, "tags": r.tag_list() }))
        .collect();
    Ok(Json(json!({ "labs": labs })))
}

/// What one lab host will run, so the challenge editor can offer its artifacts and show the
/// runtime of each (container, virtual machine). An unreachable lab host answers `ok: false`
/// with the reason, so the editor can say so instead of failing.
pub async fn artifacts(
    _: Require<needs::ManageChallenges>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let row = store::get(&state.pool, id).await?;
    let client = state.labs().client(&row)?;
    let health = match client.health().await {
        Ok(h) => h,
        Err(e) => {
            return Ok(Json(
                json!({ "ok": false, "error": explain(&e.to_string()) }),
            ));
        }
    };
    let artifacts = client.artifacts().await.unwrap_or_default();
    Ok(Json(json!({
        "ok": true,
        "mode": health.mode,
        "runtime": health.runtime,
        "runtimes": health.runtimes,
        "accel": health.accel,
        "artifacts": artifacts,
    })))
}

/// What the lab host is running, with a flag for each instance the platform does not know.
pub async fn instances(
    _: Require<needs::ManageSettings>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let row = store::get(&state.pool, id).await?;
    let client = state.labs().client(&row)?;
    let listed = client
        .instances()
        .await
        .map_err(|e| ApiError::Unavailable(explain(&e.to_string())))?;
    let tag = crate::run_tag::tag(&state.pool).await?;
    let wanted: HashSet<String> = crate::run_tag::owned(
        &tag,
        instance_store::live(&state.pool)
            .await?
            .into_iter()
            .filter(|r| r.lab_host_id == Some(id))
            .map(|r| r.id),
    );
    let list: Vec<Value> = listed
        .into_iter()
        .map(|i| {
            let known = wanted.contains(&i.instance_id);
            // Another platform sharing this lab host: not ours to judge or remove.
            let other = !crate::run_tag::is_ours(&tag, &i.instance_id);
            let mut v = serde_json::to_value(i).unwrap_or(Value::Null);
            v["known"] = json!(known || other);
            v["other_platform"] = json!(other);
            v
        })
        .collect();
    Ok(Json(json!({ "instances": list })))
}

/// A virtual machine's console on a lab host, as a PNG, for an organizer working out why a
/// machine does not answer (stuck at a prompt, no network). The lab host's API is not reachable
/// from a browser; the platform asks for it.
pub async fn screen(
    _: Require<needs::ManageSettings>,
    State(state): State<AppState>,
    Path((id, name)): Path<(i64, String)>,
) -> Result<axum::response::Response, ApiError> {
    use axum::http::{HeaderValue, header};
    use axum::response::IntoResponse;
    let row = store::get(&state.pool, id).await?;
    let client = state.labs().client(&row)?;
    let png = client
        .screen(&name)
        .await
        .map_err(|e| ApiError::Unavailable(explain(&e.to_string())))?;
    let mut response = png.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Ok(response)
}

/// Tells the lab host to drop everything the platform no longer lists.
pub async fn reconcile(
    who: Require<needs::ManageSettings>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let row = store::get(&state.pool, id).await?;
    let client = state.labs().client(&row)?;
    let _guard = state.write_lock.lock().await;
    let tag = crate::run_tag::tag(&state.pool).await?;
    let keep: Vec<String> = crate::run_tag::owned(
        &tag,
        instance_store::live(&state.pool)
            .await?
            .into_iter()
            .filter(|r| r.lab_host_id == Some(id))
            .map(|r| r.id),
    )
    .into_iter()
    .collect();
    let removed = client
        // No grace: the write lock is held, so no start can add a run while this goes on, and the
        // list above already includes every start that is under way. Only this platform's own
        // instances are considered: another platform may share the lab host.
        .reconcile(keep, Some(0), Some(crate::run_tag::prefix(&tag)))
        .await
        .map_err(|e| ApiError::Unavailable(explain(&e.to_string())))?;
    monitor_store::audit(
        &state.pool,
        state.now(),
        Some(&who.0),
        "lab_reconcile",
        "lab_host",
        id,
        &format!("{} removed", removed.len()),
    )
    .await?;
    Ok(Json(json!({ "removed": removed })))
}

#[derive(Deserialize)]
pub struct EventLabBody {
    /// The lab host to use, or null for this machine's own runtime.
    lab_host_id: Option<i64>,
    /// Set together with the lab host, because the two must agree: the VPN needs a gateway where
    /// the event lives, and a VPN-only lab host refuses published ports. Left out keeps the mode.
    #[serde(default)]
    network_mode: Option<String>,
}

/// Chooses where an event's instances run. Not while instances are running, because their
/// players were told one address and a stop would go to the wrong machine.
pub async fn set_event_lab(
    who: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<EventLabBody>,
) -> Result<Json<Value>, ApiError> {
    let event = event_store::by_id(&state.pool, id).await?;
    if let Some(lab) = body.lab_host_id {
        let row = labs::usable(&state, lab).await.map_err(|e| match e {
            ApiError::NotFound => ApiError::BadRequest("that lab host does not exist".into()),
            other => other,
        })?;
        let _ = row;
    }
    // The event's network mode must work on its new home: a gateway for the VPN, and published
    // ports only where the lab host allows them.
    let mode = body
        .network_mode
        .clone()
        .unwrap_or_else(|| event.network_mode.clone());
    if !event_store::NETWORK_MODES.contains(&mode.as_str()) {
        return Err(ApiError::BadRequest("mode is published or vpn".into()));
    }
    crate::vpn::check_mode(&state, body.lab_host_id, &mode).await?;
    if event.network_mode != mode {
        crate::vpn::check_overrides(&state, id, &mode).await?;
    }
    if event.lab_host_id != body.lab_host_id || event.network_mode != mode {
        let _guard = state.write_lock.lock().await;
        let live: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM instance WHERE event_id = ? AND state IN ('starting', 'running')",
        )
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
        if live > 0 {
            return Err(ApiError::Conflict(
                "stop the running instances before moving the event to another lab host".into(),
            ));
        }
        event_store::set_lab_host(&state.pool, id, body.lab_host_id).await?;
        if event.network_mode != mode {
            event_store::set_network_mode(&state.pool, id, &mode).await?;
        }
        monitor_store::audit(
            &state.pool,
            state.now(),
            Some(&who.0),
            "event_lab",
            "event",
            id,
            &body
                .lab_host_id
                .map_or_else(|| "this server".to_owned(), |id| format!("lab host {id}")),
        )
        .await?;
    }
    Ok(Json(
        json!({ "event_id": id, "lab_host_id": body.lab_host_id, "network_mode": mode }),
    ))
}

#[derive(Deserialize)]
pub struct ChallengeLabBody {
    lab_host_id: Option<i64>,
}

/// Chooses where one challenge's instances run, overriding the event's host; none follows the
/// event again. The event's network mode must work there, and not while its instances run.
pub async fn set_challenge_lab(
    who: Require<needs::ManageChallenges>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<ChallengeLabBody>,
) -> Result<Json<Value>, ApiError> {
    let challenge = crate::challenge_store::challenge_by_id(&state.pool, id).await?;
    let event = event_store::by_id(&state.pool, challenge.event_id).await?;
    if event.kind != "jeopardy" {
        return Err(ApiError::Conflict(
            "only Jeopardy events have challenge instances".into(),
        ));
    }
    if let Some(lab) = body.lab_host_id {
        labs::usable(&state, lab).await.map_err(|e| match e {
            ApiError::NotFound => ApiError::BadRequest("that lab host does not exist".into()),
            other => other,
        })?;
    }
    crate::vpn::check_mode(
        &state,
        body.lab_host_id.or(event.lab_host_id),
        &event.network_mode,
    )
    .await?;
    if challenge.lab_host_id != body.lab_host_id {
        let _guard = state.write_lock.lock().await;
        let live: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM instance WHERE challenge_id = ? AND state IN ('starting', 'running')",
        )
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
        if live > 0 {
            return Err(ApiError::Conflict(
                "stop this challenge's running instances before moving it to another lab host"
                    .into(),
            ));
        }
        crate::challenge_store::set_lab_host(&state.pool, id, body.lab_host_id).await?;
        monitor_store::audit(
            &state.pool,
            state.now(),
            Some(&who.0),
            "challenge_lab",
            "challenge",
            id,
            &body
                .lab_host_id
                .map_or_else(|| "this server".to_owned(), |id| format!("lab host {id}")),
        )
        .await?;
    }
    Ok(Json(
        json!({ "challenge_id": id, "lab_host_id": body.lab_host_id }),
    ))
}

#[derive(Deserialize)]
pub struct LabHostsBody {
    /// `single`, `load_balance` or `fill_first`.
    placement: String,
    /// The set, in order. Ignored for `single`, which uses the event's own lab host.
    #[serde(default)]
    lab_hosts: Vec<i64>,
    #[serde(default = "default_fill")]
    fill_threshold_pct: i64,
    /// `dedicated` or `shared`.
    #[serde(default = "dedicated")]
    instance_mode: String,
    #[serde(default = "yes")]
    host_switching: bool,
    #[serde(default = "one")]
    expected_instances_per_player: i64,
    #[serde(default = "yes")]
    stop_on_solve: bool,
}

fn default_fill() -> i64 {
    80
}

fn yes() -> bool {
    true
}

fn one() -> i64 {
    1
}

fn dedicated() -> String {
    "dedicated".into()
}

/// The most hosts one event spreads over.
const MAX_POOL: usize = 16;

/// An event's lab hosts with how full each one is, for the organizer.
pub async fn event_lab_hosts(
    _: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let event = event_store::by_id(&state.pool, id).await?;
    Ok(Json(lab_hosts_out(&state, &event).await?))
}

async fn lab_hosts_out(state: &AppState, event: &event_store::EventRow) -> Result<Value, ApiError> {
    let hosts = crate::placement::pool(state, event).await?;
    // The player's username, or the team's name: an organizer reads names, not numbers.
    let assignments: Vec<(String, i64, i64, bool, Option<String>)> = sqlx::query_as(
        "SELECT a.scorer_kind, a.scorer_id, a.lab_host_id, a.used, \
         CASE a.scorer_kind WHEN 'team' THEN (SELECT t.name FROM player_team t WHERE t.id = a.scorer_id) \
         ELSE (SELECT u.username FROM user u WHERE u.id = a.scorer_id) END \
         FROM event_host_assignment a WHERE a.event_id = ? ORDER BY a.assigned_at",
    )
    .bind(event.id)
    .fetch_all(&state.pool)
    .await?;
    Ok(json!({
        "event_id": event.id,
        "placement": event.placement,
        "fill_threshold_pct": event.fill_threshold_pct,
        "instance_mode": event.instance_mode,
        "host_switching": event.host_switching,
        "expected_instances_per_player": event.expected_instances_per_player,
        "stop_on_solve": event.stop_on_solve,
        "shared_allowed": event.kind == "jeopardy",
        "hosts": hosts,
        "assignments": assignments.iter().map(|(kind, id, host, used, name)| json!({
            "scorer": format!("{kind}:{id}"),
            "name": name.clone().unwrap_or_else(|| format!("{kind} {id}")),
            "lab_host_id": host,
            "used": used,
        })).collect::<Vec<_>>(),
    }))
}

async fn live_in_event(state: &AppState, id: i64) -> Result<i64, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT COUNT(*) FROM instance WHERE event_id = ? AND state IN ('starting', 'running')",
    )
    .bind(id)
    .fetch_one(&state.pool)
    .await?)
}

/// Sets an event's lab hosts, how participants are spread over them and whether instances are
/// shared. The set, the placement and the instance mode change only while none of the event's
/// instances run: a participant's VPN profile and lab network belong to their host.
pub async fn set_event_lab_hosts(
    who: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<LabHostsBody>,
) -> Result<Json<Value>, ApiError> {
    let event = event_store::by_id(&state.pool, id).await?;
    if event.state == "archived" {
        return Err(ApiError::Conflict("an archived event cannot change".into()));
    }
    if !event_store::PLACEMENTS.contains(&body.placement.as_str()) {
        return Err(ApiError::BadRequest(
            "placement is single, load_balance or fill_first".into(),
        ));
    }
    if !event_store::INSTANCE_MODES.contains(&body.instance_mode.as_str()) {
        return Err(ApiError::BadRequest(
            "the instance mode is dedicated or shared".into(),
        ));
    }
    if body.instance_mode == "shared" && event.kind != "jeopardy" {
        return Err(ApiError::BadRequest(
            "a tournament gives each side instances of its own: shared is not offered".into(),
        ));
    }
    if !(1..=100).contains(&body.fill_threshold_pct) {
        return Err(ApiError::BadRequest(
            "the fill threshold is 1 to 100 percent".into(),
        ));
    }
    if !(1..=20).contains(&body.expected_instances_per_player) {
        return Err(ApiError::BadRequest(
            "the expected instances per player are 1 to 20".into(),
        ));
    }
    let hosts: Vec<i64> = if body.placement == "single" {
        Vec::new()
    } else {
        body.lab_hosts.clone()
    };
    if body.placement != "single" && hosts.is_empty() {
        return Err(ApiError::BadRequest(
            "choose at least one lab host: this server works only with single".into(),
        ));
    }
    if hosts.len() > MAX_POOL {
        return Err(ApiError::BadRequest(format!(
            "an event uses at most {MAX_POOL} lab hosts"
        )));
    }
    if hosts.iter().collect::<HashSet<_>>().len() != hosts.len() {
        return Err(ApiError::BadRequest(
            "a lab host is in the set only once".into(),
        ));
    }
    for host in &hosts {
        store::get(&state.pool, *host).await.map_err(|e| match e {
            ApiError::NotFound => ApiError::BadRequest("that lab host does not exist".into()),
            other => other,
        })?;
        // The event's network mode must work on every host: a gateway for the VPN, and
        // published ports only where a host allows them.
        crate::vpn::check_mode(&state, Some(*host), &event.network_mode).await?;
    }
    let _guard = state.write_lock.lock().await;
    let old_hosts = event_store::lab_pool(&state.pool, id).await?;
    let structural = body.placement != event.placement
        || body.instance_mode != event.instance_mode
        || (body.placement != "single" && hosts != old_hosts);
    if structural && live_in_event(&state, id).await? > 0 {
        return Err(ApiError::Conflict(
            "instances of this event are running: stop them before changing its lab hosts, placement or instance mode".into(),
        ));
    }
    event_store::set_lab_hosts(
        &state.pool,
        id,
        &event_store::LabHosts {
            placement: &body.placement,
            fill_threshold_pct: body.fill_threshold_pct,
            instance_mode: &body.instance_mode,
            host_switching: body.host_switching,
            expected_instances_per_player: body.expected_instances_per_player,
            stop_on_solve: body.stop_on_solve,
            hosts: &hosts,
        },
    )
    .await?;
    if body.placement == "single" {
        sqlx::query("DELETE FROM event_host_assignment WHERE event_id = ?")
            .bind(id)
            .execute(&state.pool)
            .await?;
    }
    monitor_store::audit(
        &state.pool,
        state.now(),
        Some(&who.0),
        "event_lab_hosts",
        "event",
        id,
        &format!(
            "placement={} hosts={:?} fill={} mode={} switching={} expected={} stop_on_solve={}",
            body.placement,
            hosts,
            body.fill_threshold_pct,
            body.instance_mode,
            body.host_switching,
            body.expected_instances_per_player,
            body.stop_on_solve
        ),
    )
    .await?;
    drop(_guard);
    let event = event_store::by_id(&state.pool, id).await?;
    // A host added to a VPN event gets its gateway now, not at the next maintenance sync.
    if event.network_mode == "vpn" {
        crate::vpn::sync_event(&state, id).await;
    }
    Ok(Json(lab_hosts_out(&state, &event).await?))
}

#[derive(Deserialize)]
pub struct AssignBody {
    lab_host_id: i64,
}

/// `user:7` or `team:3`.
fn parse_scorer(text: &str) -> Result<crate::jeopardy_store::Scorer, ApiError> {
    use crate::jeopardy_store::Scorer;
    let bad = || ApiError::BadRequest("the participant is user:<id> or team:<id>".into());
    let (kind, id) = text.split_once(':').ok_or_else(bad)?;
    let id: i64 = id.parse().map_err(|_| bad())?;
    match kind {
        "user" => Ok(Scorer::User(id)),
        "team" => Ok(Scorer::Team(id)),
        _ => Err(bad()),
    }
}

/// Assigns or moves one participant. The same rules as a player's own switch hold, except that
/// an organizer may place them on a host that is full or drained.
pub async fn set_assignment(
    who: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Path((id, scorer)): Path<(i64, String)>,
    Json(body): Json<AssignBody>,
) -> Result<Json<Value>, ApiError> {
    let event = event_store::by_id(&state.pool, id).await?;
    let scorer = parse_scorer(&scorer)?;
    let team_event = event.mode == "team";
    if team_event != matches!(scorer, crate::jeopardy_store::Scorer::Team(_)) {
        return Err(ApiError::BadRequest(if team_event {
            "this is a team event: assign the team".into()
        } else {
            "this is a solo event: assign the player".into()
        }));
    }
    let registered: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM event_participant WHERE event_id = ? AND (user_id = ? OR team_id = ?)",
    )
    .bind(id)
    .bind(matches!(scorer, crate::jeopardy_store::Scorer::User(_)).then_some(scorer.id()))
    .bind(matches!(scorer, crate::jeopardy_store::Scorer::Team(_)).then_some(scorer.id()))
    .fetch_optional(&state.pool)
    .await?;
    if registered.is_none() {
        return Err(ApiError::NotFound);
    }
    crate::placement::switch(
        &state,
        &event,
        scorer,
        body.lab_host_id,
        crate::placement::Mover::Organizer {
            user_id: who.0.user_id,
            role: who.0.role.as_str(),
        },
    )
    .await?;
    Ok(Json(lab_hosts_out(&state, &event).await?))
}

#[derive(Deserialize)]
pub struct PlacementBody {
    /// A tag the lab host must have; empty or null for any host.
    #[serde(default)]
    requires_tag: Option<String>,
    #[serde(default)]
    shareable: bool,
    #[serde(default)]
    max_users_per_instance: Option<i64>,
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
pub async fn set_challenge_placement(
    who: Require<needs::ManageChallenges>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<PlacementBody>,
) -> Result<Json<Value>, ApiError> {
    let challenge = crate::challenge_store::challenge_by_id(&state.pool, id).await?;
    let tag = match body.requires_tag.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(t) => Some(store::check_tag(t)?),
    };
    if body.shareable
        && let Some(reason) = not_shareable(&challenge)
    {
        return Err(ApiError::BadRequest(reason.into()));
    }
    if body
        .max_users_per_instance
        .is_some_and(|n| !(1..=10_000).contains(&n))
    {
        return Err(ApiError::BadRequest(
            "the users per instance are 1 to 10000".into(),
        ));
    }
    {
        let _guard = state.write_lock.lock().await;
        let live: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM instance WHERE challenge_id = ? AND state IN ('starting', 'running')",
        )
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
        let changes = tag != challenge.requires_tag || body.shareable != challenge.shareable;
        if changes && live > 0 {
            return Err(ApiError::Conflict(
                "stop this challenge's running instances first".into(),
            ));
        }
        crate::challenge_store::set_placement(
            &state.pool,
            id,
            tag.as_deref(),
            body.shareable,
            body.max_users_per_instance,
        )
        .await?;
    }
    monitor_store::audit(
        &state.pool,
        state.now(),
        Some(&who.0),
        "challenge_placement",
        "challenge",
        id,
        &format!(
            "tag={} shareable={} max_users={:?}",
            tag.as_deref().unwrap_or("-"),
            body.shareable,
            body.max_users_per_instance
        ),
    )
    .await?;
    let event = event_store::by_id(&state.pool, challenge.event_id).await?;
    let challenge = crate::challenge_store::challenge_by_id(&state.pool, id).await?;
    Ok(Json(json!({
        "challenge_id": id,
        "requires_tag": challenge.requires_tag,
        "shareable": challenge.shareable,
        "max_users_per_instance": challenge.max_users_per_instance,
        "pin_notice": crate::placement::pin_applies(&state, &event, &challenge).await.ok()
            .filter(|applies| !applies && challenge.lab_host_id.is_some())
            .map(|_| "this challenge is pinned to a lab host that is not one of the event's: the pin is kept but not used"),
        "dedicated_because": crate::instances::dedicated_because(&event, &challenge),
    })))
}

#[derive(Deserialize)]
pub struct HistoryQuery {
    from: Option<i64>,
    to: Option<i64>,
    /// 0 for raw samples, 300 for 5 minute averages; left out picks by the range.
    step: Option<i64>,
}

/// A lab host's health over time, with its guard and critical lines and the moments its guard
/// switched or it went down, for the monitor's charts.
pub async fn health_history(
    _: Require<needs::Monitor>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::extract::Query(q): axum::extract::Query<HistoryQuery>,
) -> Result<Json<Value>, ApiError> {
    let row = store::get(&state.pool, id).await?;
    let now = state.now();
    let to = q.to.unwrap_or(now);
    let from = q.from.unwrap_or(to - 6 * 3600);
    if from > to || to - from > crate::lab_health::AVERAGE_KEEP_SECS {
        return Err(ApiError::BadRequest(
            "the range is at most 30 days, from before to".into(),
        ));
    }
    let (step, points) = crate::lab_health::history(&state.pool, id, from, to, q.step, now).await?;
    let markers = crate::lab_health::markers(&points);
    Ok(Json(json!({
        "lab_host_id": id,
        "name": row.name,
        "from": from,
        "to": to,
        "step": step,
        "guard_pct": row.guard_pct,
        "alert_critical_pct": row.alert_critical_pct,
        "points": points,
        "markers": markers,
        "health": row.health(),
    })))
}
