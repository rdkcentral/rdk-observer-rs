use crate::common::test_runtime::TestRuntimeShared;
use rdk_observer_core::output_model::{
    CpuRecord, MemoryRecord, StorageRecord, SystemCpuRecord, SystemMemoryRecord,
    SystemNetworkRecord, SystemPressureRecord, SystemStorageRecord,
};
use rdk_observer_core::process_discovery::NetlinkProcessDiscovery;
use rdk_observer_core::process_worker::{ProcessId, ProcessInfo, ThreadId, VerifiedProcessInfo};
use rdk_observer_core::runtime_platform::RuntimePlatform;
use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Arc;

use super::test_process::TestProcessData;

const TEST_CLOCK_TICKS_PER_SECOND: u64 = 100;

////////////////////////////////////////////////////////////////////////////////
/// [RuntimePlatform] implementation for integration tests environment
pub struct TestRuntimePlatform {
    shared: Arc<TestRuntimeShared>,
}

impl TestRuntimePlatform {
    ////////////////////////////////////////////////////////////////////////////////
    pub fn new(shared: Arc<TestRuntimeShared>) -> Self {
        Self { shared }
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_process_snapshot(&self, pid: i32) -> anyhow::Result<TestProcessData> {
        self.shared
            .processes
            .get(ProcessId(pid))
            .ok_or_else(|| anyhow::anyhow!("process {pid} is not alive"))
    }
}

impl RuntimePlatform for TestRuntimePlatform {
    ////////////////////////////////////////////////////////////////////////////////
    fn process_discovery(&self) -> NetlinkProcessDiscovery {
        self.shared.discovery.build()
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_process(&self, pid: ProcessId) -> anyhow::Result<Option<VerifiedProcessInfo>> {
        Ok(self.shared.processes.get(pid).map(into_verified_process))
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_process_list(&self) -> anyhow::Result<HashMap<ProcessId, Option<VerifiedProcessInfo>>> {
        Ok(self
            .shared
            .processes
            .get_all()
            .into_iter()
            .map(|process| (process.pid, Some(into_verified_process(process))))
            .collect())
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_system_cpu(&self) -> anyhow::Result<SystemCpuRecord> {
        Ok(self.shared.system.read_cpu())
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_process_cpu(&self, pid: i32, expected_start_time: u64) -> anyhow::Result<CpuRecord> {
        let process = self.read_process_snapshot(pid)?;
        verify_start_time(pid, expected_start_time, process.start_time)?;

        Ok(CpuRecord {
            clock_ticks_per_second: TEST_CLOCK_TICKS_PER_SECOND,
            counters: process.cpu,
            utilization: None,
        })
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_system_io(&self) -> anyhow::Result<Vec<SystemStorageRecord>> {
        Ok(self.shared.system.read_disks())
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_process_io(&self, pid: i32) -> anyhow::Result<StorageRecord> {
        let process = self.read_process_snapshot(pid)?;
        let io = process
            .io
            .ok_or_else(|| anyhow::anyhow!("process {pid} has no I/O access"))?;

        Ok(StorageRecord {
            counters: io,
            rates: None,
        })
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_system_memory(&self) -> anyhow::Result<SystemMemoryRecord> {
        Ok(self.shared.system.read_memory())
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_process_memory(&self, pid: i32) -> anyhow::Result<MemoryRecord> {
        Ok(self.read_process_snapshot(pid)?.memory)
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_system_network(&self) -> anyhow::Result<Vec<SystemNetworkRecord>> {
        Ok(self.shared.system.read_network())
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_system_pressure(&self) -> anyhow::Result<SystemPressureRecord> {
        Ok(self.shared.system.read_pressure())
    }
}

////////////////////////////////////////////////////////////////////////////////
fn verify_start_time(
    pid: i32,
    expected_start_time: u64,
    actual_start_time: u64,
) -> anyhow::Result<()> {
    if actual_start_time != expected_start_time {
        anyhow::bail!(
            "starttime mismatch for PID {pid}: expected {expected_start_time}, found {actual_start_time}"
        );
    }

    Ok(())
}

////////////////////////////////////////////////////////////////////////////////
fn into_verified_process(process: TestProcessData) -> VerifiedProcessInfo {
    let pid = process.pid;

    VerifiedProcessInfo {
        info: ProcessInfo {
            pid,
            command: process.comm,
            kernel_thread: process.kernel_thread,
            start_time: process.start_time,
            exit_result: None,
        },
        threads: HashSet::from([ThreadId {
            pid: pid.0,
            tid: pid.0,
        }]),
    }
}
