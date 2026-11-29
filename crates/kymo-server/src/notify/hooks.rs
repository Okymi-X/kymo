//! Producers for triggers that live in event, challenge and tournament code. Each one turns a
//! domain change into a kind and its parameters and calls [`notify`]; none of them fails its
//! caller.

use kymo_core::EventState;
use kymo_engine::Slot;

use super::{NoticeSpec, Recipients, Severity, event_link, notify};
use crate::challenge_store::ChallengeRow;
use crate::db::Tournament;
use crate::event_store::{self, EventRow};
use crate::state::AppState;

/// An organizer moved an event from `was` to `next`. Pausing and resuming share a dedupe key, so
/// an unread "paused" is replaced by "resumed" instead of piling up.
pub async fn event_state(state: &AppState, event: &EventRow, was: EventState, next: EventState) {
    let (kind, severity) = match next {
        EventState::Live if matches!(was, EventState::Paused | EventState::Ended) => {
            ("event_resumed", Severity::Success)
        }
        EventState::Live => ("event_started", Severity::Info),
        EventState::Paused => ("event_paused", Severity::Warning),
        EventState::Ended => ("event_ended", Severity::Info),
        _ => return,
    };
    notify(
        state,
        Recipients::Event(event.id),
        NoticeSpec::new(kind, severity)
            .event(event.id)
            .link(event_link(&event.kind, &event.slug))
            .param("event", event.name.as_str())
            .dedupe(format!("event_state:{}", event.id)),
    )
    .await;
}

/// A challenge was published (`challenge_released`), edited while published
/// (`challenge_updated`) or retired (`challenge_retired`). Nothing is said for a draft event,
/// a challenge nobody can see yet, or one whose release time is still ahead (a scheduled release
/// has no hook that runs when the time comes).
pub async fn challenge(state: &AppState, kind: &'static str, row: &ChallengeRow) {
    let Ok(event) = event_store::by_id(&state.pool, row.event_id).await else {
        return;
    };
    if event.state == EventState::Draft.as_str() {
        return;
    }
    let visible = row.state == "published";
    let released = row.release_at.is_none_or(|at| at <= state.now());
    let skip = match kind {
        "challenge_released" | "challenge_updated" => !visible || !released,
        "challenge_retired" => !released,
        _ => true,
    };
    if skip {
        return;
    }
    let mut spec = NoticeSpec::new(kind, Severity::Info)
        .event(event.id)
        .param("event", event.name.as_str())
        .param("challenge", row.title.as_str());
    if kind != "challenge_retired" {
        spec = spec.link(event_link(&event.kind, &event.slug));
    }
    if kind == "challenge_updated" {
        spec = spec.dedupe(format!("challenge_updated:{}", row.id));
    }
    notify(state, Recipients::Event(event.id), spec).await;
}

/// A published challenge's value changed, so everyone's score that includes it was recounted.
pub async fn challenge_points(state: &AppState, row: &ChallengeRow, was: i64, now_points: i64) {
    let Ok(event) = event_store::by_id(&state.pool, row.event_id).await else {
        return;
    };
    if event.state == EventState::Draft.as_str() || row.state != "published" {
        return;
    }
    let spec = NoticeSpec::new("challenge_points_changed", Severity::Info)
        .event(event.id)
        .param("event", event.name.as_str())
        .param("challenge", row.title.as_str())
        .param("points", now_points.to_string())
        .param("was", was.to_string())
        .link(event_link(&event.kind, &event.slug))
        .dedupe(format!("challenge_points_changed:{}", row.id));
    notify(state, Recipients::Event(event.id), spec).await;
}

/// An organizer added or removed a participant by hand: `participant_added` or
/// `participant_removed`.
pub async fn participant(
    state: &AppState,
    kind: &'static str,
    event: &crate::event_store::EventRow,
    scorer: crate::jeopardy_store::Scorer,
) {
    // Players cannot open a draft event yet; they hear about it when it opens.
    if event.state == EventState::Draft.as_str() {
        return;
    }
    let mut spec = NoticeSpec::new(kind, Severity::Info)
        .event(event.id)
        .param("event", event.name.as_str());
    if kind == "participant_added" {
        spec = spec.link(event_link(&event.kind, &event.slug));
    }
    notify(state, Recipients::Scorer(scorer), spec).await;
}

