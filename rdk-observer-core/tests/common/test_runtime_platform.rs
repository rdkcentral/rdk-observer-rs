use crate::common::test_runtime::TestRuntimeShared;
use rdk_observer_core::output_model::{
    CpuRecord, MemoryRecord, StorageRecord, SystemCpuRecord, SystemMemoryRecord,
    SystemNetworkRecord, SystemPressureRecord, SystemStorageRecord,
};
use rdk_observer_core::process_discovery::NetlinkProcessDiscovery;
use rdk_observer_core::process_worker::{ProcessId, VerifiedProcessInfo};
use rdk_observer_core::runtime_platform::RuntimePlatform;
use std::collections::HashMap;
use std::sync::Arc;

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
}

impl RuntimePlatform for TestRuntimePlatform {
    ////////////////////////////////////////////////////////////////////////////////
    fn process_discovery(&self) -> NetlinkProcessDiscovery {
        unimplemented!("process_discovery() not yet implemented")
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_process(&self, pid: ProcessId) -> anyhow::Result<Option<VerifiedProcessInfo>> {
        unimplemented!("read_process({pid}) not yet implemented")
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_process_list(&self) -> anyhow::Result<HashMap<ProcessId, Option<VerifiedProcessInfo>>> {
        unimplemented!("read_process_list() not yet implemented")
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_system_cpu(&self) -> anyhow::Result<SystemCpuRecord> {
        unimplemented!("read_system_cpu() not yet implemented")
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_process_cpu(&self, pid: i32, expected_start_time: u64) -> anyhow::Result<CpuRecord> {
        unimplemented!("read_process_cpu({pid}, {expected_start_time}) not yet implemented")
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_system_io(&self) -> anyhow::Result<Vec<SystemStorageRecord>> {
        unimplemented!("read_system_io() not yet implemented")
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_process_io(&self, pid: i32) -> anyhow::Result<StorageRecord> {
        unimplemented!("read_process_io({pid}) not yet implemented")
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_system_memory(&self) -> anyhow::Result<SystemMemoryRecord> {
        unimplemented!("read_system_memory() not yet implemented")
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_process_memory(&self, pid: i32) -> anyhow::Result<MemoryRecord> {
        unimplemented!("read_process_memory({pid}) not yet implemented")
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_system_network(&self) -> anyhow::Result<Vec<SystemNetworkRecord>> {
        unimplemented!("read_system_network() not yet implemented")
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_system_pressure(&self) -> anyhow::Result<SystemPressureRecord> {
        unimplemented!("read_system_pressure() not yet implemented")
    }
}
