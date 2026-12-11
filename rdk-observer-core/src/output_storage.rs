//! Bounded storage for encoded observation records
//!
//! This module stores encoded Protobuf records in process memory
//! The bounded storage preserves process/system record kinds
//!
//! Serialization belongs to `output_encoding`; `output_worker` prepares and
//! stores records here. The buffer capacity includes encoded record data and
//! per-record bookkeeping

mod file_backend;
mod memory_backend;

use memory_backend::MemoryStorage;

////////////////////////////////////////////////////////////////////////////////
// Public storage model
////////////////////////////////////////////////////////////////////////////////

pub const DEFAULT_CAPACITY: usize = 500_000;

/// Destination used by the output storage
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageDestination {
    Memory, // Store records in process memory
            //  File, //TODO
}

/// Identifies the kind of encoded observation
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservationKind {
    Process,
    System,
}

/// One encoded observation submitted to storage
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedObservation {
    pub kind: ObservationKind,
    pub data: Vec<u8>,
}

/// Result of storing one observation
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WriteReport {
    pub evicted_records: usize,
    pub rejected_records: usize,
}

impl WriteReport {
    ////////////////////////////////////////////////////////////////////////////////
    fn rejected() -> Self {
        Self {
            evicted_records: 0,
            rejected_records: 1,
        }
    }
}

////////////////////////////////////////////////////////////////////////////////
// Shared record accounting
////////////////////////////////////////////////////////////////////////////////

const RECORD_LENGTH_BYTES: usize = std::mem::size_of::<u32>();
const OBSERVATION_KIND_BYTES: usize = 1;
const RECORD_BOOKKEEPING_BYTES: usize = RECORD_LENGTH_BYTES + OBSERVATION_KIND_BYTES;

fn record_size(encoded_data_len: usize) -> Option<usize> {
    RECORD_BOOKKEEPING_BYTES.checked_add(encoded_data_len)
}

enum StorageBackend {
    Memory(MemoryStorage),
    //  File(FileStorage), // TODO
}

////////////////////////////////////////////////////////////////////////////////
// Storage backend
////////////////////////////////////////////////////////////////////////////////

/// Public storage API used by the output worker
pub struct OutputStorage {
    backend: StorageBackend,
}

impl OutputStorage {
    ////////////////////////////////////////////////////////////////////////////////
    /// Create storage at the selected destination
    pub fn new(destination: StorageDestination, capacity: usize) -> Self {
        match destination {
            StorageDestination::Memory => Self {
                backend: StorageBackend::Memory(MemoryStorage::new(capacity)),
            },
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Store one encoded observation
    pub fn write(&mut self, observation: EncodedObservation) -> WriteReport {
        match &mut self.backend {
            StorageBackend::Memory(memory) => memory.write(observation),
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Return the configured byte capacity
    pub fn capacity(&self) -> usize {
        match &self.backend {
            StorageBackend::Memory(memory) => memory.capacity,
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Return the bytes used by retained records
    pub fn used_bytes(&self) -> usize {
        match &self.backend {
            StorageBackend::Memory(memory) => memory.used_bytes,
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Return the number of retained records
    pub fn len(&self) -> usize {
        match &self.backend {
            StorageBackend::Memory(memory) => memory.records.len(),
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Check whether the storage has no retained records
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Return retained records from oldest to newest
    pub fn records(&self) -> Vec<EncodedObservation> {
        match &self.backend {
            StorageBackend::Memory(memory) => memory.records.iter().cloned().collect(),
        }
    }
}

////////////////////////////////////////////////////////////////////////////////
// Default storage
impl Default for OutputStorage {
    fn default() -> Self {
        Self {
            backend: StorageBackend::Memory(MemoryStorage::new(DEFAULT_CAPACITY)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    ////////////////////////////////////////////////////////////////////////////////
    #[test]
    fn output_storage_exposes_memory_backend() {
        let mut storage = OutputStorage::new(StorageDestination::Memory, 20);

        storage.write(EncodedObservation {
            kind: ObservationKind::Process,
            data: vec![1, 2, 3],
        });

        storage.write(EncodedObservation {
            kind: ObservationKind::System,
            data: vec![4, 5],
        });

        assert_eq!(storage.capacity(), 20);
        assert_eq!(storage.used_bytes(), 15);
        assert_eq!(storage.len(), 2);
        assert!(!storage.is_empty());

        let records = storage.records();

        assert_eq!(records[0].kind, ObservationKind::Process);
        assert_eq!(records[0].data, vec![1, 2, 3]);

        assert_eq!(records[1].kind, ObservationKind::System);
        assert_eq!(records[1].data, vec![4, 5]);
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[test]
    fn output_storage_default_uses_in_memory_capacity() {
        let storage = OutputStorage::default();

        assert_eq!(storage.capacity(), DEFAULT_CAPACITY);
        assert_eq!(storage.used_bytes(), 0);
        assert_eq!(storage.len(), 0);
        assert!(storage.is_empty());
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[test]
    fn record_size_includes_bookkeeping() {
        assert_eq!(record_size(0), Some(RECORD_BOOKKEEPING_BYTES));
        assert_eq!(record_size(100), Some(105));
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[test]
    fn record_size_detects_overflow() {
        assert_eq!(record_size(usize::MAX), None);
    }
}
