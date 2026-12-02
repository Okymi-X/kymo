//! The guard: how full a lab host is, and whether it may take one more instance.
//!
//! Fullness is a percentage, rounded up, the highest of instance slots, memory and disk. Memory
//! is counted by real use by default (`actual`): a manifest's figure only counts for instances
//! still starting, whose real use is not known yet. With `manifest`, the sum of what the running
//! instances' manifests declare also counts, whichever is higher. At or above the guard the host
//! takes no new instance, and it takes them again only 5 points below (hysteresis). A start is
//! admitted only if the fullness with it added, at its manifest memory, stays at or below the
//! guard, so the room above the guard is a buffer that is never handed out.

use serde::{Deserialize, Serialize};

/// How memory is counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    #[default]
    Actual,
    Manifest,
}

/// How the platform wants this host guarded. Sent with every start; the last one received is
/// also what the health answer reports against. Absent means no guard, as before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Admission {
    /// 1 to 100. None switches the guard off.
    #[serde(default)]
    pub guard_pct: Option<u32>,
    /// Memory kept for the machine itself. None is the larger of 4 GiB and 10 percent.
    #[serde(default)]
    pub headroom_mb: Option<u64>,
    #[serde(default)]
    pub basis: Basis,
    /// How long a new instance counts at its manifest memory. None: 20 seconds for a container,
    /// its boot time for a machine.
    #[serde(default)]
    pub settle_secs: Option<u32>,
}

/// Points below the guard at which a guarded host takes instances again.
pub const HYSTERESIS: u32 = 5;

/// Free disk below which nothing new starts, whatever the percentages say.
pub const DISK_FLOOR_MB: u64 = 1024;

/// The machine and what is asked of it, in MiB.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Usage {
    pub mem_total_mb: u64,
    /// Real use: total minus what the kernel says is available.
    pub mem_used_mb: u64,
    /// Manifest memory of instances accepted but not settled yet.
    pub memory_starting_mb: u64,
    /// Manifest memory of every instance, running or starting.
    pub memory_reserved_mb: u64,
    pub disk_total_mb: u64,
    pub disk_free_mb: u64,
    /// Running plus starting.
    pub instances: u64,
    pub max_instances: u64,
}

/// The memory kept free for the machine when nothing is set: a tenth of its RAM, but at least
/// 1 GiB (a small machine needs a margin to stay up) and at most 5 GiB (a big one does not need
/// more than that). An organizer can set any value per lab host.
pub const HEADROOM_MIN_MB: u64 = 1024;
pub const HEADROOM_MAX_MB: u64 = 5 * 1024;

pub fn default_headroom(total_mb: u64) -> u64 {
    (total_mb / 10).clamp(HEADROOM_MIN_MB, HEADROOM_MAX_MB)
}

fn pct_up(used: u64, total: u64) -> u32 {
    if total == 0 {
        return if used == 0 { 0 } else { 100 };
    }
    let pct = used.saturating_mul(100).div_ceil(total);
    u32::try_from(pct.min(100)).unwrap_or(100)
}

/// Fullness, 0 to 100, rounded up. A machine whose memory or disk is unknown (total 0) is
/// measured by what is known.
pub fn fullness(u: &Usage, a: &Admission) -> u32 {
    let slots = pct_up(u.instances, u.max_instances);
    let memory = if u.mem_total_mb == 0 {
        0
    } else {
        let usable = u.mem_total_mb.saturating_sub(
            a.headroom_mb
                .unwrap_or_else(|| default_headroom(u.mem_total_mb)),
        );
        let actual = pct_up(u.mem_used_mb.saturating_add(u.memory_starting_mb), usable);
        match a.basis {
            Basis::Actual => actual,
            Basis::Manifest => actual.max(pct_up(u.memory_reserved_mb, usable)),
        }
    };
    let disk = if u.disk_total_mb == 0 {
        0
    } else {
        pct_up(
            u.disk_total_mb.saturating_sub(u.disk_free_mb),
            u.disk_total_mb,
        )
    };
    slots.max(memory).max(disk)
}

/// The guard's next state for the fullness now: on at the guard, off again only below the
/// hysteresis band.
pub fn next_active(active: bool, fullness: u32, guard: Option<u32>) -> bool {
    match guard {
        None => false,
        Some(g) if fullness >= g => true,
        Some(g) if fullness < g.saturating_sub(HYSTERESIS) => false,
        Some(_) => active,
    }
}

/// Why a start is refused, in words for the platform and the organizer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Guard { fullness: u32, guard: u32 },
    Slots,
    Disk,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Guard { fullness, guard } => write!(
                f,
                "the lab host is full: {fullness}% with this instance, its guard is {guard}%"
            ),
            Refusal::Slots => write!(f, "the lab host is full: every instance slot is taken"),
            Refusal::Disk => write!(f, "the lab host is full: its disk is almost full"),
        }
    }
}

