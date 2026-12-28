//! What a Linux server reports about itself, read from the text its kernel and tools print.
//!
//! Anything missing or unreadable becomes `None` or an empty list, never a made-up value.

use super::{ids::ServerId, report::Sections};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use ts_rs::TS;

/// How many processes to keep for each of "most CPU" and "most memory".
const TOP_PROCESSES: usize = 15;
const SECTOR_BYTES: u64 = 512;

/// Whether to watch a server, and how often. Off until the user turns it on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MonitoringPreference {
    pub server_id: ServerId,
    pub enabled: bool,
    pub interval_seconds: u32,
}

impl MonitoringPreference {
    pub fn validated(self) -> AppResult<Self> {
        if !(2..=3600).contains(&self.interval_seconds) {
            return Err(AppError::validation(
                "Readings can be 2 seconds to 1 hour apart.",
            ));
        }
        Ok(self)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MonitorSnapshot {
    pub hostname: String,
    pub os: Option<String>,
    pub kernel: String,
    pub architecture: String,
    pub uptime_seconds: f64,
    /// Over 1, 5 and 15 minutes.
    pub load: Option<[f32; 3]>,
    pub core_count: usize,
    /// Rates need two readings, so this and every other rate is missing from the first.
    pub cpu: Option<CpuUsage>,
    pub memory: Option<MemoryUsage>,
    pub mounts: Vec<MountUsage>,
    pub disks: Vec<DiskActivity>,
    pub networks: Vec<NetworkActivity>,
    /// `None` when the server has no `who` command.
    pub users: Option<Vec<SignedInUser>>,
    pub temperatures: Vec<Temperature>,
    pub processes: ProcessList,
}

/// Percentages of all cores together, from 0 to 100.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CpuUsage {
    pub total: f32,
    pub user: f32,
    pub system: f32,
    pub io_wait: f32,
    /// Time the host gave to other virtual machines.
    pub steal: f32,
    pub cores: Vec<f32>,
}

/// In bytes.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MemoryUsage {
    pub total: u64,
    pub used: u64,
    pub available: u64,
    pub cached: u64,
    pub swap_total: u64,
    pub swap_used: u64,
}

