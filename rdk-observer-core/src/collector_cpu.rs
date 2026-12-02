//! System and per-process CPU counter collection.
//!
//! This module will provide functions to read aggregate CPU counters from
//! `/proc/stat` for system totals, following ADR-0001, and user and kernel CPU
//! time counters from `/proc/<pid>/stat` for a selected process.
//!
//! `collector_worker` will call these functions for individual registered
//! targets, a full pass over the selected list, or system totals, according to
//! configuration. Process reads will receive the PID and expected start time.
//!
//! Readings will retain timestamps, identities, raw counters, and units. Exited
//! or replaced targets will not produce a valid sample for the original process.
//! `collector_worker` will derive CPU utilization from consecutive valid samples
//! when configured. A first sample will establish a baseline; counter resets or
//! identity changes will invalidate the delta. System counters will provide
//! context when system and process observations are both enabled.

use anyhow::{Context, anyhow};
use procfs::process::Process;
use procfs::{CurrentSI, KernelStats, ticks_per_second};

use crate::output_model::{CpuCounters, CpuRecord, SystemCpuCounters, SystemCpuRecord};

/// Reads aggregate CPU counters for the system from `/proc/stat`.
///
/// Counters are returned in clock ticks.
/// Utilization is not calculated here.
pub fn read_system_cpu() -> anyhow::Result<SystemCpuRecord> {
    let kernel_stats = KernelStats::current().context("failed to read /proc/stat")?;

    Ok(SystemCpuRecord {
        clock_ticks_per_second: ticks_per_second(),
        counters: SystemCpuCounters {
            user_ticks: Some(kernel_stats.total.user),
            nice_ticks: Some(kernel_stats.total.nice),
            system_ticks: Some(kernel_stats.total.system),
            idle_ticks: Some(kernel_stats.total.idle),
            iowait_ticks: kernel_stats.total.iowait,
            irq_ticks: kernel_stats.total.irq,
            softirq_ticks: kernel_stats.total.softirq,
            steal_ticks: kernel_stats.total.steal,
            guest_ticks: kernel_stats.total.guest,
            guest_nice_ticks: kernel_stats.total.guest_nice,
        },
        utilization: None,
    })
}

/// Reads CPU counters for a process or thread from `/proc/<pid>/stat`.
///
/// Checks `expected_starttime` to reject a reused PID or TID. Counters are
/// returned in clock ticks.
/// Utilization is not calculated here.
pub fn read_process_cpu(pid: i32, expected_starttime: u64) -> anyhow::Result<CpuRecord> {
    let process = Process::new(pid).with_context(|| format!("failed to open process {pid}"))?;

    let stat = process
        .stat()
        .with_context(|| format!("failed to read /proc/{pid}/stat"))?;

    if stat.starttime != expected_starttime {
        return Err(anyhow!(
            "starttime mismatch for PID {pid}: expected {expected_starttime}, found {}",
            stat.starttime
        ));
    }

    Ok(CpuRecord {
        clock_ticks_per_second: ticks_per_second(),
        counters: CpuCounters {
            user_ticks: Some(stat.utime),
            system_ticks: Some(stat.stime),
        },
        utilization: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_system_cpu_reads_valid_system_snapshot() {
        let record = read_system_cpu().unwrap();

        assert!(record.clock_ticks_per_second > 0);
        assert!(record.counters.user_ticks.is_some());
        assert!(record.counters.nice_ticks.is_some());
        assert!(record.counters.system_ticks.is_some());
        assert!(record.counters.idle_ticks.is_some());
        assert!(record.utilization.is_none());
    }

    #[test]
    fn read_process_cpu_reads_current_process() {
        let pid = std::process::id() as i32;
        let before = Process::new(pid).unwrap().stat().unwrap();

        let record = read_process_cpu(pid, before.starttime).unwrap();

        assert_eq!(record.clock_ticks_per_second, ticks_per_second());
        let user_ticks = record.counters.user_ticks.unwrap();
        let system_ticks = record.counters.system_ticks.unwrap();
        assert!(before.utime <= user_ticks);
        assert!(before.stime <= system_ticks);
        assert!(record.utilization.is_none());
    }

    #[test]
    fn read_process_cpu_rejects_invalid_pid() {
        let error = read_process_cpu(-1, 0).unwrap_err();

        assert!(error.to_string().contains("failed to open process"));
    }

    #[test]
    fn read_process_cpu_rejects_starttime_mismatch() {
        let pid = std::process::id() as i32;
        let stat = Process::new(pid).unwrap().stat().unwrap();

        let error = read_process_cpu(pid, stat.starttime.wrapping_add(1)).unwrap_err();

        assert!(error.to_string().contains("starttime mismatch"));
        assert!(error.to_string().contains(&format!("PID {pid}")));
    }
}
