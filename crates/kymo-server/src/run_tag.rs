//! The mark this platform puts on every instance it starts. The id a runtime stores is
//! `<tag>-<run id>`, so several platforms (staging and production, say) can share one lab host
//! or one Docker daemon without taking each other's instances for orphans, and without two
//! platforms' run 5 colliding on the lab host. The tag is made once and kept in the database, so
//! it survives restarts and travels with a restored backup.

use std::collections::HashSet;

use sqlx::SqlitePool;

use crate::error::ApiError;
use crate::vpn_store;

const KEY: &str = "instance_tag";

/// This platform's tag: 8 lowercase hex characters, made on first use.
pub async fn tag(pool: &SqlitePool) -> Result<String, ApiError> {
    if let Some(tag) = vpn_store::setting(pool, KEY).await? {
        return Ok(tag);
    }
    let fresh: String = rand::random::<[u8; 4]>()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    // Two first uses at once keep whichever was written first.
    sqlx::query("INSERT OR IGNORE INTO setting (key, value) VALUES (?, ?)")
        .bind(KEY)
        .bind(&fresh)
        .execute(pool)
        .await?;
    Ok(vpn_store::setting(pool, KEY).await?.unwrap_or(fresh))
}

/// The id a runtime is given for a run.
pub fn runtime_id(tag: &str, run_id: i64) -> String {
    format!("{tag}-{run_id}")
}

/// The prefix every one of this platform's runtime ids starts with.
pub fn prefix(tag: &str) -> String {
    format!("{tag}-")
}

/// Whether a runtime id is one of this platform's. A bare number was given by this platform
/// before ids were marked, so it is taken as its own.
pub fn is_ours(tag: &str, instance_id: &str) -> bool {
    kymo_lab::protocol::owned_by(instance_id, Some(&prefix(tag)))
}

/// The runtime ids of these runs, in both the marked form and the bare form older runs have.
pub fn owned(tag: &str, runs: impl IntoIterator<Item = i64>) -> HashSet<String> {
    runs.into_iter()
        .flat_map(|id| [runtime_id(tag, id), id.to_string()])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_marked_and_only_this_platforms_count_as_ours() {
        assert_eq!(runtime_id("a1b2c3d4", 7), "a1b2c3d4-7");
        assert!(is_ours("a1b2c3d4", "a1b2c3d4-7"));
        assert!(
            is_ours("a1b2c3d4", "7"),
            "an id from before ids were marked"
        );
        assert!(!is_ours("a1b2c3d4", "ffff0000-7"));
        assert!(!is_ours("a1b2c3d4", ""));
        let set = owned("a1b2c3d4", [7]);
        assert!(set.contains("a1b2c3d4-7") && set.contains("7"));
    }
}
