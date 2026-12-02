//! Which lab host a participant uses in an event that spreads players over several.
//!
//! A participant (a player, or a team in a team event) is given one host when they join an
//! event that has instance challenges or the private VPN, and keeps it. Until they have
//! downloaded a VPN profile or started an instance the platform may move them silently (the host
//! was drained, went down or reached its guard); after that only the participant or an organizer
//! moves them. Every start uses the assigned host. A challenge that needs a tag the host lacks is
//! refused there, so tagged challenges belong on hosts every player can reach.
//!
//! Failover: a participant whose host was switched off or stopped answering is handed over to
//! an eligible host the next time the platform looks them up, even after they used it. A host
//! that is down takes their runs with it (marked failed, so the start is not spent); a host that
//! was only switched off keeps them running, and the handover waits until they are stopped.
//! The old VPN profile is revoked and the player told to download the new one.
//!
//! Eligible hosts are in the event's set, switched on and enabled for placement, answering, not
//! at their guard. `load_balance` takes the least full (ties to fewer assigned players),
//! `fill_first` the first in the organizer's order below the event's threshold, or the least full
//! when all are past it. At join nobody runs anything yet, so placed players who have started
//! nothing count as the event's average instance memory times the instances a player is
//! expected to run.

use serde::Serialize;
use serde_json::{Value, json};

use crate::challenge_store::ChallengeRow;
use crate::error::ApiError;
use crate::event_store::{self, EventRow};
use crate::jeopardy_store::Scorer;
use crate::lab_store::{self, LabHostRow};
use crate::state::AppState;

/// What one host has and what is expected of it, as placement counts it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Load {
    /// What the host itself reported (or its slot count for an older host).
    pub fullness: u32,
    /// Usable memory (total minus headroom), when the host reports memory.
    pub usable_mb: Option<i64>,
    /// Real use plus what is starting, as last reported.
    pub mem_used_mb: i64,
    pub instances: i64,
    pub max_instances: i64,
    /// Participants placed here who run nothing yet.
    pub idle: i64,
    /// Expected memory and instances of each of them.
    pub per_player_mb: i64,
    pub per_player_instances: i64,
}

fn pct_up(used: i64, total: i64) -> u32 {
    if total <= 0 {
        return 0;
    }
    let pct = (used.max(0).saturating_mul(100) + total - 1) / total;
    u32::try_from(pct.min(100)).unwrap_or(100)
}

/// Fullness with the placed but idle participants added at their expected load.
pub fn projected(l: &Load) -> u32 {
    let memory = l.usable_mb.map_or(0, |usable| {
        pct_up(
            l.mem_used_mb
                .saturating_add(l.idle.saturating_mul(l.per_player_mb)),
            usable,
        )
    });
    let slots = pct_up(
        l.instances
            .saturating_add(l.idle.saturating_mul(l.per_player_instances)),
        l.max_instances,
    );
    l.fullness.max(memory).max(slots)
}

/// A host as the chooser sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub id: i64,
    pub eligible: bool,
    pub percent: u32,
    /// Participants of the event placed there.
    pub assigned: i64,
    /// Has every tag the event's instance challenges ask for, so nothing a player opens is refused.
    pub capable: bool,
}

/// The host a participant is given, among `hosts` in the organizer's order. None when no host
/// is eligible.
pub fn choose(placement: &str, fill_threshold: u32, hosts: &[Choice]) -> Option<i64> {
    let open: Vec<&Choice> = hosts.iter().filter(|h| h.eligible).collect();
    // A host that cannot run every kind of challenge of the event would refuse some of what its
    // players open, so hosts that can come first. Only when none can does a player go to one that
    // cannot, rather than to nowhere.
    let capable: Vec<&Choice> = open.iter().copied().filter(|h| h.capable).collect();
    let open = if capable.is_empty() { open } else { capable };
    // `min_by_key` keeps the first of equals, so a full tie goes to the earlier host.
    let least = || {
        open.iter()
            .min_by_key(|h| (h.percent, h.assigned))
            .map(|h| h.id)
    };
    match placement {
        "fill_first" => open
            .iter()
            .find(|h| h.percent < fill_threshold)
            .map(|h| h.id)
            .or_else(least),
        _ => least(),
    }
}

