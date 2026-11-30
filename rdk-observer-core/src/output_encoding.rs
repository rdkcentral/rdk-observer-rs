//! Observation record encoding.
//!
//! [`proto`] contains the observation messages generated from the shared schema.
//! [`encode_process`] and [`encode_system`] map observations to generated messages
//! and serialize them using `prost`. They preserve identities, sampling timestamps,
//! thread entries, and the distinction between unavailable measurements and zero.
//! The delivery protocol defines record framing and batching.

use crate::output_model as model;
use prost::Message;

/// Protobuf messages generated from the `rdk.observer.v1` schema.
pub mod proto {
    include!(concat!(env!("OUT_DIR"), "/rdk.observer.v1.rs"));
}

/// Encodes one process observation as an unframed Protobuf message.
pub fn encode_process(record: model::ObservationRecord) -> Vec<u8> {
    process_message(record).encode_to_vec()
}

/// Encodes one system observation as an unframed Protobuf message.
pub fn encode_system(record: model::SystemRecord) -> Vec<u8> {
    system_message(record).encode_to_vec()
}

fn system_message(record: model::SystemRecord) -> proto::SystemRecord {
    use model::SystemResourceRecord;
    use proto::system_record::Resource;

    let resource = match record.resource {
        SystemResourceRecord::Cpu(record) => Resource::Cpu(system_cpu_message(record)),
        SystemResourceRecord::Memory(memory) => Resource::Memory(proto::SystemMemoryRecord {
            total_bytes: memory.total_bytes,
            available_bytes: memory.available_bytes,
        }),
        SystemResourceRecord::Storage(records) => Resource::Storage(proto::SystemStorageRecords {
            entries: records.into_iter().map(system_storage_message).collect(),
        }),
        SystemResourceRecord::Pressure(record) => {
            Resource::Pressure(system_pressure_message(record))
        }
        SystemResourceRecord::Network(records) => Resource::Network(proto::SystemNetworkRecords {
            entries: records.into_iter().map(system_network_message).collect(),
        }),
    };
    proto::SystemRecord {
        timestamp_unix_ns: record.timestamp_unix_ns,
        timestamp_monotonic_ns: record.timestamp_monotonic_ns,
        resource: Some(resource),
    }
}

fn system_cpu_message(record: model::SystemCpuRecord) -> proto::SystemCpuRecord {
    proto::SystemCpuRecord {
        clock_ticks_per_second: record.clock_ticks_per_second,
        counters: Some(proto::SystemCpuCounters {
            user_ticks: record.counters.user_ticks,
            nice_ticks: record.counters.nice_ticks,
            system_ticks: record.counters.system_ticks,
            idle_ticks: record.counters.idle_ticks,
            iowait_ticks: record.counters.iowait_ticks,
            irq_ticks: record.counters.irq_ticks,
            softirq_ticks: record.counters.softirq_ticks,
            steal_ticks: record.counters.steal_ticks,
            guest_ticks: record.counters.guest_ticks,
            guest_nice_ticks: record.counters.guest_nice_ticks,
        }),
        utilization: record.utilization.map(|value| proto::SystemCpuUtilization {
            interval_ns: value.interval_ns,
            percent: value.percent,
        }),
    }
}

fn system_storage_message(record: model::SystemStorageRecord) -> proto::SystemStorageRecord {
    proto::SystemStorageRecord {
        device_identity: Some(proto::SystemBlockDeviceIdentity {
            major: record.device_identity.major,
            minor: record.device_identity.minor,
            name: record.device_identity.name,
        }),
        counters: Some(proto::SystemStorageCounters {
            read_operations: record.counters.read_operations,
            write_operations: record.counters.write_operations,
            read_sectors: record.counters.read_sectors,
            write_sectors: record.counters.write_sectors,
        }),
        rates: record.rates.map(io_rates_message),
    }
}

fn system_network_message(record: model::SystemNetworkRecord) -> proto::SystemNetworkRecord {
    proto::SystemNetworkRecord {
        interface_identity: Some(proto::SystemNetworkInterfaceIdentity {
            network_namespace_inode: record.interface_identity.network_namespace_inode,
            interface_index: record.interface_identity.interface_index,
            name: record.interface_identity.name,
        }),
        counters: Some(proto::SystemNetworkCounters {
            rx_bytes: Some(record.counters.rx_bytes),
            tx_bytes: Some(record.counters.tx_bytes),
            rx_packets: Some(record.counters.rx_packets),
            tx_packets: Some(record.counters.tx_packets),
            rx_errors: Some(record.counters.rx_errors),
            tx_errors: Some(record.counters.tx_errors),
            rx_dropped: Some(record.counters.rx_dropped),
            tx_dropped: Some(record.counters.tx_dropped),
        }),
        rates: record.rates.map(|rates| proto::NetworkRates {
            interval_ns: rates.interval_ns,
            rx_bytes_per_second: rates.rx_bytes_per_second,
            tx_bytes_per_second: rates.tx_bytes_per_second,
        }),
    }
}