/// In bytes. `used` and `available` don't add up to `total` when space is reserved for root.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MountUsage {
    pub path: String,
    pub device: String,
    pub total: u64,
    pub used: u64,
    pub available: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DiskActivity {
    pub name: String,
    /// Bytes per second.
    pub read: Option<f64>,
    pub write: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NetworkActivity {
    pub name: String,
    /// Bytes per second.
    pub received: Option<f64>,
    pub sent: Option<f64>,
    /// Bytes since the server started.
    pub received_total: u64,
    pub sent_total: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SignedInUser {
    pub name: String,
    pub terminal: String,
    /// As the server prints it, in its own time zone.
    pub since: String,
    /// `None` for someone at the machine itself.
    pub from: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Temperature {
    pub name: String,
    pub celsius: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProcessList {
    pub total: usize,
    pub running: usize,
    /// The server hides other users' processes from this account.
    pub is_partial: bool,
    /// The busiest and the largest, not in order.
    pub top: Vec<ProcessUsage>,
}

/// Command lines are left out because they can hold passwords.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProcessUsage {
    pub pid: u32,
    pub name: String,
    pub user: Option<String>,
    /// Percent of one core, so a busy program can pass 100.
    pub cpu: Option<f32>,
    pub memory: u64,
}

/// Running totals from one reading, to compare the next one with.
#[derive(Debug, Clone, Default)]
pub struct Counters {
    uptime: f64,
    /// All cores together, then each core.
    cpu: Vec<CpuTimes>,
    disks: HashMap<String, [u64; 2]>,
    networks: HashMap<String, [u64; 2]>,
    /// By process id and start time, because ids are used again.
    processes: HashMap<(u32, u64), u64>,
}

#[derive(Debug, Clone, Copy, Default)]
struct CpuTimes {
    user: u64,
    system: u64,
    idle: u64,
    io_wait: u64,
    steal: u64,
}

impl CpuTimes {
    fn parse(line: &str) -> Option<Self> {
        let times: Vec<u64> = line
            .split_whitespace()
            .skip(1)
            .map_while(|word| word.parse().ok())
            .collect();
        let at = |index: usize| times.get(index).copied().unwrap_or(0);
        (times.len() >= 4).then(|| Self {
            user: at(0) + at(1),
            system: at(2) + at(5) + at(6),
            idle: at(3),
            io_wait: at(4),
            steal: at(7),
        })
    }

    fn total(self) -> u64 {
        self.user + self.system + self.idle + self.io_wait + self.steal
    }

    /// Waiting for a disk can be counted backwards by the kernel, so nothing goes below zero.
    fn since(self, earlier: Self) -> Self {
        Self {
            user: self.user.saturating_sub(earlier.user),
            system: self.system.saturating_sub(earlier.system),
            idle: self.idle.saturating_sub(earlier.idle),
            io_wait: self.io_wait.saturating_sub(earlier.io_wait),
            steal: self.steal.saturating_sub(earlier.steal),
        }
    }

    fn percent(self, part: u64) -> f32 {
        part as f32 * 100.0 / self.total().max(1) as f32
    }

    fn busy(self) -> f32 {
        self.percent(self.user + self.system + self.steal)
    }
}

struct Process {
    key: (u32, u64),
    name: String,
    is_running: bool,
    ticks: u64,
    memory: u64,
}

/// `None` when the answer isn't from a Linux server.
pub fn read(text: &str, earlier: Option<&Counters>) -> Option<(MonitorSnapshot, Counters)> {
    let sections = Sections::parse(text);
    let uptime: f64 = sections
        .first("uptime")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let cpu: Vec<CpuTimes> = sections.lines("cpu").filter_map(CpuTimes::parse).collect();
    let processes = processes(&sections);
    let counters = Counters {
        uptime,
        cpu,
        disks: disk_totals(&sections),
        networks: network_totals(&sections),
        processes: processes
            .iter()
            .map(|process| (process.key, process.ticks))
            .collect(),
    };
    // After a restart the totals begin again, so there is nothing to compare with.
    let earlier = earlier.filter(|earlier| earlier.uptime < uptime);
    let core_count = counters.cpu.len().saturating_sub(1);

    let mut system = sections.lines("system");
    let mut next = || system.next().unwrap_or_default().trim().to_owned();
    let (hostname, kernel, architecture) = (next(), next(), next());
    let snapshot = MonitorSnapshot {
        hostname,
        os: sections.first("os").and_then(os_name),
        kernel,
        architecture,
        uptime_seconds: uptime,
        load: sections.first("load").and_then(load),
        core_count,
        cpu: earlier.and_then(|earlier| cpu_usage(&counters.cpu, &earlier.cpu)),
        memory: memory(&sections),
        mounts: mounts(&sections),
        disks: rates(&counters.disks, &counters, earlier, |c| &c.disks)
            .map(|(name, _, [read, write])| DiskActivity { name, read, write })
            .collect(),
        networks: rates(&counters.networks, &counters, earlier, |c| &c.networks)
            .map(|(name, totals, [received, sent])| NetworkActivity {
                name,
                received,
                sent,
                received_total: totals[0],
                sent_total: totals[1],
            })
            .collect(),
        users: sections
            .has("users")
            .then(|| sections.lines("users").filter_map(signed_in).collect()),
        temperatures: temperatures(&sections),
        processes: process_list(processes, &sections, &counters, earlier),
    };
    Some((snapshot, counters))
}

fn os_name(line: &str) -> Option<String> {
    let name = line.split_once('=')?.1.trim().trim_matches(['"', '\'']);
    (!name.is_empty()).then(|| name.to_owned())
}

fn load(line: &str) -> Option<[f32; 3]> {
    let mut words = line.split_whitespace().map(|word| word.parse().ok());
    Some([words.next()??, words.next()??, words.next()??])
}

fn cpu_usage(now: &[CpuTimes], earlier: &[CpuTimes]) -> Option<CpuUsage> {
    // A core switched on or off in between would shift the others.
    if now.len() != earlier.len() {
        return None;
    }
    let mut changes = now.iter().zip(earlier).map(|(now, then)| now.since(*then));
    let all = changes.next().filter(|all| all.total() > 0)?;
    Some(CpuUsage {
        total: all.busy(),
        user: all.percent(all.user),
        system: all.percent(all.system),
        io_wait: all.percent(all.io_wait),
        steal: all.percent(all.steal),
        cores: changes.map(CpuTimes::busy).collect(),
    })
}

fn memory(sections: &Sections) -> Option<MemoryUsage> {
    let values: HashMap<&str, u64> = sections
        .lines("memory")
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            let kib: u64 = value.split_whitespace().next()?.parse().ok()?;
            Some((name, kib.saturating_mul(1024)))
        })
        .collect();
    let get = |name: &str| values.get(name).copied().unwrap_or(0);
    let total = values.get("MemTotal").copied()?;
    let cached = get("Cached") + get("Buffers") + get("SReclaimable");
    // Kernels before 3.14 don't estimate what is available.
    let available = values
        .get("MemAvailable")
        .copied()
        .unwrap_or_else(|| get("MemFree") + cached)
        .min(total);
    Some(MemoryUsage {
        total,
        used: total - available,
        available,
        cached,
        swap_total: get("SwapTotal"),
        swap_used: get("SwapTotal").saturating_sub(get("SwapFree")),
    })
}

fn mounts(sections: &Sections) -> Vec<MountUsage> {
    let mut seen = HashSet::new();
    sections
        .lines("mounts")
        .filter_map(|line| {
            let (device, rest) = line.split_once(char::is_whitespace)?;
            let mut rest = rest.trim_start();
            let mut word = || {
                let (word, after) = rest.split_once(char::is_whitespace)?;
                rest = after.trim_start();
                Some(word)
            };
            let mut kib = || word()?.parse::<u64>().ok()?.checked_mul(1024);
            let (total, used, available) = (kib()?, kib()?, kib()?);
            word()?;
            Some(MountUsage {
                path: rest.to_owned(),
                device: device.to_owned(),
                total,
                used,
                available,
            })
        })
        // One device can be mounted in many places. The first is where it really belongs.
        .filter(|mount| mount.total > 0 && seen.insert(mount.device.clone()))
        .collect()
}

fn disk_totals(sections: &Sections) -> HashMap<String, [u64; 2]> {
    const LAYERS: [&str; 6] = ["loop", "ram", "zram", "dm-", "sr", "fd"];
    let whole: HashSet<&str> = sections.lines("blocks").map(str::trim).collect();
    sections
        .lines("disks")
        .filter_map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            let name = *words.get(2)?;
            let is_disk =
                whole.contains(name) && !LAYERS.iter().any(|layer| name.starts_with(layer));
            let bytes = |index: usize| {
                let sectors: u64 = words.get(index)?.parse().ok()?;
                sectors.checked_mul(SECTOR_BYTES)
            };
            is_disk.then_some(())?;
            Some((name.to_owned(), [bytes(5)?, bytes(9)?]))
        })
        .collect()
}

