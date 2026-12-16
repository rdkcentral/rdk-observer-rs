//! Observation record encoding.
//!
//! [`proto`] contains the observation messages generated from the shared schema.
//! [`encode_process`], [`encode_forensic_process`], and [`encode_system`] map
//! observations to generated messages and serialize them using `prost`. They
//! preserve identities, sampling timestamps, thread entries, and the distinction
//! between unavailable measurements and zero.
//! All encoders emit an `ObservationRecord` containing a system, process, or forensic record.
//! The delivery protocol defines record framing and batching.

use crate::output_model as model;
use prost::Message;

/// Protobuf messages generated from the `rdk.observer.v1` schema.
pub mod proto {
    include!(concat!(env!("OUT_DIR"), "/rdk.observer.v1.rs"));
}

/// Encodes any collected observation in an unframed Protobuf `ObservationRecord`.
pub fn encode(record: model::ObservationRecord) -> Vec<u8> {
    match record {
        model::ObservationRecord::System(record) => encode_system(record),
        model::ObservationRecord::Process(record) => encode_process(record),
        model::ObservationRecord::Forensic(record) => encode_forensic_process(record),
    }
}

/// Encodes one process observation in an unframed Protobuf `ObservationRecord`.
pub fn encode_process(record: model::ProcessRecord) -> Vec<u8> {
    encode_record(proto::observation_record::Record::Process(process_message(
        record,
    )))
}

/// Encodes one forensic process observation in an unframed Protobuf `ObservationRecord`.
pub fn encode_forensic_process(record: model::ForensicObservationRecord) -> Vec<u8> {
    use model::ForensicResourceRecord;
    use proto::process_record::Resource;

    let resource = match record.resource {
        ForensicResourceRecord::Cpu(cpu) => Resource::Cpu(forensic_cpu_message(cpu)),
        ForensicResourceRecord::Memory(memory) => Resource::Memory(proto::MemoryRecord {
            forensic: Some(forensic_memory_message(memory)),
            ..Default::default()
        }),
        ForensicResourceRecord::Network(network) => {
            Resource::Network(forensic_network_message(network))
        }
        ForensicResourceRecord::Threads(threads) => Resource::Threads(proto::ThreadRecords {
            entries: threads.into_iter().map(forensic_thread_message).collect(),
        }),
    };

    encode_record(proto::observation_record::Record::Forensic(
        process_envelope(
            record.process_identity,
            record.timestamp_unix_ns,
            record.timestamp_monotonic_ns,
            resource,
        ),
    ))
}

/// Encodes one system observation in an unframed Protobuf `ObservationRecord`.
pub fn encode_system(record: model::SystemRecord) -> Vec<u8> {
    encode_record(proto::observation_record::Record::System(system_message(
        record,
    )))
}