/// The organizer set or moved the scoreboard freeze.
pub async fn scoreboard_freeze(state: &AppState, event: &EventRow) {
    notify(
        state,
        Recipients::Event(event.id),
        NoticeSpec::new("scoreboard_frozen", Severity::Info)
            .event(event.id)
            .param("event", event.name.as_str())
            .dedupe(format!("scoreboard_frozen:{}", event.id)),
    )
    .await;
}

pub async fn rules_changed(state: &AppState, event: &EventRow) {
    notify(
        state,
        Recipients::Event(event.id),
        NoticeSpec::new("rules_changed", Severity::Info)
            .event(event.id)
            .link(event_link(&event.kind, &event.slug))
            .param("event", event.name.as_str())
            .dedupe(format!("rules_changed:{}", event.id)),
    )
    .await;
}

/// Who plays a bracket slot: the account of a solo event or every member of the player team.
/// Teams typed in by an organizer have neither and hear nothing.
fn side(t: &Tournament, slot: Slot) -> Option<Recipients> {
    let Slot::Team(id) = slot else {
        return None;
    };
    let team = t.teams.iter().find(|x| x.id == i64::from(id))?;
    match (team.user_id, team.player_team_id) {
        (Some(user), _) => Some(Recipients::User(user)),
        (None, Some(team)) => Some(Recipients::Team(team)),
        (None, None) => None,
    }
}

fn match_link(t: &Tournament, match_id: usize) -> String {
    format!("/t/{}/match/{match_id}", t.slug)
}

/// A match got a result (by score, forfeit or a finalized duel). Both sides hear the result with
/// their own score first; a winner that moves on also hears that. A correction replaces the
/// unread result instead of adding another.
pub async fn match_outcome(state: &AppState, t: &Tournament, match_id: usize) {
    let Some(m) = t.bracket.as_ref().and_then(|b| b.matches.get(match_id)) else {
        return;
    };
    if !m.is_played() {
        return;
    }
    let event_id = t.event_id;
    // The round banner of this match has done its job once the match has a result.
    let _ = sqlx::query(
        "UPDATE notice SET read_at = COALESCE(read_at, ?) WHERE dedupe_key = ? AND read_at IS NULL",
    )
    .bind(state.now())
    .bind(format!("round_started:{}:{match_id}", t.id))
    .execute(&state.pool)
    .await;
    for (index, slot) in m.slots.iter().enumerate() {
        let Some(to) = side(t, *slot) else { continue };
        let (kind, severity) = if m.forfeit {
            ("match_forfeit", Severity::Warning)
        } else {
            ("match_result", Severity::Info)
        };
        let score = m
            .score
            .map(|s| format!("{}:{}", s[index], s[1 - index]))
            .unwrap_or_default();
        let mut spec = NoticeSpec::new(kind, severity)
            .link(match_link(t, match_id))
            .param("tournament", t.name.as_str())
            .param("score", score)
            .dedupe(format!("match:{}:{match_id}", t.id));
        if let Some(id) = event_id {
            spec = spec.event(id);
        }
        notify(state, to.clone(), spec).await;
        let won = m.winner.is_some_and(|w| w.index() == index);
        if won && m.next_win.is_some() {
            let mut spec = NoticeSpec::new("team_advanced", Severity::Success)
                .link(format!("/t/{}", t.slug))
                .param("tournament", t.name.as_str())
                .dedupe(format!("advanced:{}:{match_id}", t.id));
            if let Some(id) = event_id {
                spec = spec.event(id);
            }
            notify(state, to, spec).await;
        }
    }
    rounds_ready(state, t).await;
}

/// A match got a planned time, or its time moved. `before` is the time it had.
pub async fn match_schedule(
    state: &AppState,
    t: &Tournament,
    match_id: usize,
    before: Option<i64>,
) {
    let Some(m) = t.bracket.as_ref().and_then(|b| b.matches.get(match_id)) else {
        return;
    };
    let Some(at) = m.scheduled_at else { return };
    if before == Some(at) {
        return;
    }
    let (kind, severity) = if before.is_none() {
        ("match_scheduled", Severity::Info)
    } else {
        ("match_rescheduled", Severity::Warning)
    };
    for slot in m.slots {
        let Some(to) = side(t, slot) else { continue };
        let mut spec = NoticeSpec::new(kind, severity)
            .link(match_link(t, match_id))
            .param("tournament", t.name.as_str())
            .param("time", utc_text(at))
            .param("at", at)
            .dedupe(format!("match_time:{}:{match_id}", t.id));
        if let Some(id) = t.event_id {
            spec = spec.event(id);
        }
        notify(state, to, spec).await;
    }
}