fn network_totals(sections: &Sections) -> HashMap<String, [u64; 2]> {
    // The machine talking to itself, and the inside ends of container networks.
    const INTERNAL: [&str; 5] = ["veth", "br-", "docker", "virbr", "ifb"];
    sections
        .lines("network")
        .filter_map(|line| {
            let (name, totals) = line.split_once(':')?;
            let name = name.trim();
            let is_internal = name == "lo" || INTERNAL.iter().any(|start| name.starts_with(start));
            let totals: Vec<u64> = totals
                .split_whitespace()
                .map_while(|word| word.parse().ok())
                .collect();
            (!is_internal).then_some(())?;
            Some((name.to_owned(), [*totals.first()?, *totals.get(8)?]))
        })
        .collect()
}

type Rates = [Option<f64>; 2];

/// Totals with their change per second, by name.
fn rates<'a>(
    totals: &'a HashMap<String, [u64; 2]>,
    now: &'a Counters,
    earlier: Option<&'a Counters>,
    pick: impl Fn(&Counters) -> &HashMap<String, [u64; 2]> + 'a,
) -> impl Iterator<Item = (String, [u64; 2], Rates)> + 'a {
    let sorted: BTreeMap<_, _> = totals.iter().collect();
    sorted.into_iter().map(move |(name, &totals)| {
        let rate = |index: usize| {
            let earlier = earlier?;
            let before = pick(earlier).get(name)?[index];
            let change = totals[index].checked_sub(before)?;
            Some(change as f64 / (now.uptime - earlier.uptime))
        };
        (name.clone(), totals, [rate(0), rate(1)])
    })
}