/// One host of an event, for the organizer's page and the participant's choice.
#[derive(Debug, Clone, Serialize)]
pub struct PoolHost {
    pub id: i64,
    pub name: String,
    pub tags: Vec<String>,
    pub enabled: bool,
    pub placement_enabled: bool,
    /// Answered the last health check.
    pub healthy: bool,
    pub guard_pct: Option<i64>,
    pub guard_active: bool,
    /// What the host reported, 0 to 100.
    pub fullness: u32,
    /// With the placed participants who run nothing yet counted at their expected load.
    pub percent: u32,
    /// True when the host reports no memory and is measured by its instance count.
    pub estimated: bool,
    pub participants: i64,
    /// Takes new players and starts.
    pub eligible: bool,
    /// Has every tag the event's instance challenges ask for.
    pub capable: bool,
    #[serde(skip)]
    pub row: LabHostRow,
}

impl PoolHost {
    fn as_choice(&self) -> Choice {
        Choice {
            id: self.id,
            eligible: self.eligible,
            percent: self.percent,
            assigned: self.participants,
            capable: self.capable,
        }
    }
}

/// The tags the event's instance challenges ask of a lab host (`vm`, `windows`, `gpu`), for the
/// challenges that are not retired.
pub async fn required_tags(state: &AppState, event_id: i64) -> Result<Vec<String>, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT requires_tag FROM challenge WHERE event_id = ? AND requires_instance = 1 AND state <> 'retired' AND requires_tag IS NOT NULL AND requires_tag <> '' ORDER BY requires_tag",
    )
    .bind(event_id)
    .fetch_all(&state.pool)
    .await?)
}

/// The average memory of the event's instance challenges, in MiB.
async fn average_instance_mb(state: &AppState, event_id: i64) -> Result<i64, ApiError> {
    let configs: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT instance_config FROM challenge WHERE event_id = ? AND requires_instance = 1",
    )
    .bind(event_id)
    .fetch_all(&state.pool)
    .await?;
    let sizes: Vec<i64> = configs
        .iter()
        .flatten()
        .filter_map(|c| serde_json::from_str::<Value>(c).ok())
        .filter_map(|v| v.get("memory_mb").and_then(Value::as_i64))
        .collect();
    Ok(if sizes.is_empty() {
        0
    } else {
        sizes.iter().sum::<i64>() / i64::try_from(sizes.len()).unwrap_or(1)
    })
}

