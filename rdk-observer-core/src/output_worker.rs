//! Observation record preparation, encoding, and buffering worker.
//!
//! This module will run a worker started by `runtime` to receive system and process measurements
//! from `collector_worker` tasks through channels. It will prepare records while
//! preserving timestamps, PID/start-time identities, raw and derived
//! measurements, units, and the distinction between unavailable values and zero.
//!
//! Collection tasks will calculate configured derived measurements before
//! forwarding observations. Per-process tasks will emit independent records
//! with their own timestamps and a required process identity. Thread observations
//! will hold a collection of entries for that process, each with its own thread
//! identity, metadata, and optional CPU/I/O measurements. Memory records will
//! describe the whole process. Sampling several targets does not imply an atomic view.
//!
//! The worker will use `output_encoding` and `output_model` to encode observations
//! as Protobuf `ObservationRecord` messages containing a system, process, or forensic
//! record, then queue them through `output_storage` in the 500 KB in-memory
//! ring buffer. Process lifecycle events will stay within discovery and
//! collection coordination.
//!
//! Consumption or delivery of buffered records by an external collector or
//! local consumer will be defined separately, using the Protobuf format from
//! ADR-0004. The consuming component, retrieval interface, record removal,
//! buffer overflow policy, and input channel backpressure remain to be defined.
//! Preparation, encoding, and buffering failures will be reported to the runtime.
//! Pending record handling during shutdown also remains to be defined.

use crate::output_model::ObservationRecord;
use crate::runtime::RuntimeContext;
use tracing::info;

////////////////////////////////////////////////////////////////////////////////
pub struct OutputWorker {
    context: RuntimeContext,
}

impl OutputWorker {
    ////////////////////////////////////////////////////////////////////////////////
    pub fn new(context: RuntimeContext) -> Self {
        Self { context }
    }

    ////////////////////////////////////////////////////////////////////////////////
    pub async fn run(self, events: async_channel::Receiver<ObservationRecord>) {
        while let Ok(record) = events.recv().await {
            let buffer = crate::output_encoding::encode(record);
            // todo: pass record to storage when it is implemented
        }
        info!("events rx channel closed, stopping the worker");
    }
}