fn system_pressure_message(record: model::SystemPressureRecord) -> proto::SystemPressureRecord {
    proto::SystemPressureRecord {
        cpu: record.cpu.map(pressure_resource_message),
        memory: record.memory.map(pressure_resource_message),
        io: record.io.map(pressure_resource_message),
    }
}

fn pressure_resource_message(
    value: model::PressureResourceRecord,
) -> proto::SystemPressureResourceRecord {
    fn stall(value: model::PressureStallRecord) -> proto::SystemPressureStallRecord {
        proto::SystemPressureStallRecord {
            avg10_percent: value.avg10_percent,
            avg60_percent: value.avg60_percent,
            avg300_percent: value.avg300_percent,
            total_microseconds: value.total_microseconds,
        }
    }
    proto::SystemPressureResourceRecord {
        some: Some(stall(value.some)),
        full: Some(stall(value.full)),
    }
}

fn io_rates_message(rates: model::IoRates) -> proto::IoRates {
    proto::IoRates {
        interval_ns: rates.interval_ns,
        read_bytes_per_second: rates.read_bytes_per_second,
        write_bytes_per_second: rates.write_bytes_per_second,
    }
}

fn process_message(record: model::ObservationRecord) -> proto::ProcessRecord {
    use model::ResourceRecord;
    use proto::process_record::Resource;

    let resource = match record.resource {
        ResourceRecord::Memory(record) => Resource::Memory(memory_message(record)),
        ResourceRecord::Cpu(record) => Resource::Cpu(cpu_message(record)),
        ResourceRecord::Storage(record) => Resource::Storage(storage_message(record)),
        ResourceRecord::Threads(records) => Resource::Threads(proto::ThreadRecords {
            entries: records.into_iter().map(thread_message).collect(),
        }),
    };

    let identity = record.process_identity;
    proto::ProcessRecord {
        process_identity: Some(proto::ProcessIdentity {
            pid: identity.pid,
            start_time_ticks: identity.start_time_ticks,
            logical_label: identity.logical_label,
            security_label: identity
                .security_label
                .map(|label| proto::ProcessSecurityLabel {
                    module: label.module,
                    value: label.value,
                }),
        }),
        timestamp_unix_ns: record.timestamp_unix_ns,
        timestamp_monotonic_ns: record.timestamp_monotonic_ns,
        process_state: None,
        resource: Some(resource),
    }
}

fn memory_message(record: model::MemoryRecord) -> proto::MemoryRecord {
    proto::MemoryRecord {
        virtual_bytes: record.virtual_bytes,
        resident_bytes: record.resident_bytes,
        proportional_bytes: record.proportional_bytes,
        forensic: None,
    }
}

fn cpu_message(record: model::CpuRecord) -> proto::CpuRecord {
    proto::CpuRecord {
        clock_ticks_per_second: record.clock_ticks_per_second,
        counters: Some(proto::CpuCounters {
            user_ticks: record.counters.user_ticks,
            system_ticks: record.counters.system_ticks,
        }),
        utilization: record.utilization.map(|utilization| proto::CpuUtilization {
            interval_ns: utilization.interval_ns,
            percent: utilization.percent,
        }),
        forensic: None,
    }
}

fn storage_message(record: model::StorageRecord) -> proto::StorageRecord {
    proto::StorageRecord {
        counters: Some(proto::StorageCounters {
            read_bytes: record.counters.read_bytes,
            write_bytes: record.counters.write_bytes,
            read_syscalls: record.counters.read_syscalls,
            write_syscalls: record.counters.write_syscalls,
        }),
        rates: record.rates.map(io_rates_message),
    }
}