/// Every host of the event's set with its fullness, in the organizer's order.
pub async fn pool(state: &AppState, event: &EventRow) -> Result<Vec<PoolHost>, ApiError> {
    let ids = event_store::lab_pool(&state.pool, event.id).await?;
    let per_player_mb = average_instance_mb(state, event.id).await?;
    let required = required_tags(state, event.id).await?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let row = lab_store::get(&state.pool, id).await?;
        let (participants, idle): (i64, i64) = sqlx::query_as(
            "SELECT COUNT(*), COALESCE(SUM(CASE WHEN EXISTS (SELECT 1 FROM instance i WHERE i.event_id = a.event_id AND i.scorer_kind = a.scorer_kind AND i.scorer_id = a.scorer_id AND i.lab_host_id = a.lab_host_id AND i.state IN ('starting', 'running')) THEN 0 ELSE 1 END), 0) FROM event_host_assignment a WHERE a.event_id = ? AND a.lab_host_id = ?",
        )
        .bind(event.id)
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
        let (_, live) = lab_store::counts(&state.pool, id).await?;
        let fullness = row
            .fullness
            .and_then(|f| u32::try_from(f).ok())
            .unwrap_or_else(|| pct_up(live, row.max_instances.unwrap_or(0)));
        let usable_mb = row.mem_total_mb.map(|total| {
            let headroom = row.headroom_mb.unwrap_or_else(|| {
                // The lab host's own default, so what the platform estimates is what the host does.
                i64::try_from(kymo_lab::guard::default_headroom(
                    u64::try_from(total).unwrap_or(0),
                ))
                .unwrap_or(i64::MAX)
            });
            (total - headroom).max(1)
        });
        let load = Load {
            fullness,
            usable_mb,
            mem_used_mb: row.mem_used_mb.unwrap_or(0) + row.memory_starting_mb.unwrap_or(0),
            instances: live.max(row.running.unwrap_or(0)),
            max_instances: row.max_instances.unwrap_or(0),
            idle,
            per_player_mb: per_player_mb * event.expected_instances_per_player,
            per_player_instances: event.expected_instances_per_player,
        };
        let percent = projected(&load);
        let healthy = row.last_error.is_none();
        let at_guard = row.guard_active || row.guard_pct.is_some_and(|g| i64::from(fullness) >= g);
        out.push(PoolHost {
            id,
            name: row.name.clone(),
            tags: row.tag_list(),
            enabled: row.enabled,
            placement_enabled: row.placement_enabled,
            healthy,
            guard_pct: row.guard_pct,
            guard_active: at_guard,
            fullness,
            percent,
            estimated: row.mem_total_mb.is_none(),
            participants,
            eligible: row.enabled && row.placement_enabled && healthy && !at_guard,
            capable: required.iter().all(|tag| row.has_tag(tag)),
            row,
        });
    }
    Ok(out)
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Assignment {
    pub lab_host_id: i64,
    pub used: bool,
}

pub async fn assignment(
    state: &AppState,
    event_id: i64,
    scorer: Scorer,
) -> Result<Option<Assignment>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT lab_host_id, used FROM event_host_assignment WHERE event_id = ? AND scorer_kind = ? AND scorer_id = ?",
    )
    .bind(event_id)
    .bind(scorer.kind())
    .bind(scorer.id())
    .fetch_optional(&state.pool)
    .await?)
}

async fn put_assignment(
    state: &AppState,
    event_id: i64,
    scorer: Scorer,
    host: i64,
    used: bool,
) -> Result<(), ApiError> {
    sqlx::query("INSERT INTO event_host_assignment (event_id, scorer_kind, scorer_id, lab_host_id, assigned_at, used) VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT (event_id, scorer_kind, scorer_id) DO UPDATE SET lab_host_id = excluded.lab_host_id, assigned_at = excluded.assigned_at, used = excluded.used")
        .bind(event_id)
        .bind(scorer.kind())
        .bind(scorer.id())
        .bind(host)
        .bind(state.now())
        .bind(used)
        .execute(&state.pool)
        .await?;
    Ok(())
}

/// Whether an event places its participants on hosts at all: it spreads them and has something
/// to place (an instance challenge or the private VPN).
async fn places(state: &AppState, event: &EventRow) -> Result<bool, ApiError> {
    if !event.pooled() {
        return Ok(false);
    }
    if event.network_mode == "vpn" {
        return Ok(true);
    }
    let any: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM challenge WHERE event_id = ? AND requires_instance = 1 LIMIT 1",
    )
    .bind(event.id)
    .fetch_optional(&state.pool)
    .await?;
    Ok(any.is_some())
}

const ALL_FULL: &str = "All VPNs are full right now. Try again in a few minutes.";
const CANNOT_START_HERE: &str = "This challenge can't start on your VPN.";
const SWITCH_TO_START: &str = "Switch to another VPN to start this challenge.";

