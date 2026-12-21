//! The machine a measurement ran on, and whether it is quiet enough to measure. Timings are
//! compared only with the same machine's history (`perf/history/<id>.jsonl`): another CPU,
//! another amount of memory or another OS build starts a history of its own.

use std::process::Command;

/// What identifies a machine for timing purposes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    pub cpu: String,
    pub threads: usize,
    pub memory_gb: u64,
    pub os: String,
}

/// Processes that mean a compile is running: measuring now would time the compiler.
const COMPILERS: &[&str] = &[
    "rustc",
    "clippy-driver",
    "link",
    "lld-link",
    "rust-lld",
    "cc1",
    "cc1plus",
    "cl",
];

impl Machine {
    /// This machine, read from the OS (PowerShell's CIM classes on Windows, `/proc` elsewhere).
    pub fn detect() -> Self {
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        if cfg!(windows) {
            let script = "$c=Get-CimInstance Win32_Processor | Select-Object -First 1; \
                          $s=Get-CimInstance Win32_ComputerSystem; \
                          $o=Get-CimInstance Win32_OperatingSystem; \
                          Write-Output $c.Name; Write-Output $s.TotalPhysicalMemory; \
                          Write-Output $o.Caption; Write-Output $o.BuildNumber";
            let out = Command::new("powershell")
                .args(["-NoProfile", "-NonInteractive", "-Command", script])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            let mut lines = out.lines().map(str::trim);
            let cpu = lines.next().unwrap_or("unknown CPU").to_owned();
            let memory: u64 = lines.next().and_then(|m| m.parse().ok()).unwrap_or(0);
            let caption = lines.next().unwrap_or("Windows");
            let build = lines.next().unwrap_or("?");
            Self {
                cpu,
                threads,
                memory_gb: gigabytes(memory),
                os: format!("{caption} build {build}"),
            }
        } else {
            let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
            let cpu = cpuinfo
                .lines()
                .find_map(|l| l.strip_prefix("model name"))
                .and_then(|l| l.split_once(':'))
                .map_or("unknown CPU", |(_, name)| name.trim())
                .to_owned();
            let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
            let memory_kb: u64 = meminfo
                .lines()
                .find_map(|l| l.strip_prefix("MemTotal:"))
                .and_then(|l| l.trim().trim_end_matches("kB").trim().parse().ok())
                .unwrap_or(0);
            let os = std::fs::read_to_string("/proc/sys/kernel/osrelease").map_or_else(
                |_| "unknown OS".to_owned(),
                |r| format!("Linux {}", r.trim()),
            );
            Self {
                cpu,
                threads,
                memory_gb: gigabytes(memory_kb * 1024),
                os,
            }
        }
    }

    /// A short stable name: a hash of the identifying fields, as hex.
    pub fn id(&self) -> String {
        let key = format!(
            "{}|{}|{}|{}",
            self.cpu, self.threads, self.memory_gb, self.os
        );
        format!("{:016x}", fnv1a(key.as_bytes()))
    }

    pub fn describe(&self) -> String {
        format!(
            "{}, {} threads, {} GB, {}",
            self.cpu, self.threads, self.memory_gb, self.os
        )
    }
}

/// Bytes to whole gigabytes, rounded (a few MB the firmware keeps never change the machine).
fn gigabytes(bytes: u64) -> u64 {
    (bytes + (1 << 29)) >> 30
}

/// FNV-1a 64: stable across builds and platforms, unlike `DefaultHasher`.
pub fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The active power plan's name (Windows; `None` elsewhere or when it cannot be read).
pub fn power_plan() -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    let out = Command::new("powercfg")
        .arg("/getactivescheme")
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let open = text.rfind('(')?;
    let close = text.rfind(')')?;
    text.get(open + 1..close).map(|name| name.trim().to_owned())
}

/// The compiler processes running now, by name: measuring while they run would time them.
pub fn busy_compilers() -> Vec<String> {
    let listing = if cfg!(windows) {
        Command::new("tasklist")
            .args(["/FO", "CSV", "/NH"])
            .output()
    } else {
        Command::new("ps").args(["-eo", "comm="]).output()
    };
    let text = listing
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    compilers_in(&text)
}

/// The compiler names among the process names of a `tasklist /FO CSV /NH` or `ps -eo comm=`
/// listing, each once, sorted.
pub fn compilers_in(listing: &str) -> Vec<String> {
    let mut found: Vec<String> = listing
        .lines()
        .filter_map(|line| {
            // `"rustc.exe","1234",...` on Windows, `rustc` (or a path) elsewhere.
            let first = line.split(',').next()?.trim().trim_matches('"');
            let name = first.rsplit(['/', '\\']).next()?;
            let stem = name.strip_suffix(".exe").unwrap_or(name);
            COMPILERS
                .iter()
                .any(|c| c.eq_ignore_ascii_case(stem))
                .then(|| stem.to_ascii_lowercase())
        })
        .collect();
    found.sort();
    found.dedup();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compilers_are_found_in_both_listings() {
        let windows = "\"System Idle Process\",\"0\",\"Services\",\"0\",\"8 K\"\r\n\
                       \"cargo.exe\",\"10\",\"Console\",\"1\",\"9 K\"\r\n\
                       \"rustc.exe\",\"11\",\"Console\",\"1\",\"900 K\"\r\n\
                       \"rustc.exe\",\"12\",\"Console\",\"1\",\"900 K\"\r\n\
                       \"link.exe\",\"13\",\"Console\",\"1\",\"9 K\"\r\n";
        assert_eq!(compilers_in(windows), ["link", "rustc"]);
        let unix = "bash\ncargo\n/usr/bin/rustc\nclippy-driver\n";
        assert_eq!(compilers_in(unix), ["clippy-driver", "rustc"]);
        // `cargo` runs this very command: it never counts.
        assert!(compilers_in("cargo\nxtask\ngame\n").is_empty());
    }

    #[test]
    fn a_machine_id_follows_its_identifying_fields() {
        let machine = Machine {
            cpu: "CPU".into(),
            threads: 16,
            memory_gb: 32,
            os: "Windows 11 build 26300".into(),
        };
        assert_eq!(machine.id(), machine.clone().id());
        assert_eq!(machine.id().len(), 16);
        let more_memory = Machine {
            memory_gb: 64,
            ..machine.clone()
        };
        assert_ne!(machine.id(), more_memory.id());
        assert_eq!(gigabytes(34_359_738_368 - 100_000), 32);
    }
}