fn thread_message(record: model::ThreadRecord) -> proto::ThreadRecord {
    proto::ThreadRecord {
        identity: Some(proto::ThreadIdentity {
            tid: record.identity.tid,
            start_time_ticks: record.identity.start_time_ticks,
        }),
        name: record.name,
        state: record.state.map(|state| state.to_string()),
        priority: record.priority,
        nice: record.nice,
        last_cpu: record.last_cpu,
        voluntary_context_switches: record.voluntary_context_switches,
        nonvoluntary_context_switches: record.nonvoluntary_context_switches,
        cpu: record.cpu.map(cpu_message),
        storage: record.storage.map(storage_message),
        memory: None,
        network: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proto::system_record::Resource;

    fn round_trip(resource: model::SystemResourceRecord) -> Resource {
        let bytes = encode_system(model::SystemRecord {
            timestamp_unix_ns: 123,
            timestamp_monotonic_ns: 456,
            resource,
        });
        let decoded = proto::SystemRecord::decode(bytes.as_slice()).unwrap();
        assert_eq!(
            (decoded.timestamp_unix_ns, decoded.timestamp_monotonic_ns),
            (123, 456)
        );
        decoded.resource.unwrap()
    }

    #[test]
    fn system_cpu_and_memory_preserve_presence_and_values() {
        let Resource::Cpu(cpu) =
            round_trip(model::SystemResourceRecord::Cpu(model::SystemCpuRecord {
                clock_ticks_per_second: 100,
                counters: model::SystemCpuCounters {
                    user_ticks: Some(0),
                    system_ticks: Some(42),
                    ..Default::default()
                },
                utilization: Some(model::CpuUtilization {
                    interval_ns: 1000,
                    percent: 12.5,
                }),
            }))
        else {
            panic!("expected CPU")
        };
        let counters = cpu.counters.unwrap();
        assert_eq!(
            (
                counters.user_ticks,
                counters.system_ticks,
                counters.idle_ticks
            ),
            (Some(0), Some(42), None)
        );
        assert_eq!(cpu.clock_ticks_per_second, 100);
        let utilization = cpu.utilization.unwrap();
        assert_eq!((utilization.interval_ns, utilization.percent), (1000, 12.5));

        let Resource::Memory(memory) = round_trip(model::SystemResourceRecord::Memory(
            model::SystemMemoryRecord {
                total_bytes: Some(0),
                available_bytes: None,
            },
        )) else {
            panic!("expected memory")
        };
        assert_eq!(
            (memory.total_bytes, memory.available_bytes),
            (Some(0), None)
        );
    }

    #[test]
    fn system_storage_and_network_preserve_identity_counters_and_rates() {
        let Resource::Storage(storage) = round_trip(model::SystemResourceRecord::Storage(vec![
            model::SystemStorageRecord {
                device_identity: model::BlockDeviceIdentity {
                    major: 8,
                    minor: 1,
                    name: "sda1".into(),
                },
                counters: model::SystemStorageCounters {
                    read_operations: Some(0),
                    write_operations: None,
                    read_sectors: Some(12),
                    write_sectors: Some(13),
                },
                rates: Some(model::IoRates {
                    interval_ns: 10,
                    read_bytes_per_second: Some(0.0),
                    write_bytes_per_second: None,
                }),
            },
        ])) else {
            panic!("expected storage")
        };
        let entry = &storage.entries[0];
        let identity = entry.device_identity.as_ref().unwrap();
        assert_eq!(
            (identity.major, identity.minor, identity.name.as_str()),
            (8, 1, "sda1")
        );
        let counters = entry.counters.as_ref().unwrap();
        assert_eq!(
            (
                counters.read_operations,
                counters.write_operations,
                counters.read_sectors,
                counters.write_sectors
            ),
            (Some(0), None, Some(12), Some(13))
        );
        let rates = entry.rates.as_ref().unwrap();
        assert_eq!(
            (
                rates.interval_ns,
                rates.read_bytes_per_second,
                rates.write_bytes_per_second
            ),
            (10, Some(0.0), None)
        );

        let Resource::Network(network) = round_trip(model::SystemResourceRecord::Network(vec![
            model::SystemNetworkRecord {
                interface_identity: model::SystemNetworkInterfaceIdentity {
                    name: "eth0".into(),
                    interface_index: 7,
                    network_namespace_inode: 99,
                },
                counters: model::InterfaceCounters {
                    rx_bytes: 0,
                    tx_bytes: 12,
                    ..Default::default()
                },
                rates: Some(model::NetworkRates {
                    interval_ns: 20,
                    rx_bytes_per_second: Some(0.0),
                    tx_bytes_per_second: None,
                }),
            },
        ])) else {
            panic!("expected network")
        };
        let entry = &network.entries[0];
        let identity = entry.interface_identity.as_ref().unwrap();
        assert_eq!(
            (
                identity.name.as_str(),
                identity.interface_index,
                identity.network_namespace_inode
            ),
            ("eth0", 7, 99)
        );
        let counters = entry.counters.as_ref().unwrap();
        assert_eq!(
            (counters.rx_bytes, counters.tx_bytes, counters.rx_packets),
            (Some(0), Some(12), Some(0))
        );
        let rates = entry.rates.as_ref().unwrap();
        assert_eq!(
            (
                rates.interval_ns,
                rates.rx_bytes_per_second,
                rates.tx_bytes_per_second
            ),
            (20, Some(0.0), None)
        );
    }

    #[test]
    fn system_pressure_and_empty_collections_keep_resource_type() {
        let stall = model::PressureStallRecord {
            avg10_percent: 1.0,
            avg60_percent: 2.0,
            avg300_percent: 3.0,
            total_microseconds: 4,
        };
        let Resource::Pressure(pressure) = round_trip(model::SystemResourceRecord::Pressure(
            model::SystemPressureRecord {
                cpu: Some(model::PressureResourceRecord {
                    some: stall.clone(),
                    full: stall,
                }),
                memory: None,
                io: None,
            },
        )) else {
            panic!("expected pressure")
        };
        let cpu = pressure.cpu.unwrap();
        let some = cpu.some.unwrap();
        assert_eq!(
            (
                some.avg10_percent,
                some.avg60_percent,
                some.avg300_percent,
                some.total_microseconds
            ),
            (1.0, 2.0, 3.0, 4)
        );
        assert_eq!(cpu.full.unwrap().total_microseconds, 4);
        assert!(pressure.memory.is_none());
        assert!(
            matches!(round_trip(model::SystemResourceRecord::Storage(vec![])), Resource::Storage(v) if v.entries.is_empty())
        );
        assert!(
            matches!(round_trip(model::SystemResourceRecord::Network(vec![])), Resource::Network(v) if v.entries.is_empty())
        );
    }
}
