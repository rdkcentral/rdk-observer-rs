mod common;

use crate::common::wait_until;
use common::WAIT_TIMEOUT;
use common::test_runtime::TestRuntime;
use rdk_observer_core::output_model::MemoryRecord;
use rdk_observer_core::process_discovery::{
    NetlinkProcessEvent, NetlinkProcessExitEvent, NetlinkProcessForkEvent,
};
use rdk_observer_core::process_registry::{ProcessKey, ProcessRegistryEvent};
use rdk_observer_core::process_worker::{ProcessId, UNVERIFIED_PROCESS_COMMAND};
use std::time::Duration;
use tokio::sync::broadcast::Receiver;

////////////////////////////////////////////////////////////////////////////////
/// How long a stalled or dropped event is given to (wrongly) take effect
const NO_EFFECT_GRACE: Duration = Duration::from_millis(100);

////////////////////////////////////////////////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn spawned_process_is_registered_from_fork_event() {
    let runtime = TestRuntime::start_default().await;
    let registry = &runtime.context().process_registry;

    let process = runtime.spawn("child");

    let registered = wait_until("registered", || registry.get_process(&process.key())).await;
    assert_eq!(registered.command(), "child");
    assert_eq!(registered.key(), process.key());
    assert_eq!(registered.kernel_thread(), process.kernel_thread());
    assert!(registered.exit_result.is_none());
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn kernel_thread_is_registered_as_such() {
    let runtime = TestRuntime::start_default().await;
    let registry = &runtime.context().process_registry;

    let process = runtime.spawn_with("kworker/0:1", |e| {
        e.kernel_thread = true;
        e.memory = MemoryRecord::default();
    });

    let registered = wait_until("registered", || registry.get_process(&process.key())).await;
    assert!(registered.kernel_thread());
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn comm_change_updates_registered_command() {
    let runtime = TestRuntime::start_default().await;
    let registry = &runtime.context().process_registry;

    let mut process = runtime.spawn("before");
    let key = process.key();
    wait_until("registered", || registry.get_process(&key)).await;

    process.set_comm("after");

    wait_until("renamed", || {
        registry
            .get_process(&key)
            .filter(|e| e.command() == "after")
    })
    .await;
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn dropped_process_finishes_with_exit_code_zero() {
    let runtime = TestRuntime::start_default().await;
    let registry = &runtime.context().process_registry;

    let process = runtime.spawn("short");
    let key = process.key();
    wait_until("registered", || registry.get_process(&key)).await;

    drop(process);

    let finished = wait_until("finished", || registry.get_finished_process(&key)).await;
    assert_eq!(finished.exit_result, Some(Ok(0)));
    assert!(registry.get_process(&key).is_none());
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn killed_process_finishes_with_signal() {
    let runtime = TestRuntime::start_default().await;
    let registry = &runtime.context().process_registry;

    let process = runtime.spawn("victim");
    wait_until("registered", || registry.get_process(&process.key())).await;

    let key = process.exit(Err(9));
    let finished = wait_until("finished", || registry.get_finished_process(&key)).await;
    assert_eq!(finished.exit_result, Some(Err(9)));
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn lifecycle_is_published_to_subscribers_in_order() {
    let runtime = TestRuntime::start_default().await;
    let (_, mut events) = runtime.context().process_registry.subscribe_with_snapshot();

    let mut process = runtime.spawn("app");
    let key = process.key();
    assert!(matches!(
        next_event(&mut events, key).await,
        ProcessRegistryEvent::Started(_),
    ));

    process.set_comm("app-renamed");
    assert!(matches!(
        next_event(&mut events, key).await,
        ProcessRegistryEvent::Updated(_),
    ));

    drop(process);
    assert!(matches!(
        next_event(&mut events, key).await,
        ProcessRegistryEvent::Finished(_),
    ));
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn reused_pid_is_registered_as_a_new_identity() {
    let runtime = TestRuntime::start_default().await;
    let registry = &runtime.context().process_registry;

    let old = runtime.spawn_with("old", |e| e.pid = 500);
    wait_until("old registered", || registry.get_process(&old.key())).await;

    let old_key = old.exit(Ok(0));
    wait_until("old finished", || registry.get_finished_process(&old_key)).await;

    let new = runtime.spawn_with("new", |e| e.pid = 500);
    let registered = wait_until("new registered", || registry.get_process(&new.key())).await;
    assert_ne!(registered.key(), old_key);
    assert_eq!(registered.command(), "new");

    let old_finished = registry.get_finished_process(&old_key).unwrap();
    assert_eq!(old_finished.command(), "old");
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn short_lived_process_missing_from_proc_is_kept_as_unverified() {
    let runtime = TestRuntime::start_default().await;
    let discovery = runtime.discovery();
    let registry = &runtime.context().process_registry;

    // process exits and is reaped before the worker reads /proc: raw events only
    let pid = 300;
    let forked_at = 5000;
    discovery.send(NetlinkProcessEvent::Fork(NetlinkProcessForkEvent {
        child_pid: pid,
        child_tgid: pid,
        ts_boot_ticks: forked_at,
    }));
    discovery.send(NetlinkProcessEvent::Exit(NetlinkProcessExitEvent {
        process_pid: pid,
        process_tgid: pid,
        ts_boot_ticks: forked_at + 1,
        exit_result: Err(9),
    }));

    let key = ProcessKey {
        pid: ProcessId(pid),
        start_time: forked_at,
    };
    let finished = wait_until("finished", || registry.get_finished_process(&key)).await;
    assert_eq!(finished.command(), UNVERIFIED_PROCESS_COMMAND);
    assert_eq!(finished.exit_result, Some(Err(9)));
    assert!(registry.get_process(&key).is_none());
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn closed_discovery_is_restarted_and_events_keep_flowing() {
    let runtime = TestRuntime::start_default().await;
    let registry = &runtime.context().process_registry;

    runtime.discovery().restart().await;
    let process = runtime.spawn("after-restart");

    wait_until("registered", || registry.get_process(&process.key())).await;
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn stalled_events_are_applied_in_order_when_resumed() {
    let runtime = start_after_initial_scan().await;
    let registry = &runtime.context().process_registry;

    runtime.discovery().set_stalled(true);
    let mut process = runtime.spawn("app");
    let key = process.key();
    process.set_comm("app-renamed");

    tokio::time::sleep(NO_EFFECT_GRACE).await;
    assert!(registry.get_process(&key).is_none());

    runtime.discovery().set_stalled(false);

    // the delayed fork reads /proc as it is now, already renamed
    let registered = wait_until("registered", || registry.get_process(&key)).await;
    assert_eq!(registered.command(), "app-renamed");
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn process_with_dropped_fork_is_found_by_refresh_scan() {
    let runtime = start_after_initial_scan().await;
    let registry = &runtime.context().process_registry;

    runtime.discovery().set_dropping(true);
    let process = runtime.spawn("unannounced");

    tokio::time::sleep(NO_EFFECT_GRACE).await;
    assert!(registry.get_process(&process.key()).is_none());

    runtime.discovery().request_refresh();

    let registered = wait_until("registered", || registry.get_process(&process.key())).await;
    assert_eq!(registered.command(), "unannounced");
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn process_with_dropped_exit_is_finished_by_refresh_scan() {
    let runtime = TestRuntime::start_default().await;
    let registry = &runtime.context().process_registry;

    let process = runtime.spawn("app");
    let key = process.key();
    wait_until("registered", || registry.get_process(&key)).await;

    runtime.discovery().set_dropping(true);
    drop(process);

    tokio::time::sleep(NO_EFFECT_GRACE).await;
    assert!(registry.get_process(&key).is_some());

    runtime.discovery().request_refresh();

    // exit code was only carried by the lost event
    let finished = wait_until("finished", || registry.get_finished_process(&key)).await;
    assert!(finished.exit_result.is_none());
}

////////////////////////////////////////////////////////////////////////////////
/// Starts a runtime and waits for its initial scan to finish
async fn start_after_initial_scan() -> TestRuntime {
    let mut runtime = TestRuntime::default();

    // spawned before any discovery is open, its fork event is lost and only a
    // scan can register it; the next scheduled scan is far beyond any test
    let sentinel = runtime.spawn("scan-sentinel");
    runtime.start().await;

    let registry = &runtime.context().process_registry;
    wait_until("initial scan", || registry.get_process(&sentinel.key())).await;
    runtime
}

////////////////////////////////////////////////////////////////////////////////
/// Waits for the next registry event of `key`, skipping other processes
async fn next_event(
    events: &mut Receiver<ProcessRegistryEvent>,
    key: ProcessKey,
) -> ProcessRegistryEvent {
    tokio::time::timeout(WAIT_TIMEOUT, async {
        loop {
            let event = events.recv().await.unwrap();
            let event_key = match &event {
                ProcessRegistryEvent::Started(e) => *e,
                ProcessRegistryEvent::Updated(e) => *e,
                ProcessRegistryEvent::Finished(e) => *e,
            };
            if event_key == key {
                return event;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("no registry event for {key:?} within {WAIT_TIMEOUT:?}"))
}
