//! One process of a test runtime.
//!
//! [TestProcess] owns `/proc/<pid>/` and mirrors every lifecycle change to it
//! first and then a discovery event:
//! - spawn: `/proc/<pid>` created, then `fork`
//! - `set_comm`: `/proc/<pid>` rewritten, then `comm`
//! - drop / `exit`: `/proc/<pid>` reaped, then `exit`

use crate::common::test_runtime::TestRuntimeShared;
use rdk_observer_core::output_model::{CpuCounters, MemoryRecord, StorageCounters};
use rdk_observer_core::process_discovery::{
    NetlinkProcessCommEvent, NetlinkProcessEvent, NetlinkProcessExitEvent, NetlinkProcessForkEvent,
};
use rdk_observer_core::process_registry::ProcessKey;
use rdk_observer_core::process_worker::ProcessId;
use std::path::PathBuf;
use std::sync::Arc;

////////////////////////////////////////////////////////////////////////////////
/// Configuration of the freshly spawned process
pub struct TestProcessConfig {
    pub pid: i32,
    pub comm: String,
    pub start_time: u64,
    pub kernel_thread: bool,
    pub cpu: CpuCounters,
    pub memory: MemoryRecord,
    pub io: Option<StorageCounters>,
}

impl TestProcessConfig {
    ////////////////////////////////////////////////////////////////////////////////
    pub fn new(pid: i32, comm: String, start_time: u64) -> Self {
        Self {
            pid,
            comm,
            start_time,
            kernel_thread: false,
            cpu: CpuCounters {
                user_ticks: Some(0),
                system_ticks: Some(0),
            },
            memory: MemoryRecord {
                virtual_bytes: Some(10 << 20),
                resident_bytes: Some(2 << 20),
                proportional_bytes: Some(1 << 20),
            },
            io: Some(StorageCounters {
                read_bytes: Some(0),
                write_bytes: Some(0),
                read_syscalls: Some(0),
                write_syscalls: Some(0),
            }),
        }
    }
}

////////////////////////////////////////////////////////////////////////////////
/// Single-threaded process living in a test runtime, exits with code 0 when dropped
pub struct TestProcess {
    proc_root: PathBuf,
    proc_pid_dir: PathBuf,
    shared: Arc<TestRuntimeShared>,
    pid: i32,
    comm: String,
    kernel_thread: bool,
    start_time: u64,
    cpu: CpuCounters,
    memory: MemoryRecord,
    io: Option<StorageCounters>,
    exited: bool,
}

