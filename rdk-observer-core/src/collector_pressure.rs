//! Resource pressure collection.
//!
//! This module will provide functions for CPU, memory, and I/O pressure readings,
//! called by `collector_worker` according to configuration. Process targets will
//! come from `process_registry` where the source supports process attribution.
//! System pressure will remain distinguishable from process measurements.
//!
//! Sources, fields, and supported scopes remain to be defined by an ADR.
//! Unsupported process measurements will be represented as unavailable.
//! Readings will retain timestamps, identities, values, and units for processing
//! and encoding by `output_worker`.

use procfs::{CpuPressure, FromRead, IoPressure, MemoryPressure};

use crate::output_model::{PressureResourceRecord, PressureStallRecord, SystemPressureRecord};
use crate::runtime::RuntimeContext;

////////////////////////////////////////////////////////////////////////////////
/// Reads system CPU, memory, and I/O pressure from `/proc/pressure`.
///
/// A resource is unavailable when its PSI file cannot be read.
pub fn read_system_pressure(context: &RuntimeContext) -> anyhow::Result<SystemPressureRecord> {
    let pressure_dir = context.platform.proc_root.join("pressure");

    let cpu_path = pressure_dir.join("cpu");
    let cpu = match CpuPressure::from_file(&cpu_path) {
        Ok(pressure) => Some(pressure_resource_record(pressure.some, pressure.full)),
        Err(e) => {
            tracing::warn!(?e, "failed to read {cpu_path:?}");
            None
        }
    };

    let memory_path = pressure_dir.join("memory");
    let memory = match MemoryPressure::from_file(&memory_path) {
        Ok(pressure) => Some(pressure_resource_record(pressure.some, pressure.full)),
        Err(e) => {
            tracing::warn!(?e, "failed to read {memory_path:?}");
            None
        }
    };

    let io_path = pressure_dir.join("io");
    let io = match IoPressure::from_file(&io_path) {
        Ok(pressure) => Some(pressure_resource_record(pressure.some, pressure.full)),
        Err(e) => {
            tracing::warn!(?e, "failed to read {io_path:?}");
            None
        }
    };

    Ok(SystemPressureRecord { cpu, memory, io })
}

fn pressure_resource_record(
    some: procfs::PressureRecord,
    full: procfs::PressureRecord,
) -> PressureResourceRecord {
    PressureResourceRecord {
        some: PressureStallRecord {
            avg10_percent: some.avg10,
            avg60_percent: some.avg60,
            avg300_percent: some.avg300,
            total_microseconds: some.total,
        },
        full: PressureStallRecord {
            avg10_percent: full.avg10,
            avg60_percent: full.avg60,
            avg300_percent: full.avg300,
            total_microseconds: full.total,
        },
    }
}
