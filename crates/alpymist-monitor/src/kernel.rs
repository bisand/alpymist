//! What the kernel says about the processor, memory and processes.
//!
//! Everything is read from `/proc` and `/sys` as text, by functions that take
//! the text, so what parses it is tested on what the kernel writes without a
//! kernel. Nothing here needs root, and nothing here waits.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A processor's time since boot, in the kernel's ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CpuTimes {
    /// Ticks spent doing anything but waiting.
    pub busy: u64,
    /// Ticks in all.
    pub total: u64,
}

/// The `cpu` lines of `/proc/stat`: the whole machine first, then each core.
#[must_use]
pub fn parse_stat(text: &str) -> Vec<CpuTimes> {
    text.lines()
        .filter(|l| l.starts_with("cpu"))
        .filter_map(|l| {
            let fields: Vec<u64> = l
                .split_whitespace()
                .skip(1)
                .map(|f| f.parse().unwrap_or(0))
                .collect();
            // user nice system idle iowait irq softirq steal; guest time is
            // already counted in user and nice.
            let total: u64 = fields.iter().take(8).sum();
            let idle = fields.get(3)? + fields.get(4).unwrap_or(&0);
            Some(CpuTimes {
                busy: total.saturating_sub(idle),
                total,
            })
        })
        .collect()
}

/// How busy a processor was between two readings, 0 to 1.
#[must_use]
pub fn load(before: CpuTimes, after: CpuTimes) -> f32 {
    let total = after.total.saturating_sub(before.total);
    if total == 0 {
        return 0.0;
    }
    let busy = after.busy.saturating_sub(before.busy).min(total);
    #[allow(clippy::cast_precision_loss)]
    let fraction = busy as f32 / total as f32;
    fraction
}

/// Memory and swap, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Memory {
    /// All of it.
    pub total: u64,
    /// What could be had without swapping: free, and cache that can go.
    pub available: u64,
    /// File cache and buffers the kernel would give back.
    pub cache: u64,
    /// Swap, all of it.
    pub swap_total: u64,
    /// Swap unused.
    pub swap_free: u64,
}

impl Memory {
    /// In use by programs and the kernel: what is not available.
    #[must_use]
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }

    /// Neither used nor cache.
    #[must_use]
    pub fn free(&self) -> u64 {
        self.total
            .saturating_sub(self.used())
            .saturating_sub(self.cache)
    }

    /// Swap in use.
    #[must_use]
    pub fn swap_used(&self) -> u64 {
        self.swap_total.saturating_sub(self.swap_free)
    }

    /// Used, as a fraction of all.
    #[must_use]
    pub fn fraction(&self) -> f32 {
        fraction(self.used(), self.total)
    }
}

/// `part` of `whole`, 0 to 1; 0 of nothing.
#[must_use]
pub fn fraction(part: u64, whole: u64) -> f32 {
    if whole == 0 {
        return 0.0;
    }
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    let f = (part.min(whole) as f64 / whole as f64) as f32;
    f
}

/// `/proc/meminfo`.
#[must_use]
pub fn parse_meminfo(text: &str) -> Memory {
    let mut kb: HashMap<&str, u64> = HashMap::new();
    for line in text.lines() {
        if let Some((key, value)) = line.split_once(':')
            && let Some(n) = value.split_whitespace().next()
            && let Ok(n) = n.parse()
        {
            kb.insert(key, n);
        }
    }
    let get = |k: &str| kb.get(k).copied().unwrap_or(0) * 1024;
    let total = get("MemTotal");
    // Kernels before 3.14 have no MemAvailable; free and cache is near it.
    let cache = (get("Buffers") + get("Cached") + get("SReclaimable")).saturating_sub(get("Shmem"));
    let available = kb
        .get("MemAvailable")
        .map_or(get("MemFree") + cache, |n| n * 1024);
    Memory {
        total,
        available: available.min(total),
        cache,
        swap_total: get("SwapTotal"),
        swap_free: get("SwapFree"),
    }
}

