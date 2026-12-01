//! Observer runtime with a test-controlled platform.
//!
//! [TestRuntime] runs the real runtime against a procfs/sysfs tree in a temp
//! directory:
//! - system-wide stats are set through [TestSystem]
//! - lifecycle events triggered through [TestDiscovery]
//! - processes are spawned with [TestProcess]

use super::test_discovery::TestDiscovery;
use super::test_process::{TestProcess, TestProcessConfig};
use super::test_system::TestSystem;
use rdk_observer_core::runtime::{Runtime, RuntimeConfig, RuntimeContext};
use rdk_observer_core::runtime_platform::RuntimePlatform;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use tempfile::TempDir;
use tokio::task::JoinSet;

////////////////////////////////////////////////////////////////////////////////
const FIRST_PID: i32 = 1000;
const FIRST_START_TIME: u64 = 1000;
const START_TIME_STEP: u64 = 100;

////////////////////////////////////////////////////////////////////////////////
/// Running observer runtime with a test-controlled platform
pub struct TestRuntime {
    runtime: Option<Runtime>,
    join_set: JoinSet<()>,
    context: RuntimeContext,
    system: TestSystem,
    discovery: Arc<TestDiscovery>,
    sys_root: PathBuf,
    proc_root: PathBuf,
    next_pid: AtomicI32,
    next_start_time: AtomicU64,
    /// declared last, so it is removed after everything that uses it
    root: TempDir,
}

impl TestRuntime {
    ////////////////////////////////////////////////////////////////////////////////
    /// Same as [TestRuntime::default] but allows adjusting the defaults
    pub fn new(config_fn: impl FnOnce(&mut RuntimeConfig)) -> Self {
        let root = tempfile::Builder::new()
            .prefix("test-runtime-")
            .tempdir()
            .expect("failed to create temp dir");

        let proc_root = root.path().join("proc");
        let sys_root = root.path().join("sys");
        let system = TestSystem::new(sys_root.clone(), proc_root.clone());
        let discovery = Arc::new(TestDiscovery::new());

        let mut config = RuntimeConfig::default();
        config_fn(&mut config);

        let factory = discovery.clone();
        let platform = RuntimePlatform {
            sys_root: sys_root.clone(),
            proc_root: proc_root.clone(),
            process_discovery: Arc::new(move || factory.build()),
        };

        let runtime = Runtime::new_with_platform(config, platform);
        let context = runtime.context();

        Self {
            runtime: Some(runtime),
            join_set: Default::default(),
            context,
            system,
            discovery,
            sys_root,
            proc_root,
            next_pid: AtomicI32::new(FIRST_PID),
            next_start_time: AtomicU64::new(FIRST_START_TIME),
            root,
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
        self.discovery.wait_open().await;
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Context of the running runtime
    pub fn context(&self) -> &RuntimeContext {
        &self.context
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// System-wide stats read by the runtime
    pub fn system(&self) -> &TestSystem {
        &self.system
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Source of process lifecycle events
    pub fn discovery(&self) -> &TestDiscovery {
        &self.discovery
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
        config_fn: impl FnOnce(&mut TestProcessConfig),
    ) -> TestProcess {
        let pid = self.next_pid();
        let comm = comm.to_string();
        let start_time = self.next_start_time();
        let mut config = TestProcessConfig::new(pid, comm, start_time);
        config_fn(&mut config);

        TestProcess::spawn(self.proc_root.clone(), self.discovery.clone(), config)
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Generate next process pid
    fn next_pid(&self) -> i32 {
        self.next_pid.fetch_add(1, Ordering::Relaxed)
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