/// Picks a host for a participant and records it. Serialized by the platform's write lock, so
/// two first requests of one participant cannot land on two hosts.
async fn place(state: &AppState, event: &EventRow, scorer: Scorer) -> Result<i64, ApiError> {
    let _guard = state.write_lock.lock().await;
    // Placed while this one waited for the lock.
    if let Some(a) = assignment(state, event.id, scorer).await? {
        return Ok(a.lab_host_id);
    }
    let hosts = pool(state, event).await?;
    if hosts.is_empty() {
        return Err(ApiError::Unavailable(
            "this event has no VPN servers yet: ask the organizers".into(),
        ));
    }
    let choices: Vec<Choice> = hosts.iter().map(PoolHost::as_choice).collect();
    let fill = u32::try_from(event.fill_threshold_pct).unwrap_or(80);
    let host = choose(&event.placement, fill, &choices)
        .ok_or_else(|| ApiError::Unavailable(ALL_FULL.into()))?;
    put_assignment(state, event.id, scorer, host, false).await?;
    let _ = crate::lab_health::hosts_have_room(state, event.id).await;
    Ok(host)
}

/// Gives a participant a host when they join an event that places them. A full event does not
/// stop the registration: they are placed on their first visit instead.
pub async fn assign_on_join(state: &AppState, event: &EventRow, scorer: Scorer) {
    match places(state, event).await {
        Ok(true) => {
            if let Err(e) = place(state, event, scorer).await {
                tracing::info!("placing {scorer:?} in event {}: {e:?}", event.id);
            }
        }
        Ok(false) => {}
        Err(e) => tracing::warn!("placing {scorer:?} in event {}: {e:?}", event.id),
    }
}

/// The participant's host in an aggregated event, placed now if they have none. One that was
/// never used and whose host stopped taking players (drained, down, at its guard) is moved
/// silently. None for an event with one host.
pub async fn host_of(
    state: &AppState,
    event: &EventRow,
    scorer: Scorer,
) -> Result<Option<i64>, ApiError> {
    if !event.pooled() {
        return Ok(None);
    }
    match assignment(state, event.id, scorer).await? {
        Some(a) if a.used => failover(state, event, scorer, a.lab_host_id).await,
        Some(a) => {
            let hosts = pool(state, event).await?;
            let still_fine = hosts.iter().any(|h| h.id == a.lab_host_id && h.eligible);
            if still_fine || !hosts.iter().any(|h| h.eligible) {
                return Ok(Some(a.lab_host_id));
            }
            let _guard = state.write_lock.lock().await;
            let choices: Vec<Choice> = hosts.iter().map(PoolHost::as_choice).collect();
            let fill = u32::try_from(event.fill_threshold_pct).unwrap_or(80);
            match choose(&event.placement, fill, &choices) {
                Some(host) => {
                    put_assignment(state, event.id, scorer, host, false).await?;
                    Ok(Some(host))
                }
                None => Ok(Some(a.lab_host_id)),
            }
        }
        None => place(state, event, scorer).await.map(Some),
    }
}

/// Hands a participant over from a host that was switched off or is down. Kept where it is when
/// the host is fine (a full or drained host keeps its players), when no other host can take
/// them, or while they still run something on a host that was only switched off.
async fn failover(
    state: &AppState,
    event: &EventRow,
    scorer: Scorer,
    current: i64,
) -> Result<Option<i64>, ApiError> {
    let hosts = pool(state, event).await?;
    let here = hosts.iter().find(|h| h.id == current);
    let down = here.is_none_or(|h| !h.healthy);
    let off = here.is_some_and(|h| !h.enabled);
    if !(down || off) {
        return Ok(Some(current));
    }
    let choices: Vec<Choice> = hosts
        .iter()
        .filter(|h| h.id != current)
        .map(PoolHost::as_choice)
        .collect();
    let fill = u32::try_from(event.fill_threshold_pct).unwrap_or(80);
    let Some(target) = choose(&event.placement, fill, &choices) else {
        return Ok(Some(current));
    };
    if down {
        // Whatever ran there is gone with the host.
        let lost: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM instance WHERE event_id = ? AND scorer_kind = ? AND scorer_id = ? AND lab_host_id = ? AND state IN ('starting', 'running')",
        )
        .bind(event.id)
        .bind(scorer.kind())
        .bind(scorer.id())
        .bind(current)
        .fetch_all(&state.pool)
        .await?;
        for id in lost {
            crate::instance_store::mark_failed(&state.pool, id, state.now(), "host_lost").await?;
        }
    } else if live_runs(state, event.id, scorer).await? > 0 {
        return Ok(Some(current));
    }
    match switch(state, event, scorer, target, Mover::Failover).await {
        Ok(()) => Ok(assignment(state, event.id, scorer)
            .await?
            .map(|a| a.lab_host_id)
            .or(Some(current))),
        Err(e) => {
            tracing::warn!("failover of {scorer:?} in event {}: {e:?}", event.id);
            Ok(Some(current))
        }
    }
}