/// One process, as `/proc/PID/stat` has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Process {
    /// Its id.
    pub pid: u32,
    /// Its name, at most fifteen characters: the kernel's `comm`.
    pub name: String,
    /// Processor ticks spent, its own and the kernel's for it.
    pub ticks: u64,
    /// Resident memory, in pages.
    pub rss_pages: u64,
}

/// The kernel's flag for its own threads, in `stat`'s ninth field.
const PF_KTHREAD: u64 = 0x0020_0000;

/// `/proc/PID/stat`, or `None` for a kernel thread or what does not parse.
#[must_use]
pub fn parse_pid_stat(text: &str) -> Option<Process> {
    // The name is in brackets and may hold anything, brackets and spaces
    // included: it ends at the last bracket.
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let pid = text.get(..open)?.trim().parse().ok()?;
    let name = text.get(open + 1..close)?.to_owned();
    let rest: Vec<&str> = text.get(close + 1..)?.split_whitespace().collect();
    // rest[0] is field 3, the state.
    let field = |n: usize| rest.get(n - 3).and_then(|f| f.parse::<u64>().ok());
    if field(9)? & PF_KTHREAD != 0 {
        return None;
    }
    Some(Process {
        pid,
        name,
        ticks: field(14)? + field(15)?,
        rss_pages: field(24)?,
    })
}

/// A program's name from `/proc/PID/cmdline`: its first word's last part,
/// so `/usr/lib/firefox/firefox -contentproc` is `firefox`.
#[must_use]
pub fn command_name(cmdline: &[u8]) -> Option<String> {
    let first = cmdline.split(|b| *b == 0).next()?;
    let first = String::from_utf8_lossy(first);
    let first = first.split_whitespace().next()?;
    let name = first.rsplit('/').next()?;
    (!name.is_empty()).then(|| name.to_owned())
}

/// The processor's name from `/proc/cpuinfo`, without the trademarks and
/// the clock speed: `Intel Atom x5-Z8350`.
#[must_use]
pub fn parse_model(cpuinfo: &str) -> Option<String> {
    let raw = cpuinfo.lines().find_map(|l| {
        let (key, value) = l.split_once(':')?;
        matches!(key.trim(), "model name" | "Model" | "Hardware").then(|| value.trim())
    })?;
    let raw = raw.split(" @ ").next().unwrap_or(raw);
    let words: Vec<&str> = raw
        .split_whitespace()
        .map(|w| {
            w.trim_end_matches("(R)")
                .trim_end_matches("(TM)")
                .trim_end_matches("(tm)")
        })
        .filter(|w| !w.is_empty() && !matches!(*w, "CPU" | "Processor" | "processor"))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// Where the processor's temperature is read, found once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thermometer {
    files: Vec<PathBuf>,
}

/// Drivers whose sensors are the processor's, best first.
const HWMON: [&str; 5] = [
    "coretemp",
    "k10temp",
    "zenpower",
    "cpu_thermal",
    "soc_thermal",
];
/// Thermal zones that are the processor's, best first.
const ZONES: [&str; 5] = [
    "x86_pkg_temp",
    "cpu-thermal",
    "cpu_thermal",
    "soc_thermal",
    "acpitz",
];

