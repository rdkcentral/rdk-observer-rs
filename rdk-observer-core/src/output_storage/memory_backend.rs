//! In-memory ring buffer for encoded observations

use super::{OutputStorage, WriteReport};
use async_trait::async_trait;
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::io::Read;
use std::pin::pin;
use tokio::sync::Notify;

const RECORD_LENGTH_BYTES: usize = size_of::<u32>();

////////////////////////////////////////////////////////////////////////////////
// Memory backend
////////////////////////////////////////////////////////////////////////////////

pub struct MemoryStorage {
    buffer: Mutex<VecDeque<u8>>,
    record_available: Notify,
}

impl MemoryStorage {
    ////////////////////////////////////////////////////////////////////////////////
    pub fn new(capacity: usize) -> anyhow::Result<Self> {
        let mut buffer = VecDeque::new();
        buffer.try_reserve_exact(capacity)?;
        Ok(Self {
            buffer: Mutex::new(buffer),
            record_available: Notify::new(),
        })
    }

    ////////////////////////////////////////////////////////////////////////////////
    // The length may wrap around the end of the ring
    fn read_length(buffer: &mut VecDeque<u8>) -> anyhow::Result<usize> {
        let mut bytes = [0; RECORD_LENGTH_BYTES];
        buffer.read_exact(&mut bytes)?;
        Ok(u32::from_le_bytes(bytes) as usize)
    }
}

#[async_trait]
impl OutputStorage for MemoryStorage {
    ////////////////////////////////////////////////////////////////////////////////
    async fn write(&self, data: &[u8]) -> anyhow::Result<WriteReport> {
        let mut buffer = self.buffer.lock();
        let required_bytes = RECORD_LENGTH_BYTES + data.len();
        if required_bytes > buffer.capacity() {
            return Ok(WriteReport {
                evicted_records: 0,
                rejected_records: 1,
            });
        }

        let length = u32::try_from(data.len())?;
        let mut report = WriteReport::default();
        while required_bytes > buffer.capacity() - buffer.len() {
            let oldest_length = Self::read_length(&mut buffer)?;
            buffer.drain(..oldest_length);
            report.evicted_records += 1;
        }

        buffer.extend(length.to_le_bytes());
        buffer.extend(data);
        drop(buffer);

        self.record_available.notify_one();
        Ok(report)
    }

