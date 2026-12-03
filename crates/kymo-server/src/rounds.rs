//! Rounds (manches) inside a Jeopardy event: how many, how long, when each starts, how many
//! places continue after it, which one is running, and who is locked out of the challenges. The countdown players see belongs to the round and is
//! separate from the event's own clock. Starting a round does not release any challenge:
//! organizers do that by hand, as before.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, SqlitePool};

use crate::error::ApiError;
use crate::jeopardy_store::Scorer;

pub const MAX_ROUNDS: usize = 12;
pub const MAX_MINUTES: i64 = 720;
pub const MAX_KEEP: i64 = 100_000;
const MAX_NAME: usize = 60;

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct RoundRow {
    pub number: i64,
    pub name: String,
    pub minutes: i64,
    /// When an organizer started it by hand.
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
    /// The time it starts by itself, if one was set.
    pub scheduled_at: Option<i64>,
    /// How many top places continue after this round.
    pub keep_top: Option<i64>,
    /// Flags a participant must have found in all to continue, even from a top place.
    pub min_flags: Option<i64>,
    /// When the challenges deployed for it were retired, after it was over.
    pub closed_at: Option<i64>,
}

impl RoundRow {
    /// When it was over, if it is: ended by hand, or its time ran out.
    pub fn over_at(&self, now: i64) -> Option<i64> {
        self.ended_at
            .or_else(|| self.ends_at().filter(|end| self.begun(now) && *end <= now))
    }

    /// When it began or will begin: the moment it was started by hand, else its set time.
    pub fn begins_at(&self) -> Option<i64> {
        self.started_at.or(self.scheduled_at)
    }

    /// Whether it has begun: started by hand, or its set time has come.
    pub fn begun(&self, now: i64) -> bool {
        self.begins_at().is_some_and(|at| at <= now)
    }

    /// How it is called in a notice: its name, or "round 2".
    pub fn label(&self) -> String {
        if self.name.is_empty() {
            format!("round {}", self.number)
        } else {
            self.name.clone()
        }
    }

    pub fn ends_at(&self) -> Option<i64> {
        self.begins_at().map(|at| at + self.minutes * 60)
    }
}

#[derive(Debug, Deserialize)]
pub struct RoundInput {
    #[serde(default)]
    pub name: String,
    pub minutes: i64,
    /// The time it starts by itself. Left out, an organizer starts it by hand.
    pub scheduled_at: Option<i64>,
    /// How many top places continue after this round.
    pub keep_top: Option<i64>,
    /// Flags a participant must have found in all to continue, even from a top place.
    pub min_flags: Option<i64>,
}

pub async fn enabled(pool: &SqlitePool, event_id: i64) -> Result<bool, ApiError> {
    let on: Option<bool> = sqlx::query_scalar("SELECT rounds_enabled FROM event WHERE id = ?")
        .bind(event_id)
        .fetch_optional(pool)
        .await?;
    on.ok_or(ApiError::NotFound)
}

/// Whether a participant who registers after a round with a cut is over starts locked. On by
/// default; an organizer can turn it off in the rounds settings.
pub async fn lock_late_enabled(pool: &SqlitePool, event_id: i64) -> Result<bool, ApiError> {
    let on: Option<bool> = sqlx::query_scalar("SELECT rounds_lock_late FROM event WHERE id = ?")
        .bind(event_id)
        .fetch_optional(pool)
        .await?;
    on.ok_or(ApiError::NotFound)
}

pub async fn list(pool: &SqlitePool, event_id: i64) -> Result<Vec<RoundRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT number, name, minutes, started_at, ended_at, scheduled_at, keep_top, min_flags, closed_at FROM event_round WHERE event_id = ? ORDER BY number",
    )
    .bind(event_id)
    .fetch_all(pool)
    .await?)
}

