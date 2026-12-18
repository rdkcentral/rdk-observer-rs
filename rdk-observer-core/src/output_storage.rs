//! Bounded FIFO storage for encoded Protobuf observations
//!
//! The encoded bytes include the observation type
//! Each backend counts its own bookkeeping length

mod file_backend;
mod memory_backend;

use async_trait::async_trait;
pub use file_backend::FileStorage;
pub use memory_backend::MemoryStorage;

////////////////////////////////////////////////////////////////////////////////
// Storage API
////////////////////////////////////////////////////////////////////////////////

/// Record losses from a single write
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WriteReport {
    pub evicted_records: usize,
    pub rejected_records: usize,
}

#[async_trait]
pub trait OutputStorage: Send + Sync {
    ////////////////////////////////////////////////////////////////////////////////
    /// Store one complete record and evict the oldest records if needed
    /// A record larger than the buffer is rejected without any evictions
    async fn write(&self, data: &[u8]) -> anyhow::Result<WriteReport>;

    ////////////////////////////////////////////////////////////////////////////////
    /// Wait for a record, then remove the oldest one and append it to `data`
    async fn read(&self, data: &mut Vec<u8>) -> anyhow::Result<()>;

    ////////////////////////////////////////////////////////////////////////////////
    /// Remove the oldest record and append it to `data` if available
    /// If the buffer is empty, return None and leave `data` unchanged
    async fn try_read(&self, data: &mut Vec<u8>) -> anyhow::Result<Option<()>>;
}
