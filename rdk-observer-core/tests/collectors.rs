mod common;

use common::test_runtime::TestRuntime;
use rdk_observer_core::collector_cpu::{read_process_cpu, read_system_cpu};
use rdk_observer_core::collector_io::{read_process_io, read_system_io};
use rdk_observer_core::collector_memory::{read_process_memory, read_system_memory};
use rdk_observer_core::collector_network::read_system_network;
use rdk_observer_core::collector_pressure::read_system_pressure;
use rdk_observer_core::output_model::{
    BlockDeviceIdentity, CpuCounters, InterfaceCounters, MemoryRecord, PressureResourceRecord,
    PressureStallRecord, StorageCounters, SystemCpuCounters, SystemMemoryRecord,
    SystemNetworkRecord, SystemPressureRecord, SystemStorageCounters, SystemStorageRecord,
};

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn fresh_runtime_has_a_valid_empty_system() {
    let runtime = TestRuntime::default();
    let context = runtime.context();

    read_system_cpu(context).unwrap();
    read_system_memory(context).unwrap();

    let disks = read_system_io(context).unwrap();
    assert!(disks.is_empty());

    // only `lo`, which is skipped
    let interfaces = read_system_network(context).unwrap();
    assert!(interfaces.is_empty());

    let pressure = read_system_pressure(context).unwrap();
    assert!(pressure.cpu.is_some() && pressure.memory.is_some() && pressure.io.is_some());
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn system_cpu() {
    let runtime = TestRuntime::default();
    let context = runtime.context();

    let counters = SystemCpuCounters {
        user_ticks: Some(100),
        nice_ticks: Some(1),
        system_ticks: Some(50),
        idle_ticks: Some(1000),
        iowait_ticks: Some(7),
        irq_ticks: Some(2),
        softirq_ticks: Some(3),
        steal_ticks: Some(4),
        guest_ticks: Some(5),
        guest_nice_ticks: Some(6),
    };

    runtime.system().set_cpu(&counters);

    let record = read_system_cpu(context).unwrap();
    assert_eq!(record.counters, counters);
    assert!(record.utilization.is_none());
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn system_memory() {
    let runtime = TestRuntime::default();
    let context = runtime.context();

    let mut memory = SystemMemoryRecord {
        total_bytes: Some(4 << 20),
        available_bytes: Some(2 << 20),
    };
    runtime.system().set_memory(&memory);
    let record = read_system_memory(context).unwrap();
    assert_eq!(record, memory);

    memory.available_bytes = None;
    runtime.system().set_memory(&memory);
    let record = read_system_memory(context).unwrap();
    assert_eq!(record, memory);
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn system_io_skips_partitions() {
    let runtime = TestRuntime::default();
    let context = runtime.context();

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
    let partition = BlockDeviceIdentity {
        major: 179,
        minor: 1,
        name: "mmcblk0p1".to_string(),
    };

    runtime
        .system()
        .set_disks(std::slice::from_ref(&disk), &[partition]);

    let records = read_system_io(context).unwrap();
    assert_eq!(records, vec![disk]);
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn system_pressure_missing_resource_is_unavailable() {
    let runtime = TestRuntime::default();
    let context = runtime.context();

    let stall = |avg10_percent: f32, total_microseconds: u64| PressureStallRecord {
        avg10_percent,
        avg60_percent: 0.5,
        avg300_percent: 0.25,
        total_microseconds,
    };
    let pressure = SystemPressureRecord {
        cpu: None,
        memory: Some(PressureResourceRecord {
            some: stall(1.5, 1234),
            full: stall(0.0, 99),
        }),
        io: Some(PressureResourceRecord {
            some: stall(3.0, 5),
            full: stall(2.0, 4),
        }),
    };

    runtime.system().set_pressure(&pressure);

    let record = read_system_pressure(context).unwrap();
    assert_eq!(record, pressure);
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn system_network_skips_loopback() {
    let runtime = TestRuntime::default();
    let context = runtime.context();

    let eth0 = SystemNetworkRecord {
        name: "eth0".to_string(),
        counters: InterfaceCounters {
            rx_bytes: 1000,
            tx_bytes: 500,
            rx_packets: 10,
            tx_packets: 3,
            rx_errors: 1,
            tx_errors: 2,
            rx_dropped: 3,
            tx_dropped: 4,
        },
        rates: None,
    };

    runtime.system().set_network(std::slice::from_ref(&eth0));

    let records = read_system_network(context).unwrap();
    assert_eq!(records, vec![eth0]);
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn process_collectors() {
    let runtime = TestRuntime::default();
    let context = runtime.context();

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

    // comm with spaces and parens must not break `stat` parsing
    let mut process = runtime.spawn("my daemon (v2)");
    process.set_cpu(&cpu);
    process.set_memory(&memory);
    process.set_io(Some(&io));

    let pid = process.pid();
    let start_time = process.key().start_time;
    let record = read_process_cpu(context, pid, start_time).unwrap();
    assert_eq!(record.counters, cpu);

    let record = read_process_memory(context, pid).unwrap();
    assert_eq!(record, memory);

    let record = read_process_io(context, pid).unwrap();
    assert_eq!(record.counters, io);
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn process_cpu_rejects_reused_pid() {
    let runtime = TestRuntime::default();
    let context = runtime.context();

    let old = runtime.spawn_with("old", |e| e.pid = 100).exit(Ok(0));
    let _new = runtime.spawn_with("new", |e| e.pid = 100);

    let result = read_process_cpu(context, 100, old.start_time);
    assert!(result.is_err());
}

////////////////////////////////////////////////////////////////////////////////
#[tokio::test]
async fn process_without_optional_values() {
    let runtime = TestRuntime::default();
    let context = runtime.context();

    let kernel_thread = runtime.spawn_with("kthreadd", |e| {
        e.kernel_thread = true;
        e.memory = MemoryRecord::default();
    });
    let process = runtime.spawn_with("restricted", |e| e.io = None);

    let memory = read_process_memory(context, kernel_thread.pid()).unwrap();
    assert_eq!(memory, MemoryRecord::default());
    assert!(read_process_io(context, process.pid()).is_err());
}
