//! Shared helpers for integration tests.
//!
//! - [test_runtime::TestRuntime]: the real runtime on a test-controlled platform
//! - [test_system::TestSystem]: in-memory system-wide CPU, memory, pressure, storage, and network records
//! - [test_discovery::TestDiscovery]: lifecycle events, can stall or drop them
//! - [test_process::TestProcess]: one in-memory process and its events

#![allow(dead_code)]

pub mod test_discovery;
pub mod test_process;
pub mod test_runtime;
pub mod test_runtime_platform;
pub mod test_system;

use std::time::Duration;

////////////////////////////////////////////////////////////////////////////////
/// Upper bound for any awaited runtime reaction, far below the 30 second
/// reconciliation scan, so a change seen in time was caused by an event
pub const WAIT_TIMEOUT: Duration = Duration::from_secs(5);
