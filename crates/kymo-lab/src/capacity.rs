//! What the lab host's machine has left, read from the kernel: memory from `/proc/meminfo`
//! (`MemAvailable`), disk from `statvfs` of the data directory, CPU from `/proc/stat` deltas.

use std::path::Path;
use std::sync::Mutex;

const MIB: u64 = 1024 * 1024;

/// The machine's memory and disk, in MiB.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Machine {
    pub mem_total_mb: u64,
    pub mem_available_mb: u64,
    pub disk_total_mb: u64,
    pub disk_free_mb: u64,
}

/// Where the lab host reads its machine from. Tests give fixed numbers so a run does not depend
/// on the machine running it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MachineSource {
    #[default]
    Kernel,
    Fixed(Machine),
    /// Report nothing, like a lab host too old to know.
    None,
}

/// `MemTotal` and `MemAvailable` from the text of `/proc/meminfo`, in MiB.
pub fn parse_meminfo(text: &str) -> Option<(u64, u64)> {
    let field = |name: &str| {
        text.lines().find_map(|line| {
            let rest = line.strip_prefix(name)?.strip_prefix(':')?;
            let kib: u64 = rest.trim().trim_end_matches("kB").trim().parse().ok()?;
            Some(kib / 1024)
        })
    };
    let total = field("MemTotal")?;
    let available = field("MemAvailable")?;
    (total > 0).then_some((total, available.min(total)))
}

/// Total and idle jiffies from the first (`cpu`) line of `/proc/stat`.
pub fn parse_stat(text: &str) -> Option<(u64, u64)> {
    let line = text.lines().find(|l| l.starts_with("cpu "))?;
    let values: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    if values.len() < 4 {
        return None;
    }
    // idle plus iowait count as idle.
    let idle = values[3] + values.get(4).copied().unwrap_or(0);
    Some((values.iter().sum(), idle))
}

/// Busy percentage between two `/proc/stat` readings.
pub fn busy_pct(before: (u64, u64), after: (u64, u64)) -> Option<u32> {
    let total = after.0.checked_sub(before.0)?;
    let idle = after.1.checked_sub(before.1)?;
    if total == 0 {
        return None;
    }
    let busy = total.saturating_sub(idle).saturating_mul(100) / total;
    u32::try_from(busy.min(100)).ok()
}

/// Remembers the last `/proc/stat` reading, so each call gives the CPU use since the last one.
#[derive(Default)]
pub struct CpuMeter(Mutex<Option<(u64, u64)>>);

impl CpuMeter {
    pub fn sample(&self) -> Option<u32> {
        let now = parse_stat(&std::fs::read_to_string("/proc/stat").ok()?)?;
        let mut last = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let before = last.replace(now)?;
        busy_pct(before, now)
    }
}

/// Total and free space, in MiB, of the file system that holds `path`.
fn disk(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `c_path` is a valid NUL terminated string and `stat` is a plain out parameter that
    // lives for the whole call.
    let stat = unsafe {
        let mut stat: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c_path.as_ptr(), &mut stat) != 0 {
            return None;
        }
        stat
    };
    // The statvfs fields are 32 bits wide on some targets and 64 on others.
    #[allow(clippy::useless_conversion)]
    let (block, blocks, avail) = (
        u64::from(stat.f_frsize),
        u64::from(stat.f_blocks),
        u64::from(stat.f_bavail),
    );
    let total = blocks.saturating_mul(block) / MIB;
    // Space an unprivileged service may still use, not the blocks kept for root.
    let free = avail.saturating_mul(block) / MIB;
    (total > 0).then_some((total, free.min(total)))
}

impl MachineSource {
    /// The machine now, or `None` where it cannot be read (not Linux, a locked down /proc).
    pub fn read(&self, data_dir: &Path) -> Option<Machine> {
        match self {
            MachineSource::Fixed(m) => Some(*m),
            MachineSource::None => None,
            MachineSource::Kernel => {
                let meminfo = std::fs::read_to_string("/proc/meminfo").ok()?;
                let (mem_total_mb, mem_available_mb) = parse_meminfo(&meminfo)?;
                // A data directory that does not exist yet is on the root file system.
                let (disk_total_mb, disk_free_mb) =
                    disk(data_dir).or_else(|| disk(Path::new("/")))?;
                Some(Machine {
                    mem_total_mb,
                    mem_available_mb,
                    disk_total_mb,
                    disk_free_mb,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meminfo_gives_total_and_available_in_mib() {
        let text =
            "MemTotal:       65536000 kB\nMemFree:         1000 kB\nMemAvailable:   32768000 kB\n";
        assert_eq!(parse_meminfo(text), Some((64_000, 32_000)));
    }

    #[test]
    fn meminfo_without_the_fields_or_with_nonsense_gives_nothing() {
        assert_eq!(parse_meminfo("MemTotal: 1000 kB\n"), None);
        assert_eq!(parse_meminfo("MemTotal: x kB\nMemAvailable: 1 kB\n"), None);
        assert_eq!(parse_meminfo("MemTotal: 0 kB\nMemAvailable: 0 kB\n"), None);
        assert_eq!(
            parse_meminfo("MemTotalX: 2048 kB\nMemAvailable: 1024 kB\n"),
            None,
            "a prefix of another field name is not the field"
        );
        assert_eq!(
            parse_meminfo("MemTotal: 2048 kB\nMemAvailable: 4096 kB\n"),
            Some((2, 2)),
            "available never exceeds total"
        );
    }

    #[test]
    fn cpu_use_is_the_busy_share_between_two_readings() {
        let a = parse_stat("cpu  100 0 100 700 100 0 0 0 0 0\ncpu0 1 2 3 4\n").unwrap();
        assert_eq!(a, (1000, 800));
        let b = parse_stat("cpu  200 0 200 1300 300 0 0 0 0 0\n").unwrap();
        assert_eq!(busy_pct(a, b), Some(20));
        assert_eq!(
            busy_pct(b, a),
            None,
            "a counter that went back says nothing"
        );
        assert_eq!(parse_stat("cpu 1 2\n"), None);
    }

    #[test]
    fn this_machine_can_be_read_and_a_fixed_one_is_given_back() {
        let found = MachineSource::Kernel.read(Path::new("/nonexistent/kymo"));
        if cfg!(target_os = "linux") {
            let m = found.expect("Linux has /proc/meminfo and statvfs");
            assert!(m.mem_total_mb > 0 && m.disk_total_mb > 0);
        }
        let fixed = Machine {
            mem_total_mb: 1,
            ..Machine::default()
        };
        assert_eq!(
            MachineSource::Fixed(fixed).read(Path::new("/")),
            Some(fixed)
        );
        assert_eq!(MachineSource::None.read(Path::new("/")), None);
    }
}