    ////////////////////////////////////////////////////////////////////////////////
    async fn read(&self, data: &mut Vec<u8>) -> anyhow::Result<()> {
        loop {
            let mut notified = pin!(self.record_available.notified());
            notified.as_mut().enable();

            if self.try_read(data).await?.is_some() {
                return Ok(());
            }
            notified.await;
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    async fn try_read(&self, data: &mut Vec<u8>) -> anyhow::Result<Option<()>> {
        let mut buffer = self.buffer.lock();
        if buffer.is_empty() {
            return Ok(None);
        }

        let length = Self::read_length(&mut buffer)?;
        data.extend(buffer.drain(..length));
        Ok(Some(()))
    }
}

////////////////////////////////////////////////////////////////////////////////
// Tests
////////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_test::{assert_pending, assert_ready, task::spawn};

    async fn assert_records(storage: &MemoryStorage, expected: &[&[u8]]) -> anyhow::Result<()> {
        let mut data = Vec::new();
        for &record in expected {
            data.clear();
            assert_eq!(storage.try_read(&mut data).await?, Some(()));
            assert_eq!(data, record);
        }
        assert_eq!(storage.try_read(&mut data).await?, None);
        Ok(())
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[tokio::test]
    async fn try_read_returns_none_when_empty() -> anyhow::Result<()> {
        let storage = MemoryStorage::new(32)?;
        let mut data = vec![1, 2];

        assert_eq!(storage.try_read(&mut data).await?, None);
        assert_eq!(data, [1, 2]);
        Ok(())
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[tokio::test]
    async fn read_returns_records_in_fifo_order() -> anyhow::Result<()> {
        let storage = MemoryStorage::new(32)?;
        let records: [&[u8]; 3] = [b"one", b"two", b"three"];
        for record in records {
            storage.write(record).await?;
        }

        let mut data = Vec::new();
        for record in records {
            data.clear();
            storage.read(&mut data).await?;
            assert_eq!(data, record);
        }
        assert_eq!(storage.try_read(&mut data).await?, None);
        Ok(())
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[tokio::test]
    async fn read_and_try_read_append_to_existing_buffer() -> anyhow::Result<()> {
        let storage = MemoryStorage::new(32)?;
        storage.write(&[3, 4]).await?;
        storage.write(&[5, 6]).await?;

        let mut data = vec![1, 2];
        storage.read(&mut data).await?;
        assert_eq!(data, [1, 2, 3, 4]);

        assert_eq!(storage.try_read(&mut data).await?, Some(()));
        assert_eq!(data, [1, 2, 3, 4, 5, 6]);
        Ok(())
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[tokio::test]
    async fn read_waits_until_record_is_available() -> anyhow::Result<()> {
        let storage = MemoryStorage::new(32)?;
        let mut data = Vec::new();

        {
            let mut reader = spawn(storage.read(&mut data));
            assert_pending!(reader.poll());

            storage.write(b"record").await?;
            assert!(reader.is_woken());
            assert_ready!(reader.poll())?;
        }

        assert_eq!(data, b"record");
        Ok(())
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[tokio::test]
    async fn concurrent_readers_receive_different_records() -> anyhow::Result<()> {
        let storage = MemoryStorage::new(32)?;
        let mut first_data = Vec::new();
        let mut second_data = Vec::new();

        {
            let mut first = spawn(storage.read(&mut first_data));
            let mut second = spawn(storage.read(&mut second_data));
            assert_pending!(first.poll());
            assert_pending!(second.poll());

            // Write both records before either reader runs again
            storage.write(b"one").await?;
            storage.write(b"two").await?;
            assert!(first.is_woken());
            assert!(second.is_woken());

            assert_ready!(first.poll())?;
            assert_ready!(second.poll())?;
        }

        // Either reader can receive the first record
        let mut records = [first_data, second_data];
        records.sort();

        assert_eq!(records, [b"one", b"two"]);
        assert_eq!(storage.try_read(&mut Vec::new()).await?, None);
        Ok(())
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[tokio::test]
    async fn accepts_record_at_exact_capacity() -> anyhow::Result<()> {
        let storage = MemoryStorage::new(16)?;

        // 12 data bytes and 4 length bytes fill the ring
        let data = [1; 12];
        assert_eq!(storage.write(&data).await?, WriteReport::default());
        assert_eq!(storage.buffer.lock().len(), 16);
        assert_eq!(storage.buffer.lock().capacity(), 16);
        assert_records(&storage, &[&data]).await
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[tokio::test]
    async fn rejects_oversized_record_without_eviction() -> anyhow::Result<()> {
        let storage = MemoryStorage::new(16)?;
        storage.write(b"one").await?;
        storage.write(b"two").await?;

        // 13 data bytes and 4 length bytes exceed the limit by one byte
        let report = storage.write(&[3; 13]).await?;
        assert_eq!(report.evicted_records, 0);
        assert_eq!(report.rejected_records, 1);
        assert_records(&storage, &[b"one", b"two"]).await?;

        assert_eq!(storage.write(b"next").await?, WriteReport::default());
        Ok(())
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[tokio::test]
    async fn evicts_oldest_record_when_full() -> anyhow::Result<()> {
        let storage = MemoryStorage::new(16)?;

        // Two 8-byte records fill the ring
        storage.write(b"drop").await?;
        storage.write(b"keep").await?;

        let report = storage.write(b"next").await?;
        assert_eq!(report.evicted_records, 1);
        assert_eq!(report.rejected_records, 0);
        assert_records(&storage, &[b"keep", b"next"]).await
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[tokio::test]
    async fn evicts_multiple_records_when_needed() -> anyhow::Result<()> {
        let storage = MemoryStorage::new(24)?;

        // Three 8-byte records fill the ring
        storage.write(b"aaaa").await?;
        storage.write(b"bbbb").await?;
        storage.write(b"keep").await?;

        // The new 16-byte record needs the space of both oldest records
        let incoming = [4; 12];
        let report = storage.write(&incoming).await?;
        assert_eq!(report.evicted_records, 2);
        assert_eq!(report.rejected_records, 0);
        assert_records(&storage, &[b"keep", &incoming]).await?;

        // Each write reports only its own losses
        assert_eq!(storage.write(b"next").await?, WriteReport::default());
        Ok(())
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[tokio::test]
    async fn reads_record_when_length_wraps_around() -> anyhow::Result<()> {
        let storage = MemoryStorage::new(18)?;

        // Two 8-byte records leave room for only 2 bytes of the next length
        storage.write(b"drop").await?;
        storage.write(b"keep").await?;

        let report = storage.write(b"wrap").await?;
        assert_eq!(report.evicted_records, 1);
        assert_eq!(report.rejected_records, 0);

        // The last 2 length bytes and all 4 data bytes wrap to the start
        assert_eq!(storage.buffer.lock().capacity(), 18);
        assert_eq!(storage.buffer.lock().as_slices().1, b"\0\0wrap");
        assert_records(&storage, &[b"keep", b"wrap"]).await
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[tokio::test]
    async fn reads_record_when_data_wraps_around() -> anyhow::Result<()> {
        let storage = MemoryStorage::new(22)?;

        // Two 8-byte records leave room for the length and the first 2 data bytes
        storage.write(b"drop").await?;
        storage.write(b"keep").await?;

        let report = storage.write(b"wrap").await?;
        assert_eq!(report.evicted_records, 1);
        assert_eq!(report.rejected_records, 0);

        // Only the last 2 bytes of "wrap" land at the start
        assert_eq!(storage.buffer.lock().capacity(), 22);
        assert_eq!(storage.buffer.lock().as_slices().1, b"ap");
        assert_records(&storage, &[b"keep", b"wrap"]).await
    }

    ////////////////////////////////////////////////////////////////////////////////
    #[test]
    fn returns_error_when_capacity_is_too_large() {
        assert!(MemoryStorage::new(usize::MAX).is_err());
    }
}
