//! Platform specific dependencies of the runtime.
//!
//! Components never access `/proc`, `/sys`, the netlink process connector or
//! routing netlink directly, they go through the [RuntimePlatform] stored in
//! `RuntimeContext`. The default platform describes the real system, tests
//! replace it with a fake that serves scripted process snapshots, collector
//! readings and a process discovery they feed.

use crate::output_model::{
    CpuRecord, MemoryRecord, StorageRecord, SystemCpuRecord, SystemMemoryRecord,
    SystemNetworkRecord, SystemPressureRecord, SystemStorageRecord,
};
use crate::process_discovery::NetlinkProcessDiscovery;
use crate::process_worker::{ProcessId, VerifiedProcessInfo};
use std::any::Any;
use std::collections::HashMap;

////////////////////////////////////////////////////////////////////////////////
/// Provides platform specific dependencies used by components, useful for testing
pub trait RuntimePlatform: Any + Send + Sync {
    ////////////////////////////////////////////////////////////////////////////////
    fn process_discovery(&self) -> NetlinkProcessDiscovery {
        NetlinkProcessDiscovery::default()
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_process(&self, pid: ProcessId) -> anyhow::Result<Option<VerifiedProcessInfo>> {
        crate::process_worker::read_process(pid)
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_process_list(&self) -> anyhow::Result<HashMap<ProcessId, Option<VerifiedProcessInfo>>> {
        crate::process_worker::read_process_list()
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_system_cpu(&self) -> anyhow::Result<SystemCpuRecord> {
        crate::collector_cpu::read_system_cpu()
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_process_cpu(&self, pid: i32, expected_start_time: u64) -> anyhow::Result<CpuRecord> {
        crate::collector_cpu::read_process_cpu(pid, expected_start_time)
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_system_io(&self) -> anyhow::Result<Vec<SystemStorageRecord>> {
        crate::collector_io::read_system_io()
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_process_io(&self, pid: i32) -> anyhow::Result<StorageRecord> {
        crate::collector_io::read_process_io(pid)
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_system_memory(&self) -> anyhow::Result<SystemMemoryRecord> {
        crate::collector_memory::read_system_memory()
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_process_memory(&self, pid: i32) -> anyhow::Result<MemoryRecord> {
        crate::collector_memory::read_process_memory(pid)
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_system_network(&self) -> anyhow::Result<Vec<SystemNetworkRecord>> {
        crate::collector_network::read_system_network()
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn read_system_pressure(&self) -> anyhow::Result<SystemPressureRecord> {
        crate::collector_pressure::read_system_pressure()
    }
}

////////////////////////////////////////////////////////////////////////////////
/// Provides default platform specific dependencies used by components
pub struct DefaultRuntimePlatform;

impl RuntimePlatform for DefaultRuntimePlatform {}
