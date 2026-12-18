//! File storage with mmap

use anyhow::ensure;
use memmap2::MmapMut;
use rustix::fs::{FallocateFlags, fallocate};
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use tokio::task::spawn_blocking;

const FILE_NAME: &str = "observations.buffer";
const FILE_MAGIC: &[u8; 8] = b"RDKOBS01";
const FILE_HEADER_BYTES: usize = 32;

////////////////////////////////////////////////////////////////////////////////
// File backend
////////////////////////////////////////////////////////////////////////////////

//   +------------------------------------+  --+
//   | magic (RDKOBS01)           8 bytes |    |
//   +------------------------------------+    |
//   | capacity                   8 bytes |    |
//   +------------------------------------+    +-- Header (32 bytes)
//   | head                       8 bytes |    |
//   +------------------------------------+    |
//   | tail                       8 bytes |    |
//   +====================================+  --+
//   | length (4 bytes) | Protobuf data 1 |  --+
//   +------------------+-----------------+    |
//   | length (4 bytes) | Protobuf data 2 |    |
//   +------------------+-----------------+    +-- Records
//   |                ...                 |    |
//   +------------------+-----------------+    |
//   | length (4 bytes) | Protobuf data N |  --+
//   +------------------+-----------------+

pub struct FileStorage {
    buffer: MmapMut,
}

impl FileStorage {
    ////////////////////////////////////////////////////////////////////////////////
    pub async fn new(directory: &Path, capacity: usize) -> anyhow::Result<Self> {
        let directory = directory.to_owned();
        spawn_blocking(move || Self::open(&directory, capacity)).await?
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn open(directory: &Path, capacity: usize) -> anyhow::Result<Self> {
        ensure!(
            capacity >= FILE_HEADER_BYTES,
            "file too small for the header"
        );
        fs::create_dir_all(directory)?;
        let mut file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .custom_flags(libc::O_NOFOLLOW)
            .open(directory.join(FILE_NAME))?;

        let size = file.metadata()?.len();
        if size != 0 {
            Self::check_header(&mut file, size)?;
        }

        let capacity = capacity as u64;
        let reset = size != capacity;
        if reset {
            // discard all records when capacity changes
            file.set_len(0)?;
            fallocate(&file, FallocateFlags::empty(), 0, capacity)?;
        }

        let buffer = unsafe { MmapMut::map_mut(&file)? };
        let mut storage = Self { buffer };
        if reset {
            storage.init_header(capacity);
        }
        Ok(storage)
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn check_header(file: &mut File, size: u64) -> anyhow::Result<()> {
        let mut header = [0; FILE_HEADER_BYTES];
        file.read_exact(&mut header)?;
        ensure!(&header[..8] == FILE_MAGIC, "invalid file format");

        let stored_capacity = u64::from_le_bytes(header[8..16].try_into()?);
        ensure!(stored_capacity == size, "invalid file size");
        Ok(())
    }

    ////////////////////////////////////////////////////////////////////////////////
    fn init_header(&mut self, capacity: u64) {
        // magic | capacity | head | tail (8 bytes each)
        self.buffer[..8].copy_from_slice(FILE_MAGIC);
        self.buffer[8..16].copy_from_slice(&capacity.to_le_bytes());
        self.buffer[16..32].fill(0); // head = tail = 0
    }
}
