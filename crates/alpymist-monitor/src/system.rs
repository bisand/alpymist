//! The processor and memory: sampled, and what the samples come to.
//!
//! A [`Sample`] is the kernel's counters at one moment; [`State`] keeps the
//! last and works out from the next how busy each core was, which processes
//! did the work, and the graphs. The bar and the popup both keep one.

use crate::history::History;
use crate::kernel::{self, CpuTimes, Memory, Process, Thermometer};
use std::collections::HashMap;
use std::path::Path;

/// The counters at one moment.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sample {
    /// The machine, then each core.
    pub cpus: Vec<CpuTimes>,
    /// Memory and swap.
    pub memory: Memory,
    /// Every process, when asked for.
    pub processes: Vec<Process>,
    /// The processor's temperature, °C.
    pub temperature: Option<f32>,
    /// The cores' clock, MHz.
    pub mhz: Option<u32>,
    /// A page of memory, in bytes.
    pub page_size: u64,
}

/// Reads samples: what it found once, it keeps.
pub struct Sampler {
    thermometer: Option<Thermometer>,
    names: HashMap<u32, String>,
    page_size: u64,
    /// Whether to read what only the popup shows: every process, and the
    /// clock.
    pub detail: bool,
}

impl Sampler {
    /// A sampler, with the processor's sensor found.
    #[must_use]
    pub fn new(detail: bool) -> Self {
        Self {
            thermometer: Thermometer::find(Path::new("/sys")),
            names: HashMap::new(),
            page_size: kernel::page_size(),
            detail,
        }
    }

    /// The counters now.
    pub fn sample(&mut self) -> Sample {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        Sample {
            cpus: kernel::parse_stat(&read("/proc/stat")),
            memory: kernel::parse_meminfo(&read("/proc/meminfo")),
            processes: if self.detail {
                kernel::processes(Path::new("/proc"), &mut self.names)
            } else {
                Vec::new()
            },
            temperature: self.thermometer.as_ref().and_then(Thermometer::read),
            mhz: if self.detail {
                kernel::frequency_mhz(Path::new("/sys"))
            } else {
                None
            },
            page_size: self.page_size,
        }
    }
}

/// A process, as the popup lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Its name.
    pub name: String,
    /// Its share of the whole machine's processor time, 0 to 1.
    pub cpu: f32,
    /// Resident memory, in bytes.
    pub memory: u64,
}

/// What the samples come to.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct State {
    /// The whole processor, 0 to 1; `None` until two samples are in.
    pub cpu: Option<f32>,
    /// Each core, 0 to 1.
    pub cores: Vec<f32>,
    /// Memory and swap.
    pub memory: Memory,
    /// °C.
    pub temperature: Option<f32>,
    /// MHz.
    pub mhz: Option<u32>,
    /// Every process that ran, busiest first.
    pub processes: Vec<Row>,
    /// The processor and memory used, 0 to 1, for the graphs.
    pub history: History,
    last: Option<Sample>,
}

impl State {
    /// Start from graphs kept elsewhere.
    #[must_use]
    pub fn with_history(history: History) -> Self {
        Self {
            history,
            ..Self::default()
        }
    }