/// Turns rounds on or off and sets how many there are and how long each one lasts. Rounds
/// that already started keep their times; a started round cannot be removed.
pub async fn configure(
    pool: &SqlitePool,
    event_id: i64,
    enabled: bool,
    lock_late: Option<bool>,
    rounds: &[RoundInput],
) -> Result<(), ApiError> {
    if enabled && rounds.is_empty() {
        return Err(ApiError::BadRequest("set at least one round".into()));
    }
    // Turning the option off keeps the rounds as they are.
    if !enabled && rounds.is_empty() {
        sqlx::query(
            "UPDATE event SET rounds_enabled = 0, rounds_lock_late = COALESCE(?, rounds_lock_late) WHERE id = ?",
        )
        .bind(lock_late)
        .bind(event_id)
        .execute(pool)
        .await?;
        return Ok(());
    }
    if rounds.len() > MAX_ROUNDS {
        return Err(ApiError::BadRequest(format!("at most {MAX_ROUNDS} rounds")));
    }
    for (n, r) in rounds.iter().enumerate() {
        if !(1..=MAX_MINUTES).contains(&r.minutes) {
            return Err(ApiError::BadRequest(format!(
                "round {} lasts 1 to {MAX_MINUTES} minutes",
                n + 1
            )));
        }
        if r.name.chars().count() > MAX_NAME {
            return Err(ApiError::BadRequest(format!(
                "a round name is at most {MAX_NAME} characters"
            )));
        }
        if r.keep_top.is_some_and(|k| !(1..=MAX_KEEP).contains(&k)) {
            return Err(ApiError::BadRequest(format!(
                "round {}: keep between 1 and {MAX_KEEP} places",
                n + 1
            )));
        }
        if r.min_flags.is_some_and(|k| !(1..=MAX_KEEP).contains(&k)) {
            return Err(ApiError::BadRequest(format!(
                "round {}: the minimum is between 1 and {MAX_KEEP} flags",
                n + 1
            )));
        }
        if r.scheduled_at.is_some_and(|t| t < 0) {
            return Err(ApiError::BadRequest(format!(
                "round {}: the start time is not valid",
                n + 1
            )));
        }
    }
    // Set times follow the round order, and a round starts after the previous one is over.
    let mut previous: Option<(usize, i64)> = None;
    for (n, r) in rounds.iter().enumerate() {
        if let Some(at) = r.scheduled_at {
            if let Some((p, end)) = previous
                && at < end
            {
                return Err(ApiError::BadRequest(format!(
                    "round {} starts before round {} is over",
                    n + 1,
                    p + 1
                )));
            }
            previous = Some((n, at + r.minutes * 60));
        }
    }
    let existing = list(pool, event_id).await?;
    let wanted = i64::try_from(rounds.len()).unwrap_or(i64::MAX);
    if existing
        .iter()
        .any(|r| r.number > wanted && r.started_at.is_some())
    {
        return Err(ApiError::Conflict(
            "a round that already started cannot be removed".into(),
        ));
    }
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM event_round WHERE event_id = ? AND number > ?")
        .bind(event_id)
        .bind(wanted)
        .execute(&mut *tx)
        .await?;
    for (n, r) in rounds.iter().enumerate() {
        sqlx::query(
            "INSERT INTO event_round (event_id, number, name, minutes, scheduled_at, keep_top, min_flags) VALUES (?, ?, ?, ?, ?, ?, ?) ON CONFLICT(event_id, number) DO UPDATE SET name = excluded.name, minutes = excluded.minutes, scheduled_at = excluded.scheduled_at, keep_top = excluded.keep_top, min_flags = excluded.min_flags",
        )
        .bind(event_id)
        .bind(i64::try_from(n + 1).unwrap_or(i64::MAX))
        .bind(r.name.trim())
        .bind(r.minutes)
        .bind(r.scheduled_at)
        .bind(r.keep_top)
        .bind(r.min_flags)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(
        "UPDATE event SET rounds_enabled = ?, rounds_lock_late = COALESCE(?, rounds_lock_late) WHERE id = ?",
    )
    .bind(enabled)
    .bind(lock_late)
    .bind(event_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// The round that is running: begun (by hand or at its set time) and not over, neither ended by
/// hand nor out of time. If several are open, the latest, because starting a round ends the one
/// before it.
pub fn current(rounds: &[RoundRow], now: i64) -> Option<&RoundRow> {
    rounds
        .iter()
        .filter(|r| r.begun(now) && r.over_at(now).is_none())
        .max_by_key(|r| r.number)
}

/// Whether rounds are on, at least one is set up, and none is running at `now`: before the
/// first round, during the rest between two, or after the last. Play waits for a round.
pub async fn between_rounds(pool: &SqlitePool, event_id: i64, now: i64) -> Result<bool, ApiError> {
    if !enabled(pool, event_id).await? {
        return Ok(false);
    }
    let rounds = list(pool, event_id).await?;
    Ok(!rounds.is_empty() && current(&rounds, now).is_none())
}

/// The first round that has not begun.
pub fn next(rounds: &[RoundRow], now: i64) -> Option<&RoundRow> {
    rounds.iter().find(|r| !r.begun(now))
}

/// Starts a round now, by hand, whatever its set time. Any round still running ends at the
/// same moment.
pub async fn start(
    pool: &SqlitePool,
    event_id: i64,
    number: i64,
    now: i64,
) -> Result<(), ApiError> {
    if !enabled(pool, event_id).await? {
        return Err(ApiError::Conflict(
            "rounds are not turned on for this event".into(),
        ));
    }
    let rounds = list(pool, event_id).await?;
    let round = rounds
        .iter()
        .find(|r| r.number == number)
        .ok_or(ApiError::NotFound)?;
    if round.begun(now) {
        return Err(ApiError::Conflict("that round already started".into()));
    }
    // Rounds run in order. Starting one ends the round before it and retires its challenges,
    // which cannot be undone, so a later round started by mistake must not end an earlier one.
    if let Some(later) = rounds.iter().find(|r| r.number > number && r.begun(now)) {
        return Err(ApiError::Conflict(format!(
            "{} already started, and rounds run in order",
            later.label()
        )));
    }
    if let Some(earlier) = rounds.iter().find(|r| r.number < number && !r.begun(now)) {
        return Err(ApiError::Conflict(format!(
            "start {} first: rounds run in order",
            earlier.label()
        )));
    }
    let mut tx = pool.begin().await?;
    sqlx::query(
        "UPDATE event_round SET ended_at = ? WHERE event_id = ? AND ended_at IS NULL AND number <> ? AND (started_at IS NOT NULL OR scheduled_at <= ?)",
    )
    .bind(now)
    .bind(event_id)
    .bind(number)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE event_round SET started_at = ? WHERE event_id = ? AND number = ?")
        .bind(now)
        .bind(event_id)
        .bind(number)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Ends a running round now. The countdown stops; nothing else changes.
pub async fn end(pool: &SqlitePool, event_id: i64, number: i64, now: i64) -> Result<(), ApiError> {
    let done = sqlx::query(
        "UPDATE event_round SET ended_at = ? WHERE event_id = ? AND number = ? AND ended_at IS NULL AND (started_at IS NOT NULL OR scheduled_at <= ?)",
    )
    .bind(now)
    .bind(event_id)
    .bind(number)
    .bind(now)
    .execute(pool)
    .await?
    .rows_affected();
    if done == 0 {
        return Err(ApiError::Conflict("that round is not running".into()));
    }
    Ok(())
}

/// What a player sees: the running round and its own countdown, and the next round with the
/// time it starts, when it has one.
pub fn player_view(rounds: &[RoundRow], now: i64) -> Value {
    let one = |r: &RoundRow| {
        json!({
            "number": r.number,
            "name": r.name,
            "minutes": r.minutes,
            "started_at": r.begun(now).then(|| r.begins_at()).flatten(),
            "starts_at": r.begins_at(),
            "ends_at": r.ends_at(),
            "min_flags": r.min_flags,
            // waiting, running or over, and for a round that is over how long it lasted.
            "state": if r.over_at(now).is_some() {
                "over"
            } else if r.begun(now) {
                "running"
            } else {
                "waiting"
            },
            "lasted_secs": r.over_at(now).zip(r.begins_at()).map(|(over, begin)| (over - begin).max(0)),
        })
    };
    json!({
        "total": rounds.len(),
        // Every round, so a player sees how long each lasts, when it starts, and how many
        // flags in all it takes to continue after it.
        "rounds": rounds.iter().map(one).collect::<Vec<_>>(),
        "current": current(rounds, now).map(one),
        "next": next(rounds, now).map(one),
    })
}

/// Retires the challenges deployed for every round that is over and not yet closed: published
/// and released before the round ended. Challenges that open later, for the next round, are left
/// alone. Returns how many challenges were retired. Called every few seconds and again whenever a
/// round is started or ended by hand.
pub async fn close_over(state: &crate::state::AppState, event_id: i64) -> Result<u64, ApiError> {
    let now = state.now();
    let mut retired = 0;
    for round in list(&state.pool, event_id).await? {
        if round.closed_at.is_some() {
            continue;
        }
        let Some(at) = round.over_at(now) else {
            continue;
        };
        let done = sqlx::query(
            "UPDATE challenge SET state = 'retired' WHERE event_id = ? AND state = 'published' AND (release_at IS NULL OR release_at < ?)",
        )
        .bind(event_id)
        .bind(at)
        .execute(&state.pool)
        .await?
        .rows_affected();
        sqlx::query("UPDATE event_round SET closed_at = ? WHERE event_id = ? AND number = ?")
            .bind(now)
            .bind(event_id)
            .bind(round.number)
            .execute(&state.pool)
            .await?;
        retired += done;
        crate::monitor_store::audit(
            &state.pool,
            now,
            None,
            "round_closed",
            "event",
            event_id,
            &format!("round {}: {done} challenges retired", round.number),
        )
        .await?;
        if let Ok(event) = crate::event_store::by_id(&state.pool, event_id).await {
            state.notify(&event.slug);
        }
    }
    Ok(retired)
}

/// `close_over` for every event that uses rounds.
pub async fn close_all(state: &crate::state::AppState) -> Result<u64, ApiError> {
    let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM event WHERE rounds_enabled = 1")
        .fetch_all(&state.pool)
        .await?;
    let mut total = 0;
    for id in ids {
        total += close_over(state, id).await?;
    }
    Ok(total)
}

/// The participant row a scorer stands for.
fn ids(scorer: Scorer) -> (Option<i64>, Option<i64>) {
    match scorer {
        Scorer::User(id) => (Some(id), None),
        Scorer::Team(id) => (None, Some(id)),
    }
}

/// Whether the challenges are closed to this participant: rounds are on and they are locked.
pub async fn is_locked(pool: &SqlitePool, event_id: i64, scorer: Scorer) -> Result<bool, ApiError> {
    let (user, team) = ids(scorer);
    let at: Option<Option<i64>> = sqlx::query_scalar(
        "SELECT p.locked_at FROM event_participant p JOIN event e ON e.id = p.event_id WHERE p.event_id = ? AND e.rounds_enabled = 1 AND (p.user_id = ? OR p.team_id = ?)",
    )
    .bind(event_id)
    .bind(user)
    .bind(team)
    .fetch_optional(pool)
    .await?;
    Ok(at.flatten().is_some())
}

/// Locks or unlocks one participant by its row. False when there is no such participant.
pub async fn set_locked(
    pool: &SqlitePool,
    event_id: i64,
    participant_id: i64,
    lock: bool,
    after_round: Option<i64>,
    now: i64,
) -> Result<bool, ApiError> {
    let done = if lock {
        sqlx::query("UPDATE event_participant SET locked_at = COALESCE(locked_at, ?), locked_after_round = COALESCE(locked_after_round, ?) WHERE id = ? AND event_id = ?")
            .bind(now)
            .bind(after_round)
            .bind(participant_id)
            .bind(event_id)
            .execute(pool)
            .await?
    } else {
        sqlx::query("UPDATE event_participant SET locked_at = NULL, locked_after_round = NULL WHERE id = ? AND event_id = ?")
            .bind(participant_id)
            .bind(event_id)
            .execute(pool)
            .await?
    };
    Ok(done.rows_affected() > 0)
}

/// A participant who registers once a round with places or a minimum of flags to continue is
/// over did not play that round, so cannot have qualified: they start locked after it, as the
/// players cut there are. An organizer can still let them in. Does nothing when the event turned
/// this off. Returns whether they were locked.
pub async fn lock_if_late(
    pool: &SqlitePool,
    event_id: i64,
    scorer: Scorer,
    now: i64,
) -> Result<bool, ApiError> {
    if !enabled(pool, event_id).await? || !lock_late_enabled(pool, event_id).await? {
        return Ok(false);
    }
    let Some(cut) = list(pool, event_id)
        .await?
        .into_iter()
        .filter(|r| r.over_at(now).is_some() && (r.keep_top.is_some() || r.min_flags.is_some()))
        .map(|r| r.number)
        .max()
    else {
        return Ok(false);
    };
    let (user, team) = ids(scorer);
    let done = sqlx::query(
        "UPDATE event_participant SET locked_at = ?, locked_after_round = ? WHERE event_id = ? AND (user_id = ? OR team_id = ?) AND locked_at IS NULL",
    )
    .bind(now)
    .bind(cut)
    .bind(event_id)
    .bind(user)
    .bind(team)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Releases everyone. Returns how many were locked.
pub async fn unlock_all(pool: &SqlitePool, event_id: i64) -> Result<u64, ApiError> {
    Ok(sqlx::query(
        "UPDATE event_participant SET locked_at = NULL, locked_after_round = NULL WHERE event_id = ? AND locked_at IS NOT NULL",
    )
    .bind(event_id)
    .execute(pool)
    .await?
    .rows_affected())
}

/// The scorer a participant row stands for.
pub async fn scorer_of_row(
    pool: &SqlitePool,
    event_id: i64,
    participant_id: i64,
) -> Result<Option<Scorer>, ApiError> {
    let row: Option<(Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT user_id, team_id FROM event_participant WHERE id = ? AND event_id = ?",
    )
    .bind(participant_id)
    .bind(event_id)
    .fetch_optional(pool)
    .await?;
    Ok(match row {
        Some((Some(u), _)) => Some(Scorer::User(u)),
        Some((None, Some(t))) => Some(Scorer::Team(t)),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(
        number: i64,
        started: Option<i64>,
        scheduled: Option<i64>,
        ended: Option<i64>,
    ) -> RoundRow {
        RoundRow {
            number,
            name: String::new(),
            minutes: 55,
            started_at: started,
            ended_at: ended,
            scheduled_at: scheduled,
            keep_top: None,
            min_flags: None,
            closed_at: None,
        }
    }

    #[test]
    fn the_running_round_is_the_latest_one_begun_and_not_ended() {
        assert!(current(&[r(1, None, None, None)], 100).is_none());
        let rounds = [
            r(1, Some(10), None, Some(20)),
            r(2, Some(30), None, None),
            r(3, None, None, None),
        ];
        assert_eq!(current(&rounds, 100).map(|x| x.number), Some(2));
        assert!(current(&[r(1, Some(10), None, Some(20))], 100).is_none());
    }

    #[test]
    fn a_round_whose_time_ran_out_is_not_running_any_more() {
        let rounds = [
            r(1, Some(1_000), None, None),
            r(2, None, Some(1_000_000), None),
        ];
        let end = rounds[0].ends_at().unwrap();
        assert_eq!(current(&rounds, end - 1).map(|x| x.number), Some(1));
        assert!(
            current(&rounds, end).is_none(),
            "over by time, before the next one"
        );
        assert_eq!(next(&rounds, end).map(|x| x.number), Some(2));
    }

    #[test]
    fn a_round_with_a_set_time_begins_by_itself_when_the_time_comes() {
        let rounds = [r(1, None, Some(1_000), None), r(2, None, Some(5_000), None)];
        assert!(current(&rounds, 999).is_none());
        assert_eq!(next(&rounds, 999).map(|x| x.number), Some(1));
        assert_eq!(current(&rounds, 1_000).map(|x| x.number), Some(1));
        assert_eq!(next(&rounds, 1_000).map(|x| x.number), Some(2));
        // The second begins and the first is over, with nothing written in between.
        assert_eq!(current(&rounds, 5_000).map(|x| x.number), Some(2));
    }

    #[test]
    fn a_round_is_over_when_ended_by_hand_or_when_its_time_runs_out() {
        let by_hand = r(1, Some(0), None, Some(900));
        assert_eq!(by_hand.over_at(1_000), Some(900));
        let timed = r(1, Some(0), None, None);
        assert_eq!(timed.over_at(55 * 60 - 1), None);
        assert_eq!(timed.over_at(55 * 60), Some(55 * 60));
        assert_eq!(
            r(1, None, Some(10_000), None).over_at(50),
            None,
            "not begun"
        );
    }

    #[test]
    fn starting_by_hand_wins_over_a_set_time() {
        let rounds = [r(1, Some(500), Some(1_000), None)];
        assert_eq!(rounds[0].begins_at(), Some(500));
        assert!(rounds[0].begun(600));
    }

    #[test]
    fn each_round_tells_whether_it_waits_runs_or_is_over_and_how_long_it_lasted() {
        let rounds = [
            r(1, Some(1_000), None, Some(1_120)),
            r(2, Some(2_000), None, None),
            r(3, None, Some(9_000), None),
        ];
        let v = player_view(&rounds, 2_500);
        assert_eq!(v["rounds"][0]["state"], "over");
        assert_eq!(
            v["rounds"][0]["lasted_secs"], 120,
            "ended by hand after two minutes"
        );
        assert_eq!(v["rounds"][1]["state"], "running");
        assert!(v["rounds"][1]["lasted_secs"].is_null());
        assert_eq!(v["rounds"][2]["state"], "waiting");
        // Run out of time: it lasted its whole length.
        let v = player_view(&rounds, 2_000 + 55 * 60);
        assert_eq!(v["rounds"][1]["state"], "over");
        assert_eq!(v["rounds"][1]["lasted_secs"], 55 * 60);
    }

    #[test]
    fn players_see_the_countdown_of_the_running_round_and_when_the_next_starts() {
        let rounds = [r(1, Some(1_000), None, None), r(2, None, Some(9_000), None)];
        let v = player_view(&rounds, 2_000);
        assert_eq!(v["total"], 2);
        assert_eq!(v["current"]["number"], 1);
        assert_eq!(v["current"]["ends_at"], 1_000 + 55 * 60);
        assert_eq!(v["next"]["number"], 2);
        assert_eq!(v["next"]["starts_at"], 9_000);
        assert!(v["next"]["started_at"].is_null());
    }
}