/// A lab host refused to start an instance. The player gets one short line; the organizers get
/// the host, the challenge and the lab host's own words ("the lab host is full: 91% with this
/// instance, its guard is 90%"), once every few minutes per host.
pub async fn lab_host_refused(
    state: &AppState,
    event: &EventRow,
    host: &crate::lab_store::LabHostRow,
    challenge: &str,
    reason: &str,
) {
    if !super::may_tell_host_refusal(state, host.id) {
        return;
    }
    let reason: String = reason.chars().take(300).collect();
    let spec = NoticeSpec::new("lab_host_refused", Severity::Warning)
        .event(event.id)
        .param("host", host.name.clone())
        .param("challenge", challenge.to_owned())
        .param("event", event.name.clone())
        .param("reason", reason)
        .dedupe(format!("lab_host_refused:{}", host.id));
    notify(
        state,
        Recipients::Permission(kymo_core::Permission::ManageEvents),
        spec,
    )
    .await;
}

/// A player was refused a challenge because their lab host lacks the tag it needs (`vm`,
/// `windows`). Told to the organizers only, with the host, the tag and the challenge, once per
/// host and tag however many players hit it.
pub async fn lab_host_lacks_tag(
    state: &AppState,
    event: &EventRow,
    host: &crate::lab_store::LabHostRow,
    tag: &str,
    challenge: &str,
) {
    if !super::may_tell_host_tag(state, host.id) {
        return;
    }
    let spec = NoticeSpec::new("lab_host_lacks_tag", Severity::Warning)
        .event(event.id)
        .param("host", host.name.clone())
        .param("tag", tag.to_owned())
        .param("challenge", challenge.to_owned())
        .param("event", event.name.clone())
        .dedupe(format!("lab_host_lacks_tag:{}:{}:{tag}", event.id, host.id));
    notify(
        state,
        Recipients::Permission(kymo_core::Permission::ManageEvents),
        spec,
    )
    .await;
}

/// A signed in account tried to act (submit a flag, start an instance) with a role that may not:
/// the server refused it, and this tells them so on screen. Only for an action they chose, never
/// for a screen that merely looked something up. A toast only, never kept in the inbox, and at
/// most once a minute.
pub async fn role_blocked(state: &AppState, user_id: i64, permission: kymo_core::Permission) {
    let kind = match permission {
        kymo_core::Permission::SubmitFlag => "cannot_submit_flag",
        kymo_core::Permission::StartInstance => "cannot_start_instance",
        _ => return,
    };
    // Once a minute at most, however often the button is pressed.
    if !super::may_tell_blocked(state, user_id, kind) {
        return;
    }
    let spec = NoticeSpec::new(kind, Severity::Warning)
        .persist(false)
        .dedupe(kind);
    notify(state, Recipients::User(user_id), spec).await;
}

/// An account was banned, or its ban lifted. The ban notice is also a banner; lifting it
/// replaces an unread ban notice instead of sitting next to it.
pub async fn account_ban(state: &AppState, user_id: i64, banned: bool) {
    let spec = if banned {
        NoticeSpec::new("account_banned", Severity::Error).banner()
    } else {
        NoticeSpec::new("account_unbanned", Severity::Success)
    };
    notify(state, Recipients::User(user_id), spec.dedupe("account_ban")).await;
}

/// `2026-11-28 14:00 UTC`.
fn utc_text(at: i64) -> String {
    let s = crate::calendar::utc_stamp(at);
    let part = |a: usize, b: usize| s.get(a..b).unwrap_or("");
    format!(
        "{}-{}-{} {}:{} UTC",
        part(0, 4),
        part(4, 6),
        part(6, 8),
        part(9, 11),
        part(11, 13)
    )
}

/// Whether a notice with this dedupe key went out already, to anyone, read or not: for notices
/// that are said once per cause even though their check runs again and again.
async fn sent_before(state: &AppState, key: &str) -> bool {
    sqlx::query_scalar::<_, i64>("SELECT 1 FROM notice WHERE dedupe_key = ? LIMIT 1")
        .bind(key)
        .fetch_optional(&state.pool)
        .await
        .ok()
        .flatten()
        .is_some()
}

fn organizer_link(t: &Tournament) -> String {
    match t.event_id {
        Some(id) => format!("/organizer/events/{id}?view=settings"),
        None => format!("/t/{}", t.slug),
    }
}