    /// Take a new sample. The graphs grow by one from the second on.
    pub fn update(&mut self, sample: Sample) {
        self.memory = sample.memory;
        self.temperature = sample.temperature;
        self.mhz = sample.mhz;
        if let Some(last) = &self.last {
            let all = |s: &Sample| s.cpus.first().copied().unwrap_or_default();
            let cpu = kernel::load(all(last), all(&sample));
            self.cpu = Some(cpu);
            self.cores = last
                .cpus
                .iter()
                .zip(&sample.cpus)
                .skip(1)
                .map(|(a, b)| kernel::load(*a, *b))
                .collect();
            let elapsed = all(&sample).total.saturating_sub(all(last).total);
            let before: HashMap<u32, u64> =
                last.processes.iter().map(|p| (p.pid, p.ticks)).collect();
            self.processes = sample
                .processes
                .iter()
                .map(|p| Row {
                    name: p.name.clone(),
                    // A process born since the last sample ran all its ticks
                    // since.
                    cpu: kernel::fraction(
                        p.ticks
                            .saturating_sub(before.get(&p.pid).copied().unwrap_or(0)),
                        elapsed,
                    ),
                    memory: p.rss_pages * sample.page_size,
                })
                .collect();
            self.processes
                .sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.memory.cmp(&a.memory)));
            self.history
                .push(f64::from(cpu), f64::from(sample.memory.fraction()));
        }
        self.last = Some(sample);
    }

    /// The `n` processes using the most memory, most first.
    #[must_use]
    pub fn by_memory(&self, n: usize) -> Vec<&Row> {
        let mut rows: Vec<&Row> = self.processes.iter().collect();
        rows.sort_by_key(|r| std::cmp::Reverse(r.memory));
        rows.truncate(n);
        rows
    }

    /// The `n` busiest processes, busiest first.
    #[must_use]
    pub fn by_cpu(&self, n: usize) -> Vec<&Row> {
        self.processes.iter().take(n).collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{Sample, State};
    use crate::kernel::{CpuTimes, Memory, Process};

    fn process(pid: u32, name: &str, ticks: u64, rss_pages: u64) -> Process {
        Process {
            pid,
            name: name.into(),
            ticks,
            rss_pages,
        }
    }

    /// Two samples a second apart on a two-core machine, the first core
    /// half busy, with a browser and an editor running.
    pub(crate) fn two() -> (Sample, Sample) {
        let memory = Memory {
            total: 4_000_000_000,
            available: 2_400_000_000,
            cache: 1_000_000_000,
            swap_total: 2_000_000_000,
            swap_free: 1_900_000_000,
        };
        let a = Sample {
            cpus: vec![
                CpuTimes {
                    busy: 1000,
                    total: 10_000,
                },
                CpuTimes {
                    busy: 600,
                    total: 5000,
                },
                CpuTimes {
                    busy: 400,
                    total: 5000,
                },
            ],
            memory,
            processes: vec![
                process(10, "firefox", 500, 100_000),
                process(11, "hx", 50, 5000),
            ],
            temperature: Some(51.0),
            mhz: Some(1440),
            page_size: 4096,
        };
        let b = Sample {
            cpus: vec![
                CpuTimes {
                    busy: 1060,
                    total: 10_200,
                },
                CpuTimes {
                    busy: 650,
                    total: 5100,
                },
                CpuTimes {
                    busy: 410,
                    total: 5100,
                },
            ],
            processes: vec![
                process(10, "firefox", 530, 100_000),
                process(11, "hx", 60, 5000),
                process(12, "cargo", 15, 20_000),
            ],
            ..a.clone()
        };
        (a, b)
    }

    #[test]
    fn the_second_sample_says_how_busy_everything_was() {
        let (a, b) = two();
        let mut s = State::default();
        s.update(a);
        assert_eq!(s.cpu, None, "one sample says nothing yet");
        assert!(s.history.first.is_empty());
        s.update(b);
        assert!((s.cpu.unwrap() - 0.3).abs() < 1e-6);
        assert_eq!(s.cores.len(), 2);
        assert!((s.cores[0] - 0.5).abs() < 1e-6);
        assert!((s.cores[1] - 0.1).abs() < 1e-6);
        let names: Vec<&str> = s.by_cpu(5).iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["firefox", "cargo", "hx"]);
        assert!((s.processes[0].cpu - 0.15).abs() < 1e-6);
        assert_eq!(s.by_memory(1)[0].memory, 100_000 * 4096);
        assert_eq!(s.history.first.len(), 1);
        assert!((s.history.second[0] - 0.4).abs() < 1e-6);
    }
}
