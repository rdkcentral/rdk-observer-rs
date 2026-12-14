//! System-wide records of a test runtime.
//!
//! [TestSystem] stores in-memory CPU, memory, pressure, storage,
//! and network records exposed through the test platform.

use parking_lot::RwLock;
use rdk_observer_core::output_model::{
    SystemCpuRecord, SystemMemoryRecord, SystemNetworkRecord, SystemPressureRecord,
    SystemStorageRecord,
};

#[derive(Default)]
struct TestSystemState {
    cpu: SystemCpuRecord,
    memory: SystemMemoryRecord,
    disks: Vec<SystemStorageRecord>,
    network: Vec<SystemNetworkRecord>,
    pressure: SystemPressureRecord,
}

////////////////////////////////////////////////////////////////////////////////
/// System-wide stats read by the observer
pub struct TestSystem {
    state: RwLock<TestSystemState>,
}

impl TestSystem {
    ////////////////////////////////////////////////////////////////////////////////
    /// Creates a test system with its default state
    pub(super) fn new() -> Self {
        Self {
            state: RwLock::new(TestSystemState::default()),
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Sets the aggregate CPU record
    pub fn set_cpu(&self, value: &SystemCpuRecord) {
        self.state.write().cpu = value.clone();
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Returns the current aggregate CPU record
    pub fn read_cpu(&self) -> SystemCpuRecord {
        self.state.read().cpu.clone()
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Sets the system memory record
    pub fn set_memory(&self, value: &SystemMemoryRecord) {
        self.state.write().memory = value.clone();
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Returns the current system memory record
    pub fn read_memory(&self) -> SystemMemoryRecord {
        self.state.read().memory.clone()
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Sets the system pressure record
    pub fn set_pressure(&self, value: &SystemPressureRecord) {
        self.state.write().pressure = value.clone();
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Returns the current system pressure record
    pub fn read_pressure(&self) -> SystemPressureRecord {
        self.state.read().pressure.clone()
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Sets the system network records
    pub fn set_network(&self, value: &[SystemNetworkRecord]) {
        self.state.write().network = value.to_vec();
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Returns the current network records
    pub fn read_network(&self) -> Vec<SystemNetworkRecord> {
        self.state.read().network.clone()
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Sets the system storage records
    pub fn set_disks(&self, value: &[SystemStorageRecord]) {
        self.state.write().disks = value.to_vec();
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Returns the current storage records
    pub fn read_disks(&self) -> Vec<SystemStorageRecord> {
        self.state.read().disks.clone()
    }
}
