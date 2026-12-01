//! Process discovery of a test runtime, replacing the netlink connector.
//!
//! [TestDiscovery] delivers lifecycle events to whatever discovery the process
//! worker currently uses. It can misbehave like a real connector:
//! - stalled: events are held back and delivered in order once resumed
//! - dropping: events are silently lost
//! - restarted: the open discovery is closed as if the socket died

use parking_lot::Mutex;
use rdk_observer_core::process_discovery::{NetlinkProcessDiscovery, NetlinkProcessEvent};
use std::collections::VecDeque;
use std::sync::Arc;
use tokio::sync::Notify;
use tokio::sync::mpsc::error::TrySendError;

////////////////////////////////////////////////////////////////////////////////
/// Backend for [NetlinkProcessDiscovery] that allows triggering all of its events
struct TestDiscoveryBackend {
    connected: tokio::sync::watch::Sender<bool>,
    events: tokio::sync::mpsc::Sender<NetlinkProcessEvent>,
    refresh: Arc<Notify>,
}

////////////////////////////////////////////////////////////////////////////////
#[derive(Default)]
struct TestDeliveryState {
    /// delay events delivery until unstalled
    stalled: bool,
    /// drop all events
    dropping: bool,
    /// events held back while stalled, oldest first
    held: VecDeque<NetlinkProcessEvent>,
}

////////////////////////////////////////////////////////////////////////////////
/// Test-controlled source of process lifecycle events
pub struct TestDiscovery {
    state: Mutex<TestDeliveryState>,
    /// backend of currently connected [NetlinkProcessDiscovery]
    backend: tokio::sync::watch::Sender<Option<Arc<TestDiscoveryBackend>>>,
}

impl TestDiscovery {
    ////////////////////////////////////////////////////////////////////////////////
    /// Create new idle instance without anything open
    pub(super) fn new() -> Self {
        Self {
            state: Default::default(),
            backend: tokio::sync::watch::Sender::new(None),
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Discovery factory called by the process worker on start and after a close
    pub(super) fn build(&self) -> NetlinkProcessDiscovery {
        let (connected_tx, connected_rx) = tokio::sync::watch::channel(true);
        let (events_tx, events_rx) = tokio::sync::mpsc::channel(1024);
        let refresh = Arc::new(Notify::new());

        self.backend
            .send_replace(Some(Arc::new(TestDiscoveryBackend {
                connected: connected_tx,
                events: events_tx,
                refresh: refresh.clone(),
            })));

        NetlinkProcessDiscovery::external(connected_rx, refresh, events_rx)
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Waits until the process worker has built a discovery
    pub async fn wait_open(&self) {
        let mut current = self.backend.subscribe();
        let opened = tokio::time::timeout(super::WAIT_TIMEOUT, current.wait_for(|e| e.is_some()))
            .await
            .is_ok_and(|e| e.is_ok());

        assert!(
            opened,
            "process discovery was not opened within {:?}",
            super::WAIT_TIMEOUT
        );
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Sends an event, can be stalled or dropped
    pub fn send(&self, event: NetlinkProcessEvent) {
        let mut state = self.state.lock();
        if state.dropping {
            return;
        }
        if state.stalled {
            return state.held.push_back(event);
        }
        self.deliver(event);
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Holds events back while `true`, resuming delivers held events in order
    pub fn set_stalled(&self, stalled: bool) {
        let mut state = self.state.lock();
        state.stalled = stalled;

        if !stalled {
            while let Some(event) = state.held.pop_front() {
                self.deliver(event);
            }
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Reports the source as connected or not, changing the scan interval
    pub fn set_connected(&self, connected: bool) {
        self.backend_strict().connected.send_replace(connected);
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Loses every event sent while `true`, without reporting the loss
    pub fn set_dropping(&self, dropping: bool) {
        self.state.lock().dropping = dropping;
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Requests an early reconciliation scan, as netlink does on `ENOBUFS`
    pub fn request_refresh(&self) {
        self.backend_strict().refresh.notify_one();
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Closes the open discovery (as if the socket died)
    /// and waits for the process worker to build a new one
    pub async fn restart(&self) {
        self.backend.send_replace(None);
        self.wait_open().await;
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Queues an event to the open discovery, lost if there is none or it is closed
    fn deliver(&self, event: NetlinkProcessEvent) {
        let Some(backend) = self.backend.borrow().clone() else {
            return;
        };
        if let Err(TrySendError::Full(_)) = backend.events.try_send(event) {
            panic!("discovery events queue is full");
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Gets a backend, panics if there is none
    fn backend_strict(&self) -> Arc<TestDiscoveryBackend> {
        let backend = self.backend.borrow().clone();
        backend.expect("process discovery is not open")
    }
}
