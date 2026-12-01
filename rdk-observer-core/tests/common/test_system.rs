//! System-wide stats of a test runtime.
//!
//! [TestSystem] owns:
//! - `/proc/stat`
//! - `/proc/meminfo`
//! - `/proc/pressure/*`
//! - `/proc/diskstats`
//! - `/proc/net/dev`
//! - `/sys/dev/block`

use rdk_observer_core::output_model::{
    BlockDeviceIdentity, PressureResourceRecord, PressureStallRecord, SystemCpuCounters,
    SystemMemoryRecord, SystemNetworkRecord, SystemPressureRecord, SystemStorageCounters,
    SystemStorageRecord,
};
use std::path::PathBuf;

////////////////////////////////////////////////////////////////////////////////
/// System-wide stats read by the observer
pub struct TestSystem {
    sys_root: PathBuf,
    proc_root: PathBuf,
}

impl TestSystem {
    ////////////////////////////////////////////////////////////////////////////////
    /// Writes a valid but empty system under the given roots
    pub(super) fn new(sys_root: PathBuf, proc_root: PathBuf) -> Self {
        let this = Self {
            sys_root,
            proc_root,
        };

        this.set_cpu(&SystemCpuCounters::default());
        this.set_memory(&SystemMemoryRecord {
            total_bytes: Some(2 << 30),
            available_bytes: Some(3 << 29),
        });
        this.set_pressure(&SystemPressureRecord {
            cpu: Some(zero_pressure()),
            memory: Some(zero_pressure()),
            io: Some(zero_pressure()),
        });
        this.set_disks(&[], &[]);
        this.set_network(&[]);
        this
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Sets aggregate CPU counters (`/proc/stat`) with a single `cpu0`
    pub fn set_cpu(&self, value: &SystemCpuCounters) {
        let lines = [
            value.user_ticks,
            value.nice_ticks,
            value.system_ticks,
            value.idle_ticks,
            value.iowait_ticks,
            value.irq_ticks,
            value.softirq_ticks,
            value.steal_ticks,
            value.guest_ticks,
            value.guest_nice_ticks,
        ];

        let line = lines.map(|e| e.unwrap_or(0).to_string()).join(" ");
        let contents = format!(
            "cpu  {line}\n\
             cpu0 {line}\n\
             intr 0\n\
             ctxt 0\n\
             btime 1700000000\n\
             processes 1\n\
             procs_running 1\n\
             procs_blocked 0\n\
             softirq 0 0 0 0 0 0 0 0 0 0 0\n"
        );

        super::write_atomic(&self.proc_root.join("stat"), &contents);
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Sets system memory (`/proc/meminfo`) in bytes rounded down to KiB
    pub fn set_memory(&self, value: &SystemMemoryRecord) {
        let total_kb = value.total_bytes.unwrap_or(0) / 1024;
        let available_kb = value.available_bytes.map(|e| e / 1024);

        let mut contents = format!(
            "MemTotal:       {total_kb} kB\nMemFree:        {} kB\n",
            available_kb.unwrap_or(total_kb / 2),
        );
        if let Some(available_kb) = available_kb {
            contents += &format!("MemAvailable:   {available_kb} kB\n");
        }

        // keys `procfs` treats as mandatory
        for key in [
            "Buffers",
            "Cached",
            "SwapCached",
            "Active",
            "Inactive",
            "SwapTotal",
            "SwapFree",
            "Dirty",
            "Writeback",
            "Mapped",
            "Slab",
            "Committed_AS",
            "VmallocTotal",
            "VmallocUsed",
            "VmallocChunk",
        ] {
            contents += &format!("{key}: {:>8} kB\n", 0);
        }

        super::write_atomic(&self.proc_root.join("meminfo"), &contents);
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Sets pressure information (`/proc/pressure/*`)
    pub fn set_pressure(&self, value: &SystemPressureRecord) {
        let dir = self.proc_root.join("pressure");
        for (name, resource) in [
            ("cpu", &value.cpu),
            ("memory", &value.memory),
            ("io", &value.io),
        ] {
            let Some(resource) = resource else {
                super::remove_file(&dir.join(name));
                continue;
            };

            let contents = [
                render_pressure_line("some", &resource.some),
                render_pressure_line("full", &resource.full),
            ];

            super::write_atomic(&dir.join(name), &contents.join(""));
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Sets network interfaces (`/proc/net/dev`)
    pub fn set_network(&self, interfaces: &[SystemNetworkRecord]) {
        let mut contents = String::from(
            "Inter-|   Receive                                                |  Transmit\n \
             face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n",
        );
        contents += "    lo: 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0\n";
        for e in interfaces {
            let c = &e.counters;
            contents += &format!(
                "{:>6}: {} {} {} {} 0 0 0 0 {} {} {} {} 0 0 0 0\n",
                e.interface_identity.name,
                c.rx_bytes,
                c.rx_packets,
                c.rx_errors,
                c.rx_dropped,
                c.tx_bytes,
                c.tx_packets,
                c.tx_errors,
                c.tx_dropped
            );
        }
        super::write_atomic(&self.proc_root.join("net/dev"), &contents);
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Sets block devices (`/proc/diskstats`, `/sys/dev/block`)
    pub fn set_disks(&self, disks: &[SystemStorageRecord], partitions: &[BlockDeviceIdentity]) {
        let block_dir = self.sys_root.join("dev/block");
        if block_dir.exists() {
            std::fs::remove_dir_all(&block_dir).expect("failed to clear sys/dev/block");
        }
        super::create_dir(&block_dir);

        let no_counters = SystemStorageCounters::default();
        let devices = disks
            .iter()
            .map(|e| (&e.device_identity, &e.counters, false))
            .chain(partitions.iter().map(|e| (e, &no_counters, true)));

        let mut contents = String::new();
        for (identity, counters, partition) in devices {
            let v = |e: Option<u64>| e.unwrap_or(0);
            // 20 fields (kernel 5.5+): 14 classic + discard (4) + flush (2)
            contents += &format!(
                "{:>4} {:>7} {} {} 0 {} 0 {} 0 {} 0 0 0 0 0 0 0 0 0 0\n",
                identity.major,
                identity.minor,
                identity.name,
                v(counters.read_operations),
                v(counters.read_sectors),
                v(counters.write_operations),
                v(counters.write_sectors),
            );

            let device_dir = block_dir.join(format!("{}:{}", identity.major, identity.minor));
            super::write_atomic(
                &device_dir.join("dev"),
                &format!("{}:{}\n", identity.major, identity.minor),
            );

            if partition {
                super::write_atomic(&device_dir.join("partition"), "1\n");
            }
        }
        super::write_atomic(&self.proc_root.join("diskstats"), &contents);
    }
}

////////////////////////////////////////////////////////////////////////////////
fn zero_pressure() -> PressureResourceRecord {
    let idle = PressureStallRecord {
        avg10_percent: 0.0,
        avg60_percent: 0.0,
        avg300_percent: 0.0,
        total_microseconds: 0,
    };
    PressureResourceRecord {
        some: idle.clone(),
        full: idle,
    }
}

////////////////////////////////////////////////////////////////////////////////
/// One `some` or `full` line of a `/proc/pressure/*` file
fn render_pressure_line(kind: &str, p: &PressureStallRecord) -> String {
    format!(
        "{kind} avg10={:.2} avg60={:.2} avg300={:.2} total={}\n",
        p.avg10_percent, p.avg60_percent, p.avg300_percent, p.total_microseconds,
    )
}
