//! In-memory bounded observation storage

use std::collections::VecDeque;

use super::{EncodedObservation, WriteReport, record_size};

////////////////////////////////////////////////////////////////////////////////
// Memory backend
////////////////////////////////////////////////////////////////////////////////

pub(super) struct MemoryStorage {
    pub(super) capacity: usize,
    pub(super) used_bytes: usize,
    pub(super) records: VecDeque<EncodedObservation>,
}

impl MemoryStorage {
    ////////////////////////////////////////////////////////////////////////////////
    /// Create an empty memory backend
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            capacity,
            used_bytes: 0,
            records: VecDeque::new(),
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Store one record and evict old records when needed
    pub(super) fn write(&mut self, observation: EncodedObservation) -> WriteReport {
        let Some(required_bytes) = record_size(observation.data.len()) else {
            return WriteReport::rejected();
        };

        if required_bytes > self.capacity {
            return WriteReport::rejected();
        }

        let mut report = WriteReport::default();

        while required_bytes > self.capacity - self.used_bytes {
            if !self.evict_oldest() {
                return WriteReport::rejected();
            }

            report.evicted_records += 1;
        }

        self.used_bytes += required_bytes;
        self.records.push_back(observation);

        report
    }

    ////////////////////////////////////////////////////////////////////////////////
    // Remove one complete oldest record and release its accounted bytes
    fn evict_oldest(&mut self) -> bool {
        let Some(oldest) = self.records.front() else {
            return false;
        };

        let Some(oldest_size) = record_size(oldest.data.len()) else {
            return false;
        };

        self.records.pop_front();
        self.used_bytes -= oldest_size;

        true
    }
}

////////////////////////////////////////////////////////////////////////////////
// Tests
////////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod tests {
    use super::MemoryStorage;
    use crate::output_storage::{EncodedObservation, ObservationKind, WriteReport};

    ////////////////////////////////////////////////////////////////////////////////
    #[test]
    fn memory_storage_starts_empty() {
        let storage = MemoryStorage::new(500_000);

        assert_eq!(storage.capacity, 500_000);
        assert_eq!(storage.used_bytes, 0);
        assert!(storage.records.is_empty());
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[test]
    fn memory_storage_accepts_record_when_space_is_available() {
        let mut storage = MemoryStorage::new(105);

        let report = storage.write(EncodedObservation {
            kind: ObservationKind::Process,
            data: vec![1, 2, 3],
        });

        assert_eq!(report, WriteReport::default());
        assert_eq!(storage.used_bytes, 8);
        assert_eq!(storage.records.len(), 1);
        assert_eq!(storage.records[0].kind, ObservationKind::Process);
        assert_eq!(storage.records[0].data, vec![1, 2, 3]);
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[test]
    fn memory_storage_evicts_multiple_oldest_records() {
        let mut storage = MemoryStorage::new(22);

        storage.write(EncodedObservation {
            kind: ObservationKind::Process,
            data: vec![1, 1, 1],
        });

        storage.write(EncodedObservation {
            kind: ObservationKind::System,
            data: vec![2, 2, 2],
        });

        storage.write(EncodedObservation {
            kind: ObservationKind::Process,
            data: vec![3],
        });

        // The new record uses 16 bytes
        // Records 1 and 2 are evicted
        let report = storage.write(EncodedObservation {
            kind: ObservationKind::System,
            data: vec![4; 11],
        });

        assert_eq!(report.evicted_records, 2);
        assert_eq!(report.rejected_records, 0);
        assert_eq!(storage.records.len(), 2);

        assert_eq!(storage.records[0].kind, ObservationKind::Process);
        assert_eq!(storage.records[0].data, vec![3]);

        assert_eq!(storage.records[1].kind, ObservationKind::System);
        assert_eq!(storage.records[1].data, vec![4; 11]);

        assert_eq!(storage.used_bytes, 22);
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[test]
    fn oversized_record_is_rejected_without_eviction() {
        let mut storage = MemoryStorage::new(10);

        storage.write(EncodedObservation {
            kind: ObservationKind::Process,
            data: vec![1, 2, 3],
        });

        // The new record needs 11 bytes and cannot fit in the buffer
        let report = storage.write(EncodedObservation {
            kind: ObservationKind::System,
            data: vec![4, 5, 6, 7, 8, 9],
        });

        assert_eq!(report.evicted_records, 0);
        assert_eq!(report.rejected_records, 1);

        assert_eq!(storage.records.len(), 1);
        assert_eq!(storage.used_bytes, 8);
        assert_eq!(storage.records[0].kind, ObservationKind::Process);
        assert_eq!(storage.records[0].data, vec![1, 2, 3]);
    }
}