/// Hands over every participant of a running event whose host was switched off or is down, so
/// they are told at once rather than at their next page load. Run by the reaper.
pub async fn failover_sweep(state: &AppState) -> Result<(), ApiError> {
    let stranded: Vec<(i64, String, i64, i64)> = sqlx::query_as(
        "SELECT a.event_id, a.scorer_kind, a.scorer_id, a.lab_host_id FROM event_host_assignment a \
         JOIN lab_host h ON h.id = a.lab_host_id JOIN event e ON e.id = a.event_id \
         WHERE a.used = 1 AND (h.enabled = 0 OR h.last_error IS NOT NULL) \
         AND e.state NOT IN ('ended', 'archived')",
    )
    .fetch_all(&state.pool)
    .await?;
    for (event_id, kind, id, host) in stranded {
        let scorer = if kind == "team" {
            Scorer::Team(id)
        } else {
            Scorer::User(id)
        };
        let event = event_store::by_id(&state.pool, event_id).await?;
        if event.pooled() {
            failover(state, &event, scorer, host).await?;
        }
    }
    Ok(())
}

/// Whether a challenge's own host pin applies: always with one host, and in an aggregated event
/// only when the pinned host is one of the event's.
pub async fn pin_applies(
    state: &AppState,
    event: &EventRow,
    challenge: &ChallengeRow,
) -> Result<bool, ApiError> {
    let Some(pin) = challenge.lab_host_id else {
        return Ok(false);
    };
    if !event.pooled() {
        return Ok(true);
    }
    Ok(event_store::lab_pool(&state.pool, event.id)
        .await?
        .contains(&pin))
}

/// Where a participant's instances of `challenge` run: the challenge's own host where its pin
/// applies, the event's host, or the participant's host of an aggregated event. A host that
/// lacks the challenge's tag refuses it.
pub async fn host_for(
    state: &AppState,
    event: &EventRow,
    scorer: Scorer,
    challenge: &ChallengeRow,
) -> Result<Option<i64>, ApiError> {
    if pin_applies(state, event, challenge).await? {
        return Ok(challenge.lab_host_id);
    }
    let host = if event.pooled() {
        host_of(state, event, scorer).await?
    } else {
        event.lab_host_id
    };
    if let (Some(tag), Some(id)) = (challenge.requires_tag.as_deref(), host) {
        let row = lab_store::get(&state.pool, id).await?;
        if !row.has_tag(tag) {
            // The player gets one short line; the organizers get the reason and what to fix.
            crate::notify::hooks::lab_host_lacks_tag(state, event, &row, tag, &challenge.title)
                .await;
            let elsewhere = event.pooled()
                && event.host_switching
                && pool(state, event)
                    .await?
                    .iter()
                    .any(|h| h.id != id && h.eligible && h.row.has_tag(tag));
            return Err(ApiError::Conflict(
                if elsewhere {
                    SWITCH_TO_START
                } else {
                    CANNOT_START_HERE
                }
                .into(),
            ));
        }
    }
    Ok(host)
}

/// The participant has used their host (a start): no more silent moves.
pub async fn mark_used(state: &AppState, event_id: i64, scorer: Scorer) -> Result<(), ApiError> {
    sqlx::query("UPDATE event_host_assignment SET used = 1 WHERE event_id = ? AND scorer_kind = ? AND scorer_id = ?")
        .bind(event_id)
        .bind(scorer.kind())
        .bind(scorer.id())
        .execute(&state.pool)
        .await?;
    Ok(())
}

