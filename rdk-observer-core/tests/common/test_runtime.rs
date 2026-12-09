//! Observer runtime with a test-controlled platform.
//!
//! [TestRuntime] runs the real runtime against an in-memory test platform:
//! - system-wide stats are set through [TestSystem]
//! - lifecycle events triggered through [TestDiscovery]
//! - processes are spawned with [TestProcess]

use super::test_discovery::TestDiscovery;
use super::test_process::{TestProcess, TestProcessData, TestProcesses};
use super::test_system::TestSystem;
use crate::common::test_runtime_platform::TestRuntimePlatform;
use rdk_observer_core::process_worker::ProcessId;
use rdk_observer_core::runtime::{Runtime, RuntimeConfig, RuntimeContext};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use tokio::task::JoinSet;

////////////////////////////////////////////////////////////////////////////////
const FIRST_PID: i32 = 1000;
const FIRST_START_TIME: u64 = 1000;
const START_TIME_STEP: u64 = 100;

////////////////////////////////////////////////////////////////////////////////
/// Running observer runtime with a test-controlled platform
pub struct TestRuntime {
    shared: Arc<TestRuntimeShared>,
    runtime: Option<Runtime>,
    join_set: JoinSet<()>,
    context: RuntimeContext,
    next_pid: AtomicI32,
    next_start_time: AtomicU64,
}

/// State shared between test runtime components
pub struct TestRuntimeShared {
    pub system: TestSystem,
    pub processes: TestProcesses,
    pub discovery: TestDiscovery,
}

impl TestRuntime {
    ////////////////////////////////////////////////////////////////////////////////
    /// Same as [TestRuntime::default] but allows adjusting the defaults
    pub fn new(config_fn: impl FnOnce(&mut RuntimeConfig)) -> Self {
        let mut config = RuntimeConfig::default();
        config_fn(&mut config);

        let shared = Arc::new(TestRuntimeShared {
            system: TestSystem::new(),
            processes: TestProcesses::default(),
            discovery: TestDiscovery::new(),
        });

        let platform = TestRuntimePlatform::new(shared.clone());
        let runtime = Runtime::new_with_platform(config, platform);
        let context = runtime.context();

        Self {
            shared,
            runtime: Some(runtime),
            join_set: Default::default(),
            context,
            next_pid: AtomicI32::new(FIRST_PID),
            next_start_time: AtomicU64::new(FIRST_START_TIME),
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub async fn start_default() -> Self {
        let mut this = Self::default();
        this.start().await;
        this
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Starts a runtime represented by this test runtime
    pub async fn start(&mut self) {
        let Some(runtime) = self.runtime.take() else {
            return;
        };

        let runtime_future = async move {
            let result = runtime.run().await;
            result.expect("runtime error");
        };

        self.join_set.spawn(runtime_future);
        self.shared.discovery.wait_open().await;
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Context of the running runtime
    pub fn context(&self) -> &RuntimeContext {
        &self.context
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// System-wide stats read by the runtime
    pub fn system(&self) -> &TestSystem {
        &self.shared.system
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Source of process lifecycle events
    pub fn discovery(&self) -> &TestDiscovery {
        &self.shared.discovery
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Spawns a sleeping userspace process with the next free PID and a new start time
    pub fn spawn(&self, comm: &str) -> TestProcess {
        self.spawn_with(comm, |_| {})
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Same as [TestRuntime::spawn], but allows adjusting the defaults
    pub fn spawn_with(
        &self,
        comm: &str,
        configure: impl FnOnce(&mut TestProcessData),
    ) -> TestProcess {
        let pid = self.next_pid();
        let comm = comm.to_string();
        let start_time = self.next_start_time();
        let mut data = TestProcessData::new(pid, comm, start_time);
        configure(&mut data);

        TestProcess::spawn(self.shared.clone(), data)
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Generate next process pid
    fn next_pid(&self) -> ProcessId {
        ProcessId(self.next_pid.fetch_add(1, Ordering::Relaxed))
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Generate next process monotonic start time
    fn next_start_time(&self) -> u64 {
        self.next_start_time
            .fetch_add(START_TIME_STEP, Ordering::Relaxed)
    }
}

impl Default for TestRuntime {
    ////////////////////////////////////////////////////////////////////////////////
    fn default() -> Self {
        Self::new(|_| {})
    }
}