impl TestProcess {
    ////////////////////////////////////////////////////////////////////////////////
    /// Creates `/proc/<pid>` and sends `fork`, the PID must not be alive
    pub(super) fn spawn(
        proc_root: PathBuf,
        shared: Arc<TestRuntimeShared>,
        config: TestProcessConfig,
    ) -> Self {
        let proc_pid_dir = proc_root.join(config.pid.to_string());
        assert!(!proc_pid_dir.exists(), "{proc_pid_dir:?} already exists");

        let this = Self {
            proc_root,
            proc_pid_dir,
            shared,
            pid: config.pid,
            comm: config.comm,
            kernel_thread: config.kernel_thread,
            start_time: config.start_time,
            cpu: config.cpu,
            memory: config.memory,
            io: config.io,
            exited: false,
        };

        this.write();
        this.send_discovery_event(NetlinkProcessEvent::Fork(NetlinkProcessForkEvent {
            child_pid: this.pid,
            child_tgid: this.pid,
            ts_boot_ticks: this.start_time,
        }));
        this
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub fn pid(&self) -> i32 {
        self.pid
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub fn kernel_thread(&self) -> bool {
        self.kernel_thread
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Identity the runtime registers this process under
    pub fn key(&self) -> ProcessKey {
        ProcessKey {
            pid: ProcessId(self.pid),
            start_time: self.start_time,
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Sets cumulative CPU time in clock ticks
    pub fn set_cpu(&mut self, cpu: &CpuCounters) {
        self.cpu = cpu.clone();
        self.write();
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Sets memory in bytes rounded down to KiB
    pub fn set_memory(&mut self, memory: &MemoryRecord) {
        self.memory = memory.clone();
        self.write();
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Sets I/O counters
    pub fn set_io(&mut self, io: Option<&StorageCounters>) {
        self.io = io.cloned();
        self.write();
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Renames the process
    pub fn set_comm(&mut self, comm: &str) {
        self.comm = comm.to_string();
        self.write();
        self.send_discovery_event(NetlinkProcessEvent::Comm(NetlinkProcessCommEvent {
            process_pid: self.pid,
            process_tgid: self.pid,
            command: comm.to_string(),
            ts_boot_ticks: self.start_time,
        }));
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Exits with the given result
    pub fn exit(mut self, exit_result: Result<u32, u32>) -> ProcessKey {
        self.exit_checked(exit_result);
        self.key()
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Reaps `/proc/<pid>`, then sends `exit`, only the first call has effect
    fn exit_checked(&mut self, exit_result: Result<u32, u32>) {
        if std::mem::replace(&mut self.exited, true) {
            return;
        }

        // errors are ignored, this also runs from `drop`
        let _ = std::fs::remove_dir_all(&self.proc_pid_dir);

        self.send_discovery_event(NetlinkProcessEvent::Exit(NetlinkProcessExitEvent {
            process_pid: self.pid,
            process_tgid: self.pid,
            ts_boot_ticks: self.start_time + 1,
            exit_result,
        }));
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn send_discovery_event(&self, event: NetlinkProcessEvent) {
        self.shared.discovery.send(event);
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Writes `/proc/<pid>/` with its single (main) thread in `task/`
    fn write(&self) {
        assert!(!self.exited, "process {} already exited", self.pid);

        let dir = &self.proc_pid_dir;
        let task_dir = dir.join("task").join(self.pid.to_string());
        for dir in [dir, &task_dir] {
            super::write_atomic(&dir.join("stat"), &self.render_stat());
            super::write_atomic(&dir.join("status"), &self.render_status());
        }

        match self.memory.proportional_bytes {
            Some(_) => super::write_atomic(&dir.join("smaps_rollup"), &self.render_smaps_rollup()),
            None => super::remove_file(&dir.join("smaps_rollup")),
        }

        match &self.io {
            Some(io) => super::write_atomic(&dir.join("io"), &render_io(io)),
            None => super::remove_file(&dir.join("io")),
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// `/proc/<pid>/stat`: 52 space separated fields
    fn render_stat(&self) -> String {
        let zeros = |n: usize| vec!["0"; n].join(" ");
        let (state, ppid, flags) = match self.kernel_thread {
            true => ('I', 2, 0x0020_0000),
            false => ('S', 1, 0),
        };

        // 1 pid, 2 comm, 3 state, 4 ppid, 5 pgrp, 6 session, 7 tty_nr, 8 tpgid, 9 flags,
        // 10-13 faults, 14 utime, 15 stime, 16 cutime, 17 cstime, 18 priority, 19 nice,
        // 20 num_threads, 21 itrealvalue, 22 starttime, 23 vsize, 24 rss, 25 rsslim,
        // 26-37 addresses/signals/wchan/nswap, 38 exit_signal, 39-52 the rest
        format!(
            "{pid} ({comm}) {state} {ppid} {pid} {pid} 0 -1 {flags} {faults} {utime} {stime} 0 0 20 0 1 0 {start_time} {vsize} {rss_pages} 18446744073709551615 {mid} 17 {tail}\n",
            pid = self.pid,
            comm = self.comm,
            faults = zeros(4),
            utime = self.cpu.user_ticks.unwrap_or(0),
            stime = self.cpu.system_ticks.unwrap_or(0),
            start_time = self.start_time,
            vsize = self.memory.virtual_bytes.unwrap_or(0),
            rss_pages = self.memory.resident_bytes.unwrap_or(0) / 4096,
            mid = zeros(12),
            tail = zeros(14),
        )
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// `/proc/<pid>/status` with the keys `procfs` requires
    fn render_status(&self) -> String {
        let (state, ppid) = match self.kernel_thread {
            true => ("I (idle)", 2),
            false => ("S (sleeping)", 1),
        };

        let mut s = format!(
            "Name:\t{comm}\n\
             Umask:\t0022\n\
             State:\t{state}\n\
             Tgid:\t{pid}\n\
             Ngid:\t0\n\
             Pid:\t{pid}\n\
             PPid:\t{ppid}\n\
             TracerPid:\t0\n\
             Uid:\t0\t0\t0\t0\n\
             Gid:\t0\t0\t0\t0\n\
             FDSize:\t64\n\
             Groups:\t\n",
            comm = self.comm,
            pid = self.pid,
        );
        if let Some(virtual_bytes) = self.memory.virtual_bytes {
            s += &format!("VmSize:\t{:>8} kB\n", virtual_bytes / 1024);
        }
        if let Some(resident_bytes) = self.memory.resident_bytes {
            s += &format!("VmRSS:\t{:>8} kB\n", resident_bytes / 1024);
        }
        s += "Threads:\t1\n\
              SigQ:\t0/63229\n\
              SigPnd:\t0000000000000000\n\
              ShdPnd:\t0000000000000000\n\
              SigBlk:\t0000000000000000\n\
              SigIgn:\t0000000000000000\n\
              SigCgt:\t0000000000000000\n\
              CapInh:\t0000000000000000\n\
              CapPrm:\t000001ffffffffff\n\
              CapEff:\t000001ffffffffff\n\
              CapBnd:\t000001ffffffffff\n\
              CapAmb:\t0000000000000000\n";
        s
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// `/proc/<pid>/smaps_rollup`: one `[rollup]` mapping with kB extension fields
    fn render_smaps_rollup(&self) -> String {
        format!(
            "00400000-7ffff7fff000 ---p 00000000 00:00 0                          [rollup]\n\
             Rss:            {} kB\n\
             Pss:            {} kB\n",
            self.memory.resident_bytes.unwrap_or(0) / 1024,
            self.memory.proportional_bytes.unwrap_or(0) / 1024,
        )
    }
}

impl Drop for TestProcess {
    ////////////////////////////////////////////////////////////////////////////////
    fn drop(&mut self) {
        self.exit_checked(Ok(0));
    }
}

////////////////////////////////////////////////////////////////////////////////
/// `/proc/<pid>/io`, `None` counters are written as 0
fn render_io(io: &StorageCounters) -> String {
    let v = |e: Option<u64>| e.unwrap_or(0);
    format!(
        "rchar: 0\nwchar: 0\nsyscr: {}\nsyscw: {}\nread_bytes: {}\nwrite_bytes: {}\ncancelled_write_bytes: 0\n",
        v(io.read_syscalls),
        v(io.write_syscalls),
        v(io.read_bytes),
        v(io.write_bytes),
    )
}