fn encode_record(record: proto::observation_record::Record) -> Vec<u8> {
    proto::ObservationRecord {
        record: Some(record),
    }
    .encode_to_vec()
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

fn process_message(record: model::ProcessRecord) -> proto::ProcessRecord {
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

    process_envelope(
        record.process_identity,
        record.timestamp_unix_ns,
        record.timestamp_monotonic_ns,
        resource,
    )
}

fn process_envelope(
    identity: model::ProcessIdentity,
    timestamp_unix_ns: u64,
    timestamp_monotonic_ns: u64,
    resource: proto::process_record::Resource,
) -> proto::ProcessRecord {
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
        timestamp_unix_ns,
        timestamp_monotonic_ns,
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

fn forensic_cpu_message(record: model::ForensicCpuRecord) -> proto::CpuRecord {
    proto::CpuRecord {
        forensic: Some(proto::ForensicCpuRecord {
            runtime_ns: record.runtime_ns,
            utilization: record
                .utilization
                .map(|value| proto::ForensicCpuUtilization {
                    interval_ns: value.interval_ns,
                    percent: value.percent,
                }),
        }),
        ..Default::default()
    }
}

fn forensic_memory_message(record: model::ForensicMemoryRecord) -> proto::ForensicMemoryRecord {
    proto::ForensicMemoryRecord {
        minor_page_faults: record.minor_page_faults,
        major_page_faults: record.major_page_faults,
    }
}

fn forensic_network_message(record: model::ForensicNetworkRecord) -> proto::NetworkRecord {
    proto::NetworkRecord {
        forensic: Some(proto::ForensicNetworkRecord {
            tcp: record.tcp.map(|value| proto::ForensicTcpCounters {
                rx_bytes: value.rx_bytes,
                tx_bytes: value.tx_bytes,
                rx_messages: value.rx_messages,
                tx_messages: value.tx_messages,
            }),
            udp: record.udp.map(|value| proto::ForensicUdpCounters {
                rx_bytes: value.rx_bytes,
                tx_bytes: value.tx_bytes,
                rx_messages: value.rx_messages,
                tx_messages: value.tx_messages,
            }),
            rates: record.rates.map(|rates| proto::ForensicNetworkRates {
                interval_ns: rates.interval_ns,
                rx_bytes_per_second: rates.rx_bytes_per_second,
                tx_bytes_per_second: rates.tx_bytes_per_second,
            }),
        }),
        ..Default::default()
    }
}

fn forensic_thread_message(record: model::ForensicThreadRecord) -> proto::ThreadRecord {
    proto::ThreadRecord {
        identity: Some(proto::ThreadIdentity {
            tid: record.identity.tid,
            start_time_ticks: record.identity.start_time_ticks,
        }),
        cpu: record.cpu.map(forensic_cpu_message),
        memory: record.memory.map(forensic_memory_message),
        network: record.network.map(forensic_network_message),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proto::system_record::Resource;

    #[test]
    fn process_observation_preserves_identity_timestamps_and_measurements() {
        let record = model::ProcessRecord {
            process_identity: model::ProcessIdentity {
                pid: 42,
                start_time_ticks: 100,
                logical_label: Some("target".into()),
                security_label: None,
            },
            timestamp_unix_ns: 123,
            timestamp_monotonic_ns: 456,
            resource: model::ResourceRecord::Memory(model::MemoryRecord {
                virtual_bytes: None,
                resident_bytes: Some(0),
                proportional_bytes: Some(64),
            }),
        };
        let expected = process_message(record.clone());
        let bytes = encode(model::ObservationRecord::Process(record));
        let decoded = proto::ObservationRecord::decode(bytes.as_slice()).unwrap();
        let Some(proto::observation_record::Record::Process(decoded)) = decoded.record else {
            panic!("expected process observation");
        };
        assert_eq!(decoded, expected);
        let memory = match decoded.resource.unwrap() {
            proto::process_record::Resource::Memory(memory) => memory,
            _ => panic!("expected memory"),
        };
        assert_eq!(memory.resident_bytes, Some(0));
        assert_eq!(memory.virtual_bytes, None);
    }

    fn round_trip(resource: model::SystemResourceRecord) -> Resource {
        let bytes = encode(model::ObservationRecord::System(model::SystemRecord {
            timestamp_unix_ns: 123,
            timestamp_monotonic_ns: 456,
            resource,
        }));
        let decoded = proto::ObservationRecord::decode(bytes.as_slice()).unwrap();
        let Some(proto::observation_record::Record::System(decoded)) = decoded.record else {
            panic!("expected system observation");
        };
        assert_eq!(
            (decoded.timestamp_unix_ns, decoded.timestamp_monotonic_ns),
            (123, 456)
        );
        decoded.resource.unwrap()
    }

    fn forensic_round_trip(
        resource: model::ForensicResourceRecord,
    ) -> proto::process_record::Resource {
        let bytes = encode(model::ObservationRecord::Forensic(
            model::ForensicObservationRecord {
                process_identity: model::ProcessIdentity {
                    pid: 42,
                    start_time_ticks: 100,
                    logical_label: None,
                    security_label: None,
                },
                timestamp_unix_ns: 123,
                timestamp_monotonic_ns: 456,
                resource,
            },
        ));
        let decoded = proto::ObservationRecord::decode(bytes.as_slice()).unwrap();
        let Some(proto::observation_record::Record::Forensic(decoded)) = decoded.record else {
            panic!("expected forensic observation");
        };
        let identity = decoded.process_identity.unwrap();
        assert_eq!((identity.pid, identity.start_time_ticks), (42, 100));
        assert_eq!(
            (decoded.timestamp_unix_ns, decoded.timestamp_monotonic_ns),
            (123, 456)
        );
        decoded.resource.unwrap()
    }

    #[test]
    fn forensic_process_cpu_and_memory_preserve_capture_values() {
        use proto::process_record::Resource;

        let Resource::Cpu(cpu) = forensic_round_trip(model::ForensicResourceRecord::Cpu(
            model::ForensicCpuRecord {
                runtime_ns: Some(20),
                utilization: Some(model::CpuUtilization {
                    interval_ns: 100,
                    percent: 20.0,
                }),
            },
        )) else {
            panic!("expected CPU");
        };
        assert!(cpu.counters.is_none());
        let forensic = cpu.forensic.unwrap();
        assert_eq!(forensic.runtime_ns, Some(20));
        let utilization = forensic.utilization.unwrap();
        assert_eq!((utilization.interval_ns, utilization.percent), (100, 20.0));

        let Resource::Memory(memory) = forensic_round_trip(model::ForensicResourceRecord::Memory(
            model::ForensicMemoryRecord {
                minor_page_faults: Some(0),
                major_page_faults: None,
            },
        )) else {
            panic!("expected memory");
        };
        assert!(memory.resident_bytes.is_none());
        let forensic = memory.forensic.unwrap();
        assert_eq!(
            (forensic.minor_page_faults, forensic.major_page_faults),
            (Some(0), None)
        );
    }

    #[test]
    fn forensic_process_network_preserves_socket_counters_and_rates() {
        let proto::process_record::Resource::Network(network) = forensic_round_trip(
            model::ForensicResourceRecord::Network(model::ForensicNetworkRecord {
                tcp: Some(model::ForensicSocketCounters {
                    rx_bytes: Some(72),
                    rx_messages: Some(1),
                    ..Default::default()
                }),
                udp: Some(model::ForensicSocketCounters {
                    tx_bytes: Some(0),
                    tx_messages: Some(1),
                    ..Default::default()
                }),
                rates: Some(model::NetworkRates {
                    interval_ns: 200,
                    rx_bytes_per_second: None,
                    tx_bytes_per_second: Some(0.0),
                }),
            }),
        ) else {
            panic!("expected network");
        };
        assert!(network.counters.is_none());
        let forensic = network.forensic.unwrap();
        let tcp = forensic.tcp.unwrap();
        let udp = forensic.udp.unwrap();
        let rates = forensic.rates.unwrap();
        assert_eq!((tcp.rx_bytes, tcp.rx_messages), (Some(72), Some(1)));
        assert_eq!((udp.tx_bytes, udp.tx_messages), (Some(0), Some(1)));
        assert_eq!(
            (
                rates.interval_ns,
                rates.rx_bytes_per_second,
                rates.tx_bytes_per_second
            ),
            (200, None, Some(0.0))
        );
    }

    #[test]
    fn forensic_thread_measurements_preserve_thread_identity() {
        let proto::process_record::Resource::Threads(threads) =
            forensic_round_trip(model::ForensicResourceRecord::Threads(vec![
                model::ForensicThreadRecord {
                    identity: model::ThreadIdentity {
                        tid: 43,
                        start_time_ticks: 110,
                    },
                    cpu: Some(model::ForensicCpuRecord {
                        runtime_ns: Some(0),
                        utilization: None,
                    }),
                    memory: Some(model::ForensicMemoryRecord {
                        minor_page_faults: None,
                        major_page_faults: Some(2),
                    }),
                    network: Some(model::ForensicNetworkRecord {
                        tcp: None,
                        udp: Some(model::ForensicSocketCounters {
                            rx_messages: Some(5),
                            ..Default::default()
                        }),
                        rates: None,
                    }),
                },
            ]))
        else {
            panic!("expected threads");
        };
        let thread = &threads.entries[0];
        let identity = thread.identity.as_ref().unwrap();
        assert_eq!((identity.tid, identity.start_time_ticks), (43, 110));
        let cpu = thread.cpu.as_ref().unwrap().forensic.as_ref().unwrap();
        assert_eq!(cpu.runtime_ns, Some(0));
        assert_eq!(thread.memory.as_ref().unwrap().major_page_faults, Some(2));
        let network = thread.network.as_ref().unwrap().forensic.as_ref().unwrap();
        assert!(network.tcp.is_none());
        assert_eq!(network.udp.as_ref().unwrap().rx_messages, Some(5));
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
