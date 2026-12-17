//! One process of a test runtime.
//!
//! [TestProcess] stores process state in memory and mirrors lifecycle changes
//! to the process discovery source:
//! - spawn: process is inserted, then `fork` is sent
//! - `set_comm`: state is updated, then `comm` is sent
//! - drop / `exit`: process is removed, then `exit` is sent

use crate::common::test_runtime::TestRuntimeShared;
use parking_lot::RwLock;
use rdk_observer_core::output_model::{
    CpuCounters, CpuRecord, MemoryRecord, StorageCounters, StorageRecord,
};
use rdk_observer_core::process_discovery::{
    NetlinkProcessCommEvent, NetlinkProcessEvent, NetlinkProcessExitEvent, NetlinkProcessForkEvent,
};
use rdk_observer_core::process_registry::ProcessKey;
use rdk_observer_core::process_worker::{ProcessId, ProcessInfo, ThreadId, VerifiedProcessInfo};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const TEST_CLOCK_TICKS_PER_SECOND: u64 = 100;

////////////////////////////////////////////////////////////////////////////////
/// Data describing one test process
#[derive(Clone)]
pub struct TestProcessData {
    pub pid: i32,
    pub comm: String,
    pub start_time: u64,
    pub kernel_thread: bool,
    pub cpu: CpuCounters,
    pub memory: MemoryRecord,
    pub io: Option<StorageCounters>,
}