/// `name  terminal  date time (from)`
fn signed_in(line: &str) -> Option<SignedInUser> {
    let (rest, from) = match line.trim_end().strip_suffix(')') {
        Some(line) => {
            let (rest, from) = line.rsplit_once('(')?;
            (rest, Some(from.to_owned()))
        }
        None => (line, None),
    };
    let mut words = rest.split_whitespace();
    let (name, terminal) = (words.next()?.to_owned(), words.next()?.to_owned());
    Some(SignedInUser {
        name,
        terminal,
        since: words.collect::<Vec<_>>().join(" "),
        from,
    })
}

/// Lines are `path:value`, from `/sys/class/hwmon` and `/sys/class/thermal`.
fn temperatures(sections: &Sections) -> Vec<Temperature> {
    let files: BTreeMap<&str, &str> = sections
        .lines("temperatures")
        .filter_map(|line| line.split_once(':'))
        .collect();
    let mut found = Vec::new();
    for (path, value) in &files {
        let Some((folder, file)) = path.rsplit_once('/') else {
            continue;
        };
        let name = if let Some(sensor) = file.strip_suffix("_input") {
            let chip = files.get(format!("{folder}/name").as_str());
            let label = files.get(format!("{folder}/{sensor}_label").as_str());
            match (chip, label) {
                (Some(chip), Some(label)) => format!("{chip} {label}"),
                (Some(name), None) | (None, Some(name)) => (*name).to_owned(),
                (None, None) => sensor.to_owned(),
            }
        } else if file == "temp" {
            match files.get(format!("{folder}/type").as_str()) {
                Some(name) => (*name).to_owned(),
                None => continue,
            }
        } else {
            continue;
        };
        // Broken sensors report impossible values.
        if let Ok(value) = value.trim().parse::<f32>()
            && (-50_000.0..=200_000.0).contains(&value)
            && value != 0.0
        {
            found.push(Temperature {
                name,
                celsius: value / 1000.0,
            });
        }
    }
    found
}

/// Lines are `pid state user-ticks system-ticks start pages name`.
fn processes(sections: &Sections) -> Vec<Process> {
    let page = sections
        .first("page")
        .and_then(|line| line.trim().parse().ok())
        .unwrap_or(4096_u64);
    sections
        .lines("processes")
        .filter_map(|line| {
            let mut words = line.splitn(7, ' ');
            let pid = words.next()?.parse().ok()?;
            let is_running = words.next()? == "R";
            let mut number = || words.next()?.parse::<u64>().ok();
            let (user, system, start, pages) = (number()?, number()?, number()?, number()?);
            Some(Process {
                key: (pid, start),
                name: words.next()?.to_owned(),
                is_running,
                ticks: user.saturating_add(system),
                memory: pages.saturating_mul(page),
            })
        })
        .collect()
}