/// Whether one more instance with `footprint_mb` of manifest memory may start, given what is
/// there now and whether the guard is on.
pub fn admit(u: &Usage, a: &Admission, footprint_mb: u64, active: bool) -> Result<(), Refusal> {
    if u.instances.saturating_add(1) > u.max_instances {
        return Err(Refusal::Slots);
    }
    if u.disk_total_mb > 0 && u.disk_free_mb < DISK_FLOOR_MB {
        return Err(Refusal::Disk);
    }
    let Some(guard) = a.guard_pct else {
        return Ok(());
    };
    let now = fullness(u, a);
    if next_active(active, now, Some(guard)) {
        return Err(Refusal::Guard {
            fullness: now,
            guard,
        });
    }
    let with = Usage {
        instances: u.instances + 1,
        memory_starting_mb: u.memory_starting_mb + footprint_mb,
        memory_reserved_mb: u.memory_reserved_mb + footprint_mb,
        ..*u
    };
    let after = fullness(&with, a);
    if after > guard {
        return Err(Refusal::Guard {
            fullness: after,
            guard,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host() -> Usage {
        Usage {
            mem_total_mb: 64 * 1024,
            mem_used_mb: 8 * 1024,
            disk_total_mb: 100_000,
            disk_free_mb: 80_000,
            max_instances: 1000,
            ..Usage::default()
        }
    }

    fn guard(pct: u32) -> Admission {
        Admission {
            guard_pct: Some(pct),
            headroom_mb: Some(0),
            ..Admission::default()
        }
    }

    #[test]
    fn fullness_is_the_highest_ratio_rounded_up() {
        let a = guard(80);
        assert_eq!(fullness(&host(), &a), 20, "disk 20, memory 12.5 up to 13");
        let u = Usage {
            instances: 501,
            ..host()
        };
        assert_eq!(fullness(&u, &a), 51, "slots, 50.1 rounded up");
    }

    #[test]
    fn headroom_is_taken_off_the_memory_first() {
        let u = Usage {
            mem_total_mb: 20_480,
            mem_used_mb: 8_192,
            ..Usage::default()
        };
        // 20 GiB minus the 2 GiB default (a tenth) leaves 18 GiB: 8 of 18 is 44.4, rounded up.
        assert_eq!(fullness(&u, &Admission::default()), 45);
    }

    #[test]
    fn the_default_headroom_is_a_tenth_between_one_and_five_gib() {
        assert_eq!(
            default_headroom(4 * 1024),
            1024,
            "a small machine keeps the floor"
        );
        assert_eq!(default_headroom(8 * 1024), 1024);
        assert_eq!(default_headroom(32 * 1024), 3276, "a tenth, rounded down");
        assert_eq!(
            default_headroom(256 * 1024),
            5 * 1024,
            "a big machine stops at the cap"
        );
        assert_eq!(default_headroom(0), 1024);
    }

    #[test]
    fn the_manifest_basis_counts_declared_memory_when_it_is_higher() {
        let u = Usage {
            mem_used_mb: 1_000,
            memory_reserved_mb: 32 * 1024,
            ..host()
        };
        let mut a = guard(90);
        assert_eq!(fullness(&u, &a), 20, "actual: real use and disk");
        a.basis = Basis::Manifest;
        assert_eq!(fullness(&u, &a), 50);
    }

    #[test]
    fn the_guard_holds_until_five_points_below() {
        assert!(next_active(false, 80, Some(80)));
        assert!(next_active(true, 77, Some(80)), "still in the band");
        assert!(!next_active(true, 74, Some(80)));
        assert!(!next_active(false, 79, Some(80)));
        assert!(!next_active(true, 100, None), "no guard, never on");
    }

    #[test]
    fn a_start_that_would_pass_the_guard_is_refused_and_the_buffer_stays_free() {
        let a = Admission {
            guard_pct: Some(80),
            headroom_mb: Some(0),
            ..Admission::default()
        };
        let u = Usage {
            mem_total_mb: 10_000,
            mem_used_mb: 7_000,
            max_instances: 100,
            ..Usage::default()
        };
        assert!(
            admit(&u, &a, 1_000, false).is_ok(),
            "70 + 10 = 80, at the guard"
        );
        assert!(matches!(
            admit(&u, &a, 1_001, false),
            Err(Refusal::Guard { .. })
        ));
    }

    #[test]
    fn accepted_starts_count_at_once_so_a_burst_stops_at_the_guard() {
        let a = guard(100);
        let mut u = Usage {
            mem_total_mb: 5 * 512,
            max_instances: 100,
            ..Usage::default()
        };
        let mut accepted = 0;
        for _ in 0..20 {
            if admit(&u, &a, 512, false).is_ok() {
                accepted += 1;
                u.instances += 1;
                u.memory_starting_mb += 512;
                u.memory_reserved_mb += 512;
            }
        }
        assert_eq!(accepted, 5);
    }

    #[test]
    fn slots_and_disk_refuse_even_without_a_guard() {
        let a = Admission::default();
        let full = Usage {
            instances: 10,
            max_instances: 10,
            ..host()
        };
        assert_eq!(admit(&full, &a, 1, false), Err(Refusal::Slots));
        let disk = Usage {
            disk_free_mb: 10,
            ..host()
        };
        assert_eq!(admit(&disk, &a, 1, false), Err(Refusal::Disk));
        assert!(
            admit(&host(), &a, 1_000_000, false).is_ok(),
            "no guard, no memory limit"
        );
    }

    #[test]
    fn an_unknown_machine_is_measured_by_its_slots() {
        let u = Usage {
            instances: 3,
            max_instances: 6,
            ..Usage::default()
        };
        assert_eq!(fullness(&u, &guard(80)), 50);
    }
}