/// A player downloaded a profile for a host: every assignment of theirs (or their teams') on it
/// counts as used.
pub async fn mark_used_by_profile(
    state: &AppState,
    user_id: i64,
    host: i64,
) -> Result<(), ApiError> {
    sqlx::query("UPDATE event_host_assignment SET used = 1 WHERE lab_host_id = ? AND ((scorer_kind = 'user' AND scorer_id = ?) OR (scorer_kind = 'team' AND scorer_id IN (SELECT team_id FROM player_team_member WHERE user_id = ?)))")
        .bind(host)
        .bind(user_id)
        .bind(user_id)
        .execute(&state.pool)
        .await?;
    Ok(())
}

/// The participant's own live runs in the event, and their places on shared ones.
async fn live_runs(state: &AppState, event_id: i64, scorer: Scorer) -> Result<i64, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM instance WHERE event_id = ? AND scorer_kind = ? AND scorer_id = ? AND state IN ('starting', 'running')) + (SELECT COUNT(*) FROM instance_user u JOIN instance i ON i.id = u.instance_id WHERE i.event_id = ? AND u.scorer_kind = ? AND u.scorer_id = ? AND i.state IN ('starting', 'running'))",
    )
    .bind(event_id)
    .bind(scorer.kind())
    .bind(scorer.id())
    .bind(event_id)
    .bind(scorer.kind())
    .bind(scorer.id())
    .fetch_one(&state.pool)
    .await?)
}

const BUSY: &str =
    "You have running instances on this VPN. Stop them to switch, or stop one to free room.";

/// What a participant sees: their VPN and every VPN of the event with how full it is. Players
/// never see the words lab host.
pub async fn view(state: &AppState, event: &EventRow, scorer: Scorer) -> Result<Value, ApiError> {
    if !event.pooled() {
        return Ok(json!({ "pooled": false }));
    }
    let current = host_of(state, event, scorer).await.ok().flatten();
    let hosts = pool(state, event).await?;
    // The published challenges that need a tag, so each VPN can say which ones it cannot run.
    let tagged: Vec<(String, String)> = sqlx::query_as(
        "SELECT title, requires_tag FROM challenge WHERE event_id = ? AND requires_instance = 1 AND state = 'published' AND requires_tag IS NOT NULL AND requires_tag <> '' ORDER BY title",
    )
    .bind(event.id)
    .fetch_all(&state.pool)
    .await?;
    let busy = live_runs(state, event.id, scorer).await? > 0;
    let note = if !event.host_switching {
        Some("The organizers chose your VPN for you.")
    } else if busy {
        Some(BUSY)
    } else {
        None
    };
    Ok(json!({
        "pooled": true,
        "current": current,
        "can_switch": event.host_switching && !busy,
        "switch_note": note,
        "team": matches!(scorer, Scorer::Team(_)),
        "hosts": hosts.iter().map(|h| json!({
            "id": h.id,
            "name": h.name,
            "tags": h.tags,
            // What the machine reports now, not the placement estimate (which counts placed
            // players who run nothing yet at their expected load): the player judges by this.
            "percent": h.fullness,
            "available": h.eligible,
            // The titles of the published challenges this VPN cannot run; empty when it runs all.
            "blocked": tagged
                .iter()
                .filter(|(_, tag)| !h.row.has_tag(tag))
                .map(|(title, _)| title.as_str())
                .collect::<Vec<_>>(),
            "mine": Some(h.id) == current,
        })).collect::<Vec<_>>(),
    }))
}

/// Switches a participant may make in an hour.
const SWITCHES_PER_HOUR: i64 = 3;

/// Who asks for a move.
pub enum Mover<'a> {
    /// The player, for themselves or (as its captain) their team.
    Participant {
        user_id: i64,
        ip: &'a str,
    },
    Organizer {
        user_id: Option<i64>,
        role: &'a str,
    },
    /// The platform, handing the participant over from a host that was switched off or is down.
    Failover,
}

