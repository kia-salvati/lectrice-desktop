//! How much memory this process can still get on Linux: what the kernel calls available plus free swap, or less when a
//! cgroup (a systemd unit, a container) limits the app. Beyond that the kernel kills a process without a word.

use std::fs;
use std::path::Path;

use super::system::{MEMINFO, meminfo_bytes};
use crate::platform::memory::AvailableMemory;

const AVAILABLE_KEY: &str = "MemAvailable";
const SWAP_FREE_KEY: &str = "SwapFree";
const OWN_CGROUP: &str = "/proc/self/cgroup";
const CGROUP_ROOT: &str = "/sys/fs/cgroup";
/// The line of `/proc/self/cgroup` for cgroup v2; v1 limits are not read.
const V2_PREFIX: &str = "0::/";
/// File cache the kernel gives back before it kills.
const CACHE_KEYS: [&str; 2] = ["inactive_file", "active_file"];

pub struct LinuxMemory;

impl AvailableMemory for LinuxMemory {
    fn available_bytes(&self) -> Option<u64> {
        let meminfo = fs::read_to_string(MEMINFO).ok()?;
        let swap_free = meminfo_bytes(&meminfo, SWAP_FREE_KEY).unwrap_or(0);
        let system = meminfo_bytes(&meminfo, AVAILABLE_KEY)? + swap_free;
        let own = fs::read_to_string(OWN_CGROUP).unwrap_or_default();
        Some(cgroup_bytes(Path::new(CGROUP_ROOT), &own, swap_free).map_or(system, |limited| limited.min(system)))
    }
}

/// The tightest limit of the app's cgroup and the ones above it; `None` when none is limited.
fn cgroup_bytes(root: &Path, own: &str, swap_free: u64) -> Option<u64> {
    let path = own.lines().find_map(|line| line.strip_prefix(V2_PREFIX))?;
    let group = root.join(path);
    group.ancestors().take_while(|dir| dir.starts_with(root)).filter_map(|dir| group_bytes(dir, swap_free)).min()
}

fn group_bytes(dir: &Path, swap_free: u64) -> Option<u64> {
    let number = |file: &str| fs::read_to_string(dir.join(file)).ok()?.trim().parse::<u64>().ok();
    // "max" (no limit) isn't a number.
    let limit = number("memory.max")?;
    let stat = fs::read_to_string(dir.join("memory.stat")).unwrap_or_default();
    let cache: u64 = stat
        .lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(key, _)| CACHE_KEYS.contains(key))
        .filter_map(|(_, value)| value.parse::<u64>().ok())
        .sum();
    let used = number("memory.current")?.saturating_sub(cache);
    let swap = number("memory.swap.max").map_or(swap_free, |max| max.saturating_sub(number("memory.swap.current").unwrap_or(0)).min(swap_free));
    Some(limit.saturating_sub(used) + swap)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1_000_000;

    fn group(dir: &Path, files: &[(&str, &str)]) {
        fs::create_dir_all(dir).unwrap();
        for (name, text) in files {
            fs::write(dir.join(name), text).unwrap();
        }
    }

    #[test]
    fn the_tightest_cgroup_above_the_app_counts() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("user.slice/app.scope");
        group(root.path(), &[("memory.stat", "")]);
        group(
            &root.path().join("user.slice"),
            &[
                ("memory.max", "900000000\n"),
                ("memory.current", "700000000\n"),
                ("memory.stat", "anon 1\ninactive_file 60000000\nactive_file 40000000\n"),
                ("memory.swap.max", "0\n"),
            ],
        );
        group(&app, &[("memory.max", "max\n"), ("memory.current", "500000000\n")]);

        assert_eq!(cgroup_bytes(root.path(), "0::/user.slice/app.scope\n", 50 * MB), Some(300 * MB));
        fs::write(app.join("memory.max"), "600000000\n").unwrap();
        assert_eq!(cgroup_bytes(root.path(), "0::/user.slice/app.scope\n", 50 * MB), Some(150 * MB), "with the swap it may use");
        assert_eq!(cgroup_bytes(root.path(), "1:memory:/x\n", 0), None);
    }

    #[test]
    fn this_computer_says_how_much_is_left() {
        assert!(LinuxMemory.available_bytes().unwrap() > MB);
    }
}
