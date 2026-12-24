mod common;

use crate::common::wait_until;
use common::test_runtime::TestRuntime;
use rdk_observer_core::output_model::{
    BlockDeviceIdentity, CpuCounters, InterfaceCounters, MemoryRecord, PressureResourceRecord,
    PressureStallRecord, StorageCounters, SystemCpuCounters, SystemCpuRecord, SystemMemoryRecord,
    SystemNetworkInterfaceIdentity, SystemNetworkRecord, SystemPressureRecord,
    SystemStorageCounters, SystemStorageRecord,
};
use rdk_observer_core::process_filter::ProcessFilter;
use std::collections::HashSet;
use std::ops::Sub;
use std::time::Duration;

////////////////////////////////////////////////////////////////////////////////
/// Collection interval for tests that need more than the first sample
const FAST_COLLECTION_INTERVAL: Duration = Duration::from_millis(20);

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn system_registry_collects_every_resource() {
    let mut runtime = TestRuntime::default();

    let cpu = SystemCpuRecord {
        counters: SystemCpuCounters {
            user_ticks: Some(100),
            nice_ticks: Some(1),
            system_ticks: Some(20),
            idle_ticks: Some(1000),
            iowait_ticks: Some(7),
            irq_ticks: Some(2),
            softirq_ticks: Some(3),
            steal_ticks: Some(4),
            guest_ticks: Some(5),
            guest_nice_ticks: Some(6),
        },
        ..Default::default()
    };
    let memory = SystemMemoryRecord {
        total_bytes: Some(4 << 20),
        available_bytes: Some(2 << 20),
    };
    let disk = SystemStorageRecord {
        device_identity: BlockDeviceIdentity {
            major: 179,
            minor: 0,
            name: "mmcblk0".to_string(),
        },
        counters: SystemStorageCounters {
            read_operations: Some(10),
            write_operations: Some(5),
            read_sectors: Some(80),
            write_sectors: Some(40),
        },
        rates: None,
    };
    let network = SystemNetworkRecord {
        interface_identity: SystemNetworkInterfaceIdentity {
            interface_index: 2,
            network_namespace_inode: 99,
            name: "eth0".to_string(),
        },
        counters: InterfaceCounters {
            rx_bytes: 4096,
            tx_bytes: 2048,
            rx_packets: 40,
            tx_packets: 20,
            rx_errors: 1,
            tx_errors: 2,
            rx_dropped: 3,
            tx_dropped: 4,
        },
        rates: None,
    };
    let stall = PressureStallRecord {
        avg10_percent: 2.5,
        avg60_percent: 1.0,
        avg300_percent: 0.5,
        total_microseconds: 777,
    };
    let pressure = SystemPressureRecord {
        cpu: None,
        memory: Some(PressureResourceRecord {
            some: stall.clone(),
            full: stall,
        }),
        io: None,
    };

    // set up before starting, so the very first samples already see it
    let system = runtime.system();
    system.set_cpu(&cpu);
    system.set_memory(&memory);
    system.set_disks(std::slice::from_ref(&disk));
    system.set_network(std::slice::from_ref(&network));
    system.set_pressure(&pressure);
    runtime.start().await;

    // every resource is collected independently, wait until all are sampled
    let registry = &runtime.context().system_registry;
    let snapshot = wait_until("system records", || {
        let snapshot = registry.get_snapshot();
        snapshot
            .last_cpu_record
            .as_ref()
            .filter(|(_, e)| *e == cpu)?;
        snapshot
            .last_memory_record
            .as_ref()
            .filter(|(_, e)| *e == memory)?;
        snapshot
            .last_io_records
            .as_ref()
            .filter(|(_, e)| !e.is_empty())?;
        snapshot
            .last_pressure_record
            .as_ref()
            .filter(|(_, e)| *e == pressure)?;
        snapshot
            .last_network_records
            .as_ref()
            .filter(|(_, e)| !e.is_empty())?;
        Some(snapshot)
    })
    .await;

    let (_, disks) = snapshot.last_io_records.unwrap();
    assert_eq!(disks.len(), 1);
    assert_eq!(disks[0].device_identity, disk.device_identity);
    assert_eq!(disks[0].counters, disk.counters);

    let (_, interfaces) = snapshot.last_network_records.unwrap();
    assert_eq!(interfaces.len(), 1);
    assert_eq!(interfaces[0].interface_identity, network.interface_identity);
    assert_eq!(interfaces[0].counters, network.counters);
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn system_registry_follows_changes() {
    let mut runtime = TestRuntime::new(|config| {
        config.system_collection_interval = FAST_COLLECTION_INTERVAL;
    });
    runtime.start().await;
    let registry = &runtime.context().system_registry;

    let memory = || registry.get_snapshot().last_memory_record.map(|(_, e)| e);
    wait_until("initial memory", memory).await;

    let changed = SystemMemoryRecord {
        total_bytes: Some(8 << 20),
        available_bytes: Some(1 << 20),
    };
    runtime.system().set_memory(&changed);

    wait_until("changed memory", || memory().filter(|e| *e == changed)).await;
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn system_cpu_utilization_is_derived_from_consecutive_samples() {
    let mut runtime = TestRuntime::new(|config| {
        config.system_collection_interval = FAST_COLLECTION_INTERVAL;
    });
    runtime.start().await;
    let registry = &runtime.context().system_registry;

    // CPU half busy: busy and idle ticks grow at the same rate between any two samples
    let mut ticks = 0;
    let utilization = wait_until("system cpu utilization", || {
        ticks += 5;
        runtime.system().set_cpu(&SystemCpuRecord {
            counters: SystemCpuCounters {
                user_ticks: Some(ticks),
                idle_ticks: Some(ticks),
                ..Default::default()
            },
            ..Default::default()
        });
        registry
            .get_snapshot()
            .last_cpu_record
            .and_then(|(_, e)| e.utilization)
    })
    .await;

    assert!(utilization.interval_ns > 0);
    assert!(utilization.percent.sub(50.0).abs() < 0.1);
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn system_network_rates_are_derived_from_consecutive_samples() {
    let mut runtime = TestRuntime::new(|config| {
        config.system_collection_interval = FAST_COLLECTION_INTERVAL;
    });
    runtime.start().await;
    let registry = &runtime.context().system_registry;

    // transmitted bytes grow twice as fast as received bytes between any two samples
    let mut bytes = 0;
    let rates = wait_until("system network rates", || {
        bytes += 1000;
        runtime.system().set_network(&[SystemNetworkRecord {
            interface_identity: SystemNetworkInterfaceIdentity {
                interface_index: 2,
                network_namespace_inode: 99,
                name: "eth0".to_string(),
            },
            counters: InterfaceCounters {
                rx_bytes: bytes,
                tx_bytes: bytes * 2,
                ..Default::default()
            },
            rates: None,
        }]);

        let (_, records) = registry.get_snapshot().last_network_records?;
        // collections can happen without a change in between
        records
            .first()?
            .rates
            .filter(|e| e.rx_bytes_per_second.is_some_and(|e| e > 0.0))
    })
    .await;

    assert!(rates.interval_ns > 0);
    let ratio = rates.tx_bytes_per_second.unwrap() / rates.rx_bytes_per_second.unwrap();
    assert!(ratio.sub(2.0).abs() < 0.001);
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn process_stats_are_collected_into_registry() {
    let runtime = TestRuntime::start_default().await;
    let registry = &runtime.context().process_registry;

    let cpu = CpuCounters {
        user_ticks: Some(30),
        system_ticks: Some(12),
    };
    let memory = MemoryRecord {
        virtual_bytes: Some(8 << 20),
        resident_bytes: Some(4 << 20),
        proportional_bytes: Some(3 << 20),
    };
    let io = StorageCounters {
        read_bytes: Some(4096),
        write_bytes: Some(512),
        read_syscalls: Some(9),
        write_syscalls: Some(2),
    };

    let process = runtime.spawn_with("app", |e| {
        e.cpu = cpu.clone();
        e.memory = memory.clone();
        e.io = Some(io.clone());
    });

    wait_until("collected stats", || {
        registry.get_process(&process.key()).filter(|e| {
            e.last_cpu_record
                .as_ref()
                .is_some_and(|(_, e)| e.counters == cpu)
                && e.last_memory_record
                    .as_ref()
                    .is_some_and(|(_, e)| *e == memory)
                && e.last_io_record
                    .as_ref()
                    .is_some_and(|(_, e)| e.counters == io)
        })
    })
    .await;
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn process_without_io_access_keeps_other_stats() {
    let runtime = TestRuntime::start_default().await;
    let registry = &runtime.context().process_registry;

    // without io from the start, a collection before a later `set_io(None)` would keep it
    let process = runtime.spawn_with("restricted", |e| e.io = None);

    let registered = wait_until("collected stats", || {
        registry
            .get_process(&process.key())
            .filter(|e| e.last_cpu_record.is_some() && e.last_memory_record.is_some())
    })
    .await;
    assert!(registered.last_io_record.is_none());
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn finished_process_keeps_last_stats_in_history() {
    let runtime = TestRuntime::start_default().await;
    let registry = &runtime.context().process_registry;

    let process = runtime.spawn("app");
    let key = process.key();
    wait_until("collected stats", || {
        registry
            .get_process(&key)
            .filter(|e| e.last_memory_record.is_some())
    })
    .await;

    drop(process);

    let finished = wait_until("finished", || registry.get_finished_process(&key)).await;
    assert!(finished.last_memory_record.is_some());
    assert!(finished.last_cpu_record.is_some());
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn filtered_out_processes_are_not_registered() {
    let mut runtime = TestRuntime::new(|config| {
        config.process_filter = ProcessFilter {
            include_commands: HashSet::from(["kept".to_string()]),
            exclude_userspace_processes: true,
            ..Default::default()
        };
    });
    runtime.start().await;
    let registry = &runtime.context().process_registry;

    let dropped = runtime.spawn("dropped");
    let kernel_thread = runtime.spawn_with("kworker/0:1", |e| {
        e.kernel_thread = true;
        e.memory = MemoryRecord::default();
    });
    let kept = runtime.spawn("kept");

    // events are handled in order, so earlier processes were already decided on
    wait_until("kept registered", || registry.get_process(&kept.key())).await;
    assert!(registry.get_process(&kernel_thread.key()).is_some());
    assert!(registry.get_process(&dropped.key()).is_none());
    assert_eq!(registry.get_process_count(), 2);
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn process_renamed_into_filter_is_registered() {
    let mut runtime = TestRuntime::new(|config| {
        config.process_filter = ProcessFilter {
            include_rdk_processes: true,
            exclude_userspace_processes: true,
            ..Default::default()
        };
    });
    runtime.start().await;
    let registry = &runtime.context().process_registry;

    let mut process = runtime.spawn("launcher");
    let marker = runtime.spawn("rdkMarker");
    wait_until("marker registered", || registry.get_process(&marker.key())).await;
    assert!(registry.get_process(&process.key()).is_none());

    // exec of an RDK binary renames the process, it starts passing the filter
    process.set_comm("rdkShell");

    let registered = wait_until("registered", || registry.get_process(&process.key())).await;
    assert_eq!(registered.command(), "rdkShell");
}