impl TestProcessData {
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
/// Processes visible to the test runtime
#[derive(Default)]
pub struct TestProcesses {
    state: RwLock<HashMap<i32, TestProcessData>>,
}

impl TestProcesses {
    ////////////////////////////////////////////////////////////////////////////////
    pub fn insert(&self, process: TestProcessData) {
        let pid = process.pid;
        let previous = self.state.write().insert(pid, process);

        assert!(
            previous.is_none(),
            "process {pid} already exists in test runtime"
        );
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub fn update(&self, key: ProcessKey, update: impl FnOnce(&mut TestProcessData)) {
        let mut state = self.state.write();
        let process = state
            .get_mut(&key.pid.0)
            .unwrap_or_else(|| panic!("process {key:?} is not alive"));

        assert_eq!(
            process.start_time, key.start_time,
            "process identity mismatch for {key:?}"
        );

        update(process);
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub fn get(&self, pid: i32) -> Option<TestProcessData> {
        self.state.read().get(&pid).cloned()
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub fn try_get(&self, pid: i32) -> anyhow::Result<TestProcessData> {
        self.get(pid)
            .ok_or_else(|| anyhow::anyhow!("process {pid} is not alive"))
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub fn get_all(&self) -> Vec<TestProcessData> {
        self.state.read().values().cloned().collect()
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub fn remove(&self, key: ProcessKey) {
        let mut state = self.state.write();
        let should_remove = state
            .get(&key.pid.0)
            .is_some_and(|process| process.start_time == key.start_time);

        if should_remove {
            state.remove(&key.pid.0);
        }
    }
}

////////////////////////////////////////////////////////////////////////////////
/// methods required by TestRuntimePlatform
impl TestProcesses {
    ////////////////////////////////////////////////////////////////////////////////
    pub fn read_process(&self, pid: ProcessId) -> Option<VerifiedProcessInfo> {
        self.get(pid.0).map(Self::into_verified_process)
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub fn read_process_list(&self) -> HashMap<ProcessId, Option<VerifiedProcessInfo>> {
        self.get_all()
            .into_iter()
            .map(|e| (ProcessId(e.pid), Some(Self::into_verified_process(e))))
            .collect()
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub fn read_process_cpu(
        &self,
        pid: i32,
        expected_start_time: u64,
    ) -> anyhow::Result<CpuRecord> {
        let process = self.try_get(pid)?;
        let actual_start_time = process.start_time;

        anyhow::ensure!(
            expected_start_time == actual_start_time,
            "start time mismatch for PID {pid}: expected {expected_start_time}, found {actual_start_time}",
        );

        Ok(CpuRecord {
            clock_ticks_per_second: TEST_CLOCK_TICKS_PER_SECOND,
            counters: process.cpu,
            utilization: None,
        })
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub fn read_process_io(&self, pid: i32) -> anyhow::Result<StorageRecord> {
        let process = self.try_get(pid)?;
        let io = process
            .io
            .ok_or_else(|| anyhow::anyhow!("process {pid} has no I/O access"))?;

        Ok(StorageRecord {
            counters: io,
            rates: None,
        })
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub fn read_process_memory(&self, pid: i32) -> anyhow::Result<MemoryRecord> {
        Ok(self.try_get(pid)?.memory)
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn into_verified_process(process: TestProcessData) -> VerifiedProcessInfo {
        let pid = ProcessId(process.pid);

        VerifiedProcessInfo {
            info: ProcessInfo {
                pid,
                command: process.comm,
                kernel_thread: process.kernel_thread,
                start_time: process.start_time,
                exit_result: None,
            },
            threads: HashSet::from([ThreadId {
                pid: process.pid,
                tid: process.pid,
            }]),
        }
    }
}

////////////////////////////////////////////////////////////////////////////////
/// Single-threaded process living in a test runtime, exits with code 0 when dropped
pub struct TestProcess {
    shared: Arc<TestRuntimeShared>,
    pid: i32,
    kernel_thread: bool,
    start_time: u64,
    exited: bool,
}

impl TestProcess {
    ////////////////////////////////////////////////////////////////////////////////
    /// Inserts the process into the in-memory state and sends `fork`
    pub(super) fn spawn(shared: Arc<TestRuntimeShared>, data: TestProcessData) -> Self {
        let process_id = data.pid;
        let kernel_thread = data.kernel_thread;
        let start_time = data.start_time;

        shared.processes.insert(TestProcessData {
            pid: process_id,
            comm: data.comm,
            kernel_thread,
            start_time,
            cpu: data.cpu,
            memory: data.memory,
            io: data.io,
        });

        let this = Self {
            shared,
            pid: process_id,
            kernel_thread,
            start_time,
            exited: false,
        };

        this.send_discovery_event(NetlinkProcessEvent::Fork(NetlinkProcessForkEvent {
            child_pid: this.pid(),
            child_tgid: this.pid(),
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
        self.shared
            .processes
            .update(self.key(), |process| process.cpu = cpu.clone());
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Sets memory in bytes
    pub fn set_memory(&mut self, memory: &MemoryRecord) {
        self.shared
            .processes
            .update(self.key(), |process| process.memory = memory.clone());
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Sets I/O counters
    pub fn set_io(&mut self, io: Option<&StorageCounters>) {
        self.shared
            .processes
            .update(self.key(), |process| process.io = io.cloned());
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Renames the process
    pub fn set_comm(&mut self, comm: &str) {
        let command = comm.to_string();

        self.shared
            .processes
            .update(self.key(), |process| process.comm = command.clone());

        self.send_discovery_event(NetlinkProcessEvent::Comm(NetlinkProcessCommEvent {
            process_pid: self.pid(),
            process_tgid: self.pid(),
            command,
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
    /// Removes the process, then sends `exit`
    fn exit_checked(&mut self, exit_result: Result<u32, u32>) {
        if std::mem::replace(&mut self.exited, true) {
            return;
        }

        let key = self.key();
        self.shared.processes.remove(key);

        self.send_discovery_event(NetlinkProcessEvent::Exit(NetlinkProcessExitEvent {
            process_pid: self.pid(),
            process_tgid: self.pid(),
            ts_boot_ticks: self.start_time + 1,
            exit_result,
        }));
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn send_discovery_event(&self, event: NetlinkProcessEvent) {
        self.shared.discovery.send(event);
    }
}

impl Drop for TestProcess {
    ////////////////////////////////////////////////////////////////////////////////
    fn drop(&mut self) {
        self.exit_checked(Ok(0));
    }
}