/// An organizer started a round: every side of every match that opened hears it, as a banner on
/// every page until read, with the time it has.
pub async fn round_started(state: &AppState, t: &Tournament, round: i64, matches: &[usize]) {
    let Some(bracket) = t.bracket.as_ref() else {
        return;
    };
    let minutes = t.challenges.time_limit.map_or(0, |s| s / 60);
    for id in matches {
        let Some(m) = bracket.matches.get(*id) else {
            continue;
        };
        for slot in m.slots {
            let Some(to) = side(t, slot) else { continue };
            let mut spec = NoticeSpec::new("round_started", Severity::Warning)
                .link(match_link(t, *id))
                .param("tournament", t.name.as_str())
                .param("round", round)
                .param("minutes", minutes)
                .dedupe(format!("round_started:{}:{id}", t.id))
                .banner();
            if let Some(limit) = t.challenges.time_limit {
                spec = spec.expires_at(state.now() + limit);
            }
            if let Some(event) = t.event_id {
                spec = spec.event(event);
            }
            notify(state, to, spec).await;
        }
    }
}

/// A tournament that is under way switched to rounds started by hand: its players hear that
/// their next match waits for the organizers, instead of finding it closed.
pub async fn rounds_by_hand(state: &AppState, t: &Tournament) {
    let Some(event) = t.event_id else { return };
    notify(
        state,
        Recipients::Event(event),
        NoticeSpec::new("rounds_by_hand", Severity::Info)
            .event(event)
            .link(format!("/t/{}", t.slug))
            .param("tournament", t.name.as_str())
            .dedupe(format!("rounds_by_hand:{}", t.id)),
    )
    .await;
}

/// For tournaments whose rounds start by hand: tells the organizers once per round when it has
/// matches ready to play and nobody has started it.
pub async fn rounds_ready(state: &AppState, t: &Tournament) {
    if t.challenges.round_start != crate::db::RoundStart::Manual
        || t.challenges.assignment == kymo_duel::Assignment::None
    {
        return;
    }
    let Some(bracket) = t.bracket.as_ref() else {
        return;
    };
    let mut rounds: Vec<(&'static str, i64, usize)> = Vec::new();
    for m in &bracket.matches {
        if !m.is_ready() || m.is_played() {
            continue;
        }
        let key = (crate::duel::stage_key(m.stage), i64::from(m.round));
        if crate::duel::round_started_at(t, m.id).is_some() {
            continue;
        }
        match rounds.iter_mut().find(|r| (r.0, r.1) == key) {
            Some(r) => r.2 += 1,
            None => rounds.push((key.0, key.1, 1)),
        }
    }
    for (stage, round, count) in rounds {
        let key = format!("round_ready:{}:{stage}:{round}", t.id);
        if sent_before(state, &key).await {
            continue;
        }
        let mut spec = NoticeSpec::new("round_ready", Severity::Warning)
            .link(organizer_link(t))
            .param("tournament", t.name.as_str())
            .param("round", round)
            .param("count", count as i64)
            .dedupe(key);
        if let Some(event) = t.event_id {
            spec = spec.event(event);
        }
        notify(
            state,
            Recipients::Permission(kymo_core::Permission::ManageEvents),
            spec,
        )
        .await;
    }
}

/// A challenge match ended level with no way to tell the sides apart: the organizers choose.
pub async fn match_needs_decision(
    state: &AppState,
    t: &Tournament,
    match_id: usize,
    score: [u32; 2],
) {
    let key = format!("needs_decision:{}:{match_id}", t.id);
    if sent_before(state, &key).await {
        return;
    }
    let Some(m) = t.bracket.as_ref().and_then(|b| b.matches.get(match_id)) else {
        return;
    };
    let name = |slot: Slot| match slot {
        Slot::Team(id) => t
            .teams
            .iter()
            .find(|x| x.id == i64::from(id))
            .map_or_else(|| "?".to_owned(), |x| x.name.clone()),
        _ => "?".to_owned(),
    };
    let mut spec = NoticeSpec::new("match_needs_decision", Severity::Warning)
        .link(organizer_link(t))
        .param("tournament", t.name.as_str())
        .param(
            "teams",
            format!("{} v {}", name(m.slots[0]), name(m.slots[1])),
        )
        .param("score", format!("{}:{}", score[0], score[1]))
        .dedupe(key);
    if let Some(event) = t.event_id {
        spec = spec.event(event);
    }
    notify(
        state,
        Recipients::Permission(kymo_core::Permission::ManageEvents),
        spec,
    )
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_as_utc() {
        assert_eq!(utc_text(1_700_000_000), "2023-11-14 22:13 UTC");
    }
}
