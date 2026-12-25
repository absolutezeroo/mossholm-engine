//! What the system says of this process's threads: the processor time each one got, and how long it
//! was ready to run without a core. It tells a thread that works from one that only looks busy, and
//! shows the work no [`Pool`](crate::Pool) follows (the engine's own tasks). Linux only: elsewhere
//! the list is empty, and a capture says so.

use std::collections::BTreeMap;

/// The threads of one name (a pool's, without their number) over an interval.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ThreadTime {
    pub name: String,
    pub threads: usize,
    /// Processor time they got, and time they waited for a core while ready to run, in ns.
    pub on_cpu: u64,
    pub ready: u64,
}

/// Each thread of the process: its name, and the two times since it started.
pub(crate) type Threads = BTreeMap<u32, (String, u64, u64)>;

#[cfg(target_os = "linux")]
pub(crate) fn read() -> Threads {
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else {
        return Threads::new();
    };
    tasks
        .flatten()
        .filter_map(|task| {
            let id = task.file_name().to_str()?.parse().ok()?;
            let name = std::fs::read_to_string(task.path().join("comm")).ok()?;
            let times = std::fs::read_to_string(task.path().join("schedstat")).ok()?;
            let (on_cpu, ready) = times_of(&times)?;
            Some((id, (name.trim_end().to_owned(), on_cpu, ready)))
        })
        .collect()
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn read() -> Threads {
    Threads::new()
}

/// `schedstat`: time on a core, time ready without one (both ns), times it was scheduled.
#[cfg_attr(not(target_os = "linux"), expect(dead_code, reason = "Linux's file"))]
fn times_of(schedstat: &str) -> Option<(u64, u64)> {
    let mut numbers = schedstat.split_ascii_whitespace();
    Some((numbers.next()?.parse().ok()?, numbers.next()?.parse().ok()?))
}

/// The times between two readings, summed by name, the busiest first. A thread that ended in
/// between is left out: the system forgets it.
pub(crate) fn between(before: &Threads, after: &Threads) -> Vec<ThreadTime> {
    let mut groups: BTreeMap<&str, ThreadTime> = BTreeMap::new();
    for (id, (name, on_cpu, ready)) in after {
        let (cpu_before, ready_before) = before
            .get(id)
            .filter(|(old, _, _)| old == name)
            .map_or((0, 0), |&(_, on_cpu, ready)| (on_cpu, ready));
        let name = group_of(name);
        let group = groups.entry(name).or_insert_with(|| ThreadTime {
            name: name.to_owned(),
            ..ThreadTime::default()
        });
        group.threads += 1;
        group.on_cpu += on_cpu.saturating_sub(cpu_before);
        group.ready += ready.saturating_sub(ready_before);
    }
    let mut groups: Vec<ThreadTime> = groups.into_values().collect();
    groups.sort_by_key(|group| std::cmp::Reverse(group.on_cpu));
    groups
}

/// `chunk mesh (3)` is of the group `chunk mesh`. The system keeps 15 bytes of a name, so its
/// number may be cut.
fn group_of(name: &str) -> &str {
    name.split_once(" (").map_or(name, |(group, _)| group)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_summed_by_pool_over_the_interval() {
        let thread = |name: &str, on_cpu, ready| (name.to_owned(), on_cpu, ready);
        let before = Threads::from([
            (1, thread("game", 100, 10)),
            (2, thread("chunk mesh (0)", 1_000, 0)),
            (3, thread("gone", 5, 5)),
        ]);
        let after = Threads::from([
            (1, thread("game", 150, 30)),
            (2, thread("chunk mesh (0)", 1_400, 7)),
            (4, thread("chunk mesh (1", 300, 1)),
        ]);
        let group = |name: &str, threads, on_cpu, ready| ThreadTime {
            name: name.to_owned(),
            threads,
            on_cpu,
            ready,
        };
        assert_eq!(
            between(&before, &after),
            [group("chunk mesh", 2, 700, 8), group("game", 1, 50, 20)]
        );
        assert_eq!(times_of("12 34 5\n"), Some((12, 34)));
        assert_eq!(times_of(""), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn this_process_is_read() {
        assert!(!read().is_empty());
    }
}
