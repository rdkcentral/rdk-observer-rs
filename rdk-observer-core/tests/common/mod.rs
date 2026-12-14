//! Shared helpers for integration tests.
//!
//! - [test_runtime::TestRuntime]: the real runtime on a test-controlled platform
//! - [test_system::TestSystem]: in-memory system-wide CPU, memory, pressure, storage, and network records

#![allow(dead_code)]

pub mod test_runtime;
pub mod test_runtime_platform;
pub mod test_system;