fn process_list(
    mut processes: Vec<Process>,
    sections: &Sections,
    now: &Counters,
    earlier: Option<&Counters>,
) -> ProcessList {
    let owners: HashMap<u32, &str> = sections
        .lines("owners")
        .filter_map(|line| {
            let (path, user) = line.split_once(' ')?;
            Some((path.rsplit('/').next()?.parse().ok()?, user.trim()))
        })
        .collect();
    let (total, running) = (
        processes.len(),
        processes
            .iter()
            .filter(|process| process.is_running)
            .count(),
    );
    let is_partial = !processes.iter().any(|process| process.key.0 == 1);
    // One core's share of the ticks that passed.
    let ticks = earlier.and_then(|earlier| {
        let all = now.cpu.first()?.since(*earlier.cpu.first()?).total();
        let cores = now.cpu.len().saturating_sub(1).max(1);
        (all > 0).then(|| all as f32 / cores as f32)
    });
    let cpu = |process: &Process| {
        let before = earlier?.processes.get(&process.key)?;
        Some(process.ticks.saturating_sub(*before) as f32 * 100.0 / ticks?)
    };
    let mut kept = HashSet::new();
    processes.sort_by(|a, b| cpu(b).unwrap_or(-1.0).total_cmp(&cpu(a).unwrap_or(-1.0)));
    kept.extend(processes.iter().take(TOP_PROCESSES).map(|p| p.key));
    processes.sort_by_key(|process| std::cmp::Reverse(process.memory));
    kept.extend(processes.iter().take(TOP_PROCESSES).map(|p| p.key));
    ProcessList {
        total,
        running,
        is_partial,
        top: processes
            .iter()
            .filter(|process| kept.contains(&process.key))
            .map(|process| ProcessUsage {
                pid: process.key.0,
                name: process.name.clone(),
                user: owners.get(&process.key.0).map(|user| (*user).to_owned()),
                cpu: cpu(process),
                memory: process.memory,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: &str = "\
@@system\nci-01\n6.8.0-51-generic\nx86_64
@@os\nPRETTY_NAME=\"Ubuntu 24.04.1 LTS\"
@@uptime\n1000.00 1900.00
@@load\n0.14 0.20 0.30 1/270 999
@@cpu\ncpu  100 0 100 800 0 0 0 0 0 0\ncpu0 50 0 50 400 0 0 0 0 0 0\ncpu1 50 0 50 400 0 0 0 0 0 0
@@memory\nMemTotal: 1000 kB\nMemFree: 100 kB\nMemAvailable: 600 kB\nBuffers: 50 kB\nCached: 400 kB\nSwapTotal: 200 kB\nSwapFree: 150 kB
@@blocks\nsda\nloop0\ndm-0
@@disks\n 8 0 sda 10 0 100 5 10 0 200 5 0 0 0\n 8 1 sda1 10 0 100 5 10 0 200 5 0 0 0\n 7 0 loop0 1 0 1 1 1 0 1 1 0 0 0
@@network\n  eth0: 1000 1 0 0 0 0 0 0 2000 1 0 0 0 0 0 0\n    lo: 5 1 0 0 0 0 0 0 5 1 0 0 0 0 0 0\nveth1: 5 1 0 0 0 0 0 0 5 1 0 0 0 0 0 0
@@mounts\n/dev/sda1 1000 250 700 27% /\n/dev/sda1 1000 250 700 27% /var/lib/bind\n/dev/sdb1 10 5 5 50% /mnt/my disk
@@users\nsira pts/0 2026-12-29 05:00 (10.81.200.6)\nroot tty1 Dec 29 05:00
@@temperatures\n/sys/class/hwmon/hwmon0/name:coretemp\n/sys/class/hwmon/hwmon0/temp1_input:45500\n/sys/class/hwmon/hwmon0/temp1_label:Package id 0\n/sys/class/hwmon/hwmon0/temp2_input:-274000\n/sys/class/thermal/thermal_zone0/type:acpitz\n/sys/class/thermal/thermal_zone0/temp:30000
@@page\n4096
@@owners\n/proc/1 root\n/proc/42 www data
@@processes\n1 S 10 10 5 100 systemd\n42 R 100 0 900 10 my (odd) name";

    fn second() -> String {
        FIRST
            .replace("1000.00 1900.00", "1002.00 1902.00")
            .replace("cpu  100 0 100 800", "cpu  200 0 100 1100")
            .replace("cpu0 50 0 50 400", "cpu0 150 0 50 500")
            .replace("cpu1 50 0 50 400", "cpu1 50 0 50 600")
            .replace("sda 10 0 100 5 10 0 200", "sda 10 0 108 5 10 0 200")
            .replace("eth0: 1000", "eth0: 3000")
            .replace("42 R 100 0 900", "42 R 200 0 900")
    }

    #[test]
    fn the_first_reading_has_no_rates() {
        let (snapshot, _) = read(FIRST, None).unwrap();
        assert_eq!(snapshot.hostname, "ci-01");
        assert_eq!(snapshot.os.as_deref(), Some("Ubuntu 24.04.1 LTS"));
        assert_eq!(snapshot.core_count, 2);
        assert_eq!(snapshot.cpu, None);
        assert_eq!(snapshot.disks.len(), 1);
        assert_eq!(snapshot.disks[0].read, None);
        assert!(
            snapshot
                .processes
                .top
                .iter()
                .all(|process| process.cpu.is_none())
        );
        let memory = snapshot.memory.unwrap();
        assert_eq!((memory.used, memory.swap_used), (400 * 1024, 50 * 1024));
    }

    #[test]
    fn the_second_reading_measures_the_time_between() {
        let (_, counters) = read(FIRST, None).unwrap();
        let (snapshot, _) = read(&second(), Some(&counters)).unwrap();
        let cpu = snapshot.cpu.unwrap();
        assert_eq!((cpu.total, cpu.cores), (25.0, vec![50.0, 0.0]));
        assert_eq!(snapshot.disks[0].read, Some(2048.0));
        assert_eq!(snapshot.networks.len(), 1);
        assert_eq!(snapshot.networks[0].received, Some(1000.0));
        // 100 of the 200 ticks each core had.
        let busy = snapshot.processes.top.iter().find(|p| p.pid == 42).unwrap();
        assert_eq!(
            (busy.cpu, busy.name.as_str()),
            (Some(50.0), "my (odd) name")
        );
        assert_eq!(busy.user.as_deref(), Some("www data"));
    }

    #[test]
    fn a_restarted_server_is_not_compared_with_itself() {
        let (_, counters) = read(&second(), None).unwrap();
        assert_eq!(read(FIRST, Some(&counters)).unwrap().0.cpu, None);
    }

    #[test]
    fn lists_each_device_once_and_keeps_spaces_in_paths() {
        let paths: Vec<_> = read(FIRST, None).unwrap().0.mounts;
        let paths: Vec<_> = paths.iter().map(|mount| mount.path.as_str()).collect();
        assert_eq!(paths, ["/", "/mnt/my disk"]);
    }

    #[test]
    fn reads_users_and_ignores_broken_sensors() {
        let (snapshot, _) = read(FIRST, None).unwrap();
        let users = snapshot.users.unwrap();
        assert_eq!(users[0].from.as_deref(), Some("10.81.200.6"));
        assert_eq!(
            (users[1].from.as_deref(), users[1].since.as_str()),
            (None, "Dec 29 05:00")
        );
        let sensors: Vec<_> = snapshot
            .temperatures
            .iter()
            .map(|sensor| (sensor.name.as_str(), sensor.celsius))
            .collect();
        assert_eq!(sensors, [("coretemp Package id 0", 45.5), ("acpitz", 30.0)]);
    }

    #[test]
    fn missing_parts_stay_missing() {
        let (snapshot, _) = read("@@uptime\n5.0 1.0\n@@cpu\ngarbage", None).unwrap();
        assert_eq!(
            (snapshot.memory, snapshot.users, snapshot.load),
            (None, None, None)
        );
        assert!(snapshot.processes.is_partial);
        assert!(read("'/bin/sh' is not recognized", None).is_none());
    }

    proptest::proptest! {
        #[test]
        fn any_answer_is_safe_to_read(text in "(@@(uptime|cpu|mounts|disks|network|users|processes|temperatures|memory)\n([ -~]{0,40}\n){0,3}){0,6}") {
            let earlier = read(FIRST, None).unwrap().1;
            let _ = read(&text, Some(&earlier));
        }
    }
}
