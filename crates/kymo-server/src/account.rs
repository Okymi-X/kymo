//! Removing an account from the platform for good. Everything of the person goes: the sign in,
//! their sessions and tokens, their notices, their VPN profile, their place in events and their
//! team. A team they leave behind keeps going under its longest standing member, and the team's own
//! solves stay, so a team never loses points for a member who is gone. What was done under the
//! account in a team (a solve, a submission, a run) stays too, with no name on it.

use crate::error::ApiError;
use crate::state::AppState;
use crate::{instances, team_store, vpn};

/// What the account was removed with, for the organizer's confirmation and the audit log.
#[derive(Debug, Default)]
pub struct Removed {
    pub username: String,
    pub instances_stopped: usize,
    pub solo_events: usize,
}

/// Why this account cannot be removed, if it cannot: yourself, the built in console account, or
/// the last administrator.
pub async fn check(state: &AppState, actor: Option<i64>, id: i64) -> Result<String, ApiError> {
    if crate::users::console_id(&state.pool).await? == Some(id) {
        return Err(ApiError::NotFound);
    }
    let (username, role): (String, String) =
        sqlx::query_as("SELECT username, role FROM user WHERE id = ?")
            .bind(id)
            .fetch_optional(&state.pool)
            .await?
            .ok_or(ApiError::NotFound)?;
    if actor == Some(id) {
        return Err(ApiError::Conflict(
            "you cannot remove your own account".into(),
        ));
    }
    if role == "admin" {
        let admins: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM user WHERE role = 'admin' AND banned = 0 AND id <> ?",
        )
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
        if admins == 0 {
            return Err(ApiError::Conflict(
                "this is the last administrator: make another one first".into(),
            ));
        }
    }
    Ok(username)
}

/// Removes the account. The caller has run `check`.
pub async fn remove(state: &AppState, id: i64, username: String) -> Result<Removed, ApiError> {
    let _guard = state.write_lock.lock().await;
    // The events where this person plays alone, for their results and for telling open pages.
    let solo: Vec<(i64, String)> = sqlx::query_as(
        "SELECT e.id, e.slug FROM event e JOIN event_participant p ON p.event_id = e.id WHERE p.user_id = ?",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    let mut removed = Removed {
        username,
        solo_events: solo.len(),
        ..Removed::default()
    };

    // Their machines stop and their VPN profile is revoked first, so nothing keeps running.
    let live: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM instance WHERE user_id = ? AND state IN ('starting', 'running')",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    for instance in live {
        match instances::force_stop(state, instance).await {
            Ok(_) => removed.instances_stopped += 1,
            Err(e) => tracing::warn!("stopping instance {instance} of a removed account: {e:?}"),
        }
    }
    if let Err(e) = vpn::revoke_client(state, id).await {
        tracing::debug!("vpn revoke of a removed account {id}: {e:?}");
    }

    // The team: the owner leaving hands it to the longest standing member, the last one out
    // removes it.
    if let Some(team) = team_store::of_user(&state.pool, id).await? {
        team_store::remove_member(&state.pool, team.id, id).await?;
    }

    let mut tx = crate::db::begin_write(&state.pool).await?;
    for (event_id, _) in &solo {
        // Playing alone, the results are theirs: they go with the account.
        for sql in [
            "DELETE FROM solve WHERE event_id = ?1 AND participant_id = ?2",
            "DELETE FROM item_solve WHERE event_id = ?1 AND participant_id = ?2",
            "DELETE FROM flag_solve WHERE event_id = ?1 AND participant_id = ?2",
            "DELETE FROM submission WHERE event_id = ?1 AND participant_kind = 'user' AND participant_id = ?2",
            "DELETE FROM code_submission WHERE event_id = ?1 AND scorer_kind = 'user' AND scorer_id = ?2",
            "DELETE FROM instance WHERE event_id = ?1 AND scorer_kind = 'user' AND scorer_id = ?2",
        ] {
            sqlx::query(sql)
                .bind(event_id)
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
    }
    sqlx::query("DELETE FROM instance_user WHERE scorer_kind = 'user' AND scorer_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM hint_unlock WHERE participant_key = ?")
        .bind(format!("user:{id}"))
        .execute(&mut *tx)
        .await?;
    // What is left was done for a team: it stays, with no name on it (0 is nobody).
    for table in [
        "solve",
        "item_solve",
        "flag_solve",
        "submission",
        "code_submission",
        "instance",
        "duel_answer",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE {table} SET user_id = 0 WHERE user_id = ?"
        )))
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    // The sign in, sessions, tokens, notices, strikes, VPN rows and event places go by cascade.
    sqlx::query("DELETE FROM user WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    for (_, slug) in solo {
        state.notify(&slug);
    }
    Ok(removed)
}