impl Thermometer {
    /// Find the processor's sensors under `sys`: a hwmon driver that is the
    /// processor's, every one of its inputs, or else the best thermal zone.
    #[must_use]
    pub fn find(sys: &Path) -> Option<Self> {
        let named = |dir: &Path, file: &str| {
            std::fs::read_to_string(dir.join(file))
                .map(|s| s.trim().to_owned())
                .unwrap_or_default()
        };
        let entries = |dir: PathBuf| -> Vec<PathBuf> {
            let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
                .map(|d| d.flatten().map(|e| e.path()).collect())
                .unwrap_or_default();
            out.sort();
            out
        };
        let hwmons = entries(sys.join("class/hwmon"));
        for driver in HWMON {
            if let Some(dir) = hwmons.iter().find(|d| named(d, "name") == driver) {
                let files: Vec<PathBuf> = entries(dir.clone())
                    .into_iter()
                    .filter(|p| {
                        p.file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.starts_with("temp") && n.ends_with("_input"))
                    })
                    .collect();
                if !files.is_empty() {
                    return Some(Self { files });
                }
            }
        }
        let zones = entries(sys.join("class/thermal"));
        ZONES.iter().find_map(|kind| {
            let zone = zones.iter().find(|z| named(z, "type") == *kind)?;
            Some(Self {
                files: vec![zone.join("temp")],
            })
        })
    }

    /// The hottest of its sensors now, in °C.
    #[must_use]
    pub fn read(&self) -> Option<f32> {
        self.files
            .iter()
            .filter_map(|f| std::fs::read_to_string(f).ok()?.trim().parse::<i32>().ok())
            // A sensor that says nothing says zero or less.
            .filter(|m| *m > 0)
            .max()
            .map(|m| {
                #[allow(clippy::cast_precision_loss)]
                let c = m as f32 / 1000.0;
                c
            })
    }
}

/// The cores' clock speed now, averaged, in MHz.
#[must_use]
pub fn frequency_mhz(sys: &Path) -> Option<u32> {
    let cpus = std::fs::read_dir(sys.join("devices/system/cpu")).ok()?;
    let khz: Vec<u64> = cpus
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .and_then(|n| n.strip_prefix("cpu"))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .filter_map(|e| {
            std::fs::read_to_string(e.path().join("cpufreq/scaling_cur_freq"))
                .ok()?
                .trim()
                .parse()
                .ok()
        })
        .collect();
    let count = u64::try_from(khz.len()).ok().filter(|n| *n > 0)?;
    u32::try_from(khz.iter().sum::<u64>() / count / 1000).ok()
}

/// The size of a page of memory, in bytes.
#[must_use]
pub fn page_size() -> u64 {
    #[cfg(target_os = "linux")]
    {
        u64::try_from(rustix::param::page_size()).unwrap_or(4096)
    }
    #[cfg(not(target_os = "linux"))]
    {
        4096
    }
}