fn switch_detail(event_id: i64, scorer: Scorer) -> String {
    format!("event={event_id} scorer={}:{} ", scorer.kind(), scorer.id())
}

/// Moves a participant to another host of the event. Nothing of theirs may be running. The VPN
/// clients of every member on the old host are revoked; the player downloads a new profile for
/// the new one, with a new tunnel address and a new lab network.
pub async fn switch(
    state: &AppState,
    event: &EventRow,
    scorer: Scorer,
    target: i64,
    by: Mover<'_>,
) -> Result<(), ApiError> {
    if !event.pooled() {
        return Err(ApiError::Conflict(
            "this event runs on one VPN server only".into(),
        ));
    }
    if let Mover::Participant { user_id, .. } = by {
        if !event.host_switching {
            return Err(ApiError::Conflict(
                "the organizers chose your VPN for you".into(),
            ));
        }
        if let Scorer::Team(team) = scorer {
            let role: Option<String> = sqlx::query_scalar(
                "SELECT role FROM player_team_member WHERE team_id = ? AND user_id = ?",
            )
            .bind(team)
            .bind(user_id)
            .fetch_optional(&state.pool)
            .await?;
            if role.as_deref() != Some("owner") {
                return Err(ApiError::Denied(
                    "only the team captain can switch the team's VPN".into(),
                ));
            }
        }
        let recent: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM audit WHERE action = 'lab_switch' AND at > ? AND detail LIKE ?",
        )
        .bind(state.now() - 3600)
        .bind(format!("{}%", switch_detail(event.id, scorer)))
        .fetch_one(&state.pool)
        .await?;
        if recent >= SWITCHES_PER_HOUR {
            return Err(ApiError::TooManyRequests);
        }
    }
    let old = {
        let _guard = state.write_lock.lock().await;
        let hosts = pool(state, event).await?;
        let host = hosts
            .iter()
            .find(|h| h.id == target)
            .ok_or_else(|| ApiError::BadRequest("that VPN is not part of this event".into()))?;
        if matches!(by, Mover::Participant { .. } | Mover::Failover) && !host.eligible {
            return Err(ApiError::Conflict(format!(
                "the VPN {} is full or not taking players right now",
                host.name
            )));
        }
        if live_runs(state, event.id, scorer).await? > 0 {
            return Err(ApiError::Conflict(BUSY.into()));
        }
        let old = assignment(state, event.id, scorer).await?;
        // Another request handed them over first, or their host came back.
        if matches!(by, Mover::Failover)
            && old
                .as_ref()
                .is_none_or(|a| hosts.iter().any(|h| h.id == a.lab_host_id && h.eligible))
        {
            return Ok(());
        }
        if old.as_ref().is_some_and(|a| a.lab_host_id == target) {
            return Ok(());
        }
        put_assignment(state, event.id, scorer, target, false).await?;
        (old, host.name.clone())
    };
    let (old, name) = old;
    use crate::notify::{NoticeSpec, Recipients, Severity};
    let link = crate::notify::event_link(&event.kind, &event.slug);
    // One active profile: the old host's client of every member stops working.
    if let Some(old) = old {
        let mut revoked = Vec::new();
        for user in crate::vpn_store::members_of(&state.pool, scorer).await? {
            match crate::vpn::revoke_client_on(state, user, old.lab_host_id).await {
                Ok(true) => revoked.push(user),
                Ok(false) => {}
                Err(e) => tracing::warn!("revoking user {user} on host {}: {e:?}", old.lab_host_id),
            }
        }
        if !revoked.is_empty() {
            crate::notify::notify(
                state,
                Recipients::Users(revoked),
                NoticeSpec::new("vpn_profile_revoked", Severity::Warning)
                    .event(event.id)
                    .link(link.clone()),
            )
            .await;
        }
    }
    crate::notify::notify(
        state,
        Recipients::Scorer(scorer),
        NoticeSpec::new("host_switched", Severity::Info)
            .event(event.id)
            .param("event", event.name.clone())
            .param("host", name)
            .link(link),
    )
    .await;
    let (actor, role, ip) = match by {
        Mover::Participant { user_id, ip } => (Some(user_id), "player", Some(ip)),
        Mover::Organizer { user_id, role } => (user_id, role, None),
        Mover::Failover => (None, "system", None),
    };
    let _ = crate::monitor_store::audit_from(
        &state.pool,
        state.now(),
        actor,
        role,
        ip,
        "lab_switch",
        "lab_host",
        target,
        &format!("{}to={target}", switch_detail(event.id, scorer)),
    )
    .await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(id: i64, percent: u32, assigned: i64) -> Choice {
        Choice {
            id,
            eligible: true,
            percent,
            assigned,
            capable: true,
        }
    }

    #[test]
    fn a_host_that_can_run_the_event_is_preferred_even_when_fuller() {
        let cannot = Choice {
            capable: false,
            ..host(1, 0, 0)
        };
        let can = host(2, 70, 5);
        assert_eq!(
            choose("load_balance", 80, &[cannot.clone(), can.clone()]),
            Some(2)
        );
        assert_eq!(choose("fill_first", 80, &[cannot, can]), Some(2));
    }

    #[test]
    fn when_no_host_can_run_the_event_the_rest_still_take_players() {
        let a = Choice {
            capable: false,
            ..host(1, 50, 0)
        };
        let b = Choice {
            capable: false,
            ..host(2, 10, 0)
        };
        assert_eq!(choose("load_balance", 80, &[a, b]), Some(2));
    }

    #[test]
    fn load_balance_takes_the_least_full_then_the_fewest_players_then_the_first() {
        let hosts = [host(1, 40, 0), host(2, 10, 9), host(3, 10, 2)];
        assert_eq!(choose("load_balance", 80, &hosts), Some(3));
        assert_eq!(
            choose("load_balance", 80, &[host(1, 5, 1), host(2, 5, 1)]),
            Some(1)
        );
    }

    #[test]
    fn fill_first_stays_on_the_first_host_until_the_threshold() {
        assert_eq!(
            choose("fill_first", 80, &[host(1, 79, 0), host(2, 0, 0)]),
            Some(1)
        );
        assert_eq!(
            choose("fill_first", 80, &[host(1, 80, 0), host(2, 0, 0)]),
            Some(2)
        );
        assert_eq!(
            choose(
                "fill_first",
                80,
                &[host(1, 85, 0), host(2, 90, 0), host(3, 82, 0)]
            ),
            Some(3),
            "past every threshold, the least full still takes players"
        );
    }

    #[test]
    fn a_host_that_is_not_eligible_takes_nobody() {
        let off = Choice {
            eligible: false,
            ..host(1, 0, 0)
        };
        assert_eq!(choose("load_balance", 80, std::slice::from_ref(&off)), None);
        assert_eq!(choose("fill_first", 80, &[off, host(2, 99, 0)]), Some(2));
        assert_eq!(choose("load_balance", 80, &[]), None);
    }

    #[test]
    fn placed_players_who_run_nothing_count_at_their_expected_load() {
        let l = Load {
            usable_mb: Some(10_000),
            max_instances: 1_000,
            idle: 10,
            per_player_mb: 512,
            per_player_instances: 1,
            ..Load::default()
        };
        assert_eq!(projected(&l), 52, "5120 of 10000, rounded up");
        assert_eq!(projected(&Load { idle: 100, ..l }), 100, "never above 100");
    }

    #[test]
    fn the_hosts_own_fullness_is_the_floor() {
        let l = Load {
            fullness: 70,
            usable_mb: Some(10_000),
            max_instances: 100,
            ..Load::default()
        };
        assert_eq!(projected(&l), 70);
    }

    #[test]
    fn a_host_without_memory_is_measured_by_its_slots() {
        let l = Load {
            usable_mb: None,
            mem_used_mb: 999_999,
            instances: 30,
            max_instances: 60,
            ..Load::default()
        };
        assert_eq!(projected(&l), 50);
        assert_eq!(projected(&Load::default()), 0);
    }
}