/// Every process there is, each read from `proc`, with names the kernel cut
/// short looked up once in `names` and kept there while the process lives.
#[must_use]
pub fn processes<S: std::hash::BuildHasher>(
    proc: &Path,
    names: &mut HashMap<u32, String, S>,
) -> Vec<Process> {
    let Ok(dir) = std::fs::read_dir(proc) else {
        return Vec::new();
    };
    let mut out: Vec<Process> = dir
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
        })
        .filter_map(|e| parse_pid_stat(&std::fs::read_to_string(e.path().join("stat")).ok()?))
        .collect();
    names.retain(|pid, _| out.iter().any(|p| p.pid == *pid));
    for p in &mut out {
        // Fifteen characters is where the kernel cuts a name.
        if p.name.chars().count() >= 15 {
            let full = names.entry(p.pid).or_insert_with(|| {
                std::fs::read(proc.join(p.pid.to_string()).join("cmdline"))
                    .ok()
                    .and_then(|c| command_name(&c))
                    .filter(|n| n.starts_with(p.name.as_str()))
                    .unwrap_or_else(|| p.name.clone())
            });
            p.name.clone_from(full);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAT: &str = "\
cpu  4705 356 584 3699176 23060 0 277 0 0 0
cpu0 1393 280 307 924770 5700 0 95 0 0 0
cpu1 1110 25 92 925162 5600 0 70 0 0 0
intr 1462898 ...
ctxt 2101400
";

    #[test]
    fn the_machine_comes_first_and_then_each_core() {
        let cpus = parse_stat(STAT);
        assert_eq!(cpus.len(), 3);
        assert_eq!(cpus[0].total, 4705 + 356 + 584 + 3_699_176 + 23060 + 277);
        assert_eq!(cpus[0].busy, 4705 + 356 + 584 + 277);
        assert_eq!(cpus[1].busy, 1393 + 280 + 307 + 95);
    }

    #[test]
    fn load_is_the_busy_share_of_the_time_between() {
        let a = CpuTimes {
            busy: 100,
            total: 1000,
        };
        let b = CpuTimes {
            busy: 150,
            total: 1200,
        };
        assert!((load(a, b) - 0.25).abs() < 1e-6);
        assert!(load(a, a).abs() < f32::EPSILON, "no time, no load");
        // A core taken away and brought back counts from zero again.
        assert!(load(b, a).abs() < f32::EPSILON);
    }

    const MEMINFO: &str = "\
MemTotal:        3913552 kB
MemFree:          912340 kB
MemAvailable:    2245332 kB
Buffers:           81232 kB
Cached:          1385440 kB
SwapCached:            0 kB
Shmem:            150100 kB
SReclaimable:      61000 kB
SwapTotal:       1956772 kB
SwapFree:        1856772 kB
";

    #[test]
    fn memory_is_used_cache_and_free() {
        let m = parse_meminfo(MEMINFO);
        assert_eq!(m.total, 3_913_552 * 1024);
        assert_eq!(m.used(), (3_913_552 - 2_245_332) * 1024);
        assert_eq!(m.cache, (81232 + 1_385_440 + 61000 - 150_100) * 1024);
        assert_eq!(m.used() + m.cache + m.free(), m.total);
        assert_eq!(m.swap_used(), 100_000 * 1024);
        assert!((m.fraction() - 0.4263).abs() < 0.001);
    }

    #[test]
    fn an_old_kernel_without_available_memory_is_estimated() {
        let m = parse_meminfo("MemTotal: 1000 kB\nMemFree: 200 kB\nCached: 300 kB\n");
        assert_eq!(m.available, 500 * 1024);
        assert_eq!(parse_meminfo(""), Memory::default());
        assert!(Memory::default().fraction().abs() < f32::EPSILON);
    }

    #[test]
    fn a_process_name_may_hold_brackets_and_spaces() {
        let line = "4242 (Web (Content) x) S 1 4242 4242 0 -1 4194560 2000 0 0 0 \
                    1500 250 0 0 20 0 30 0 5000 912000000 41000 18446744073709551615";
        let p = parse_pid_stat(line).unwrap();
        assert_eq!(p.pid, 4242);
        assert_eq!(p.name, "Web (Content) x");
        assert_eq!(p.ticks, 1750);
        assert_eq!(p.rss_pages, 41000);
    }

    #[test]
    fn kernel_threads_and_nonsense_are_left_out() {
        let kworker = "57 (kworker/1:1-events) I 2 0 0 0 -1 69238880 0 0 0 0 \
                       0 12 0 0 20 0 1 0 150 0 0 18446744073709551615";
        assert_eq!(parse_pid_stat(kworker), None);
        assert_eq!(parse_pid_stat(""), None);
        assert_eq!(parse_pid_stat("12 (short) S 1"), None);
    }

    #[test]
    fn a_command_is_named_by_its_program() {
        assert_eq!(
            command_name(b"/usr/lib/firefox/firefox\0-contentproc\0").as_deref(),
            Some("firefox")
        );
        // Some programs rewrite their arguments as one line.
        assert_eq!(
            command_name(b"alpymist-monitor-thing --waybar\0").as_deref(),
            Some("alpymist-monitor-thing")
        );
        assert_eq!(command_name(b""), None);
    }

    #[test]
    fn the_model_loses_its_trademarks_and_its_clock() {
        let intel = "processor\t: 0\nmodel name\t: Intel(R) Atom(TM) x5-Z8350  CPU @ 1.44GHz\n";
        assert_eq!(parse_model(intel).as_deref(), Some("Intel Atom x5-Z8350"));
        let amd = "model name\t: AMD Ryzen 7 PRO 4750U with Radeon Graphics\n";
        assert_eq!(
            parse_model(amd).as_deref(),
            Some("AMD Ryzen 7 PRO 4750U with Radeon Graphics")
        );
        let pi =
            "processor\t: 0\nBogoMIPS\t: 38.40\nModel\t\t: Raspberry Pi 3 Model A Plus Rev 1.0\n";
        assert_eq!(
            parse_model(pi).as_deref(),
            Some("Raspberry Pi 3 Model A Plus Rev 1.0")
        );
        assert_eq!(parse_model("processor\t: 0\n"), None);
    }

    /// A scratch `/sys` of our own.
    fn tree(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("alpymist-monitor-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (path, text) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        root
    }

    #[test]
    fn the_hottest_core_of_the_processors_own_sensor() {
        let sys = tree(
            "hwmon",
            &[
                ("class/hwmon/hwmon0/name", "acpitz\n"),
                ("class/hwmon/hwmon0/temp1_input", "90000\n"),
                ("class/hwmon/hwmon1/name", "coretemp\n"),
                ("class/hwmon/hwmon1/temp2_input", "51000\n"),
                ("class/hwmon/hwmon1/temp3_input", "54000\n"),
                ("class/hwmon/hwmon1/temp3_label", "Core 1\n"),
                ("class/thermal/thermal_zone0/type", "x86_pkg_temp\n"),
                ("class/thermal/thermal_zone0/temp", "60000\n"),
            ],
        );
        let t = Thermometer::find(&sys).unwrap();
        assert!((t.read().unwrap() - 54.0).abs() < 0.01);
        std::fs::remove_dir_all(sys).unwrap();
    }

    #[test]
    fn without_a_driver_a_thermal_zone_does() {
        let sys = tree(
            "zones",
            &[
                ("class/thermal/thermal_zone0/type", "acpitz\n"),
                ("class/thermal/thermal_zone0/temp", "40000\n"),
                ("class/thermal/thermal_zone1/type", "cpu-thermal\n"),
                ("class/thermal/thermal_zone1/temp", "47500\n"),
            ],
        );
        let t = Thermometer::find(&sys).unwrap();
        assert!((t.read().unwrap() - 47.5).abs() < 0.01);
        std::fs::remove_dir_all(&sys).unwrap();
        assert_eq!(Thermometer::find(&sys), None);
    }

    #[test]
    fn the_clock_is_the_cores_average() {
        let sys = tree(
            "freq",
            &[
                (
                    "devices/system/cpu/cpu0/cpufreq/scaling_cur_freq",
                    "1440000\n",
                ),
                (
                    "devices/system/cpu/cpu1/cpufreq/scaling_cur_freq",
                    "480000\n",
                ),
                ("devices/system/cpu/cpufreq/policy0/scaling_cur_freq", "1\n"),
            ],
        );
        assert_eq!(frequency_mhz(&sys), Some(960));
        std::fs::remove_dir_all(sys).unwrap();
    }

    #[test]
    fn processes_are_read_and_long_names_looked_up() {
        let proc = tree(
            "proc",
            &[
                (
                    "100/stat",
                    "100 (alpymist-monito) S 1 1 1 0 -1 0 0 0 0 0 5 5 0 0 20 0 1 0 1 0 300 0",
                ),
                ("100/cmdline", "/usr/bin/alpymist-monitor\0network\0"),
                (
                    "2/stat",
                    "2 (kthreadd) S 0 0 0 0 -1 2129984 0 0 0 0 0 0 0 0 20 0 1 0 1 0 0 0",
                ),
                ("self/stat", "nonsense"),
            ],
        );
        let mut names = HashMap::new();
        names.insert(999, "gone".to_owned());
        let ps = processes(&proc, &mut names);
        assert_eq!(ps.len(), 1);
        assert_eq!(ps[0].name, "alpymist-monitor");
        assert_eq!(ps[0].ticks, 10);
        assert!(!names.contains_key(&999), "the dead are forgotten");
        std::fs::remove_dir_all(proc).unwrap();
    }
}
