//! Network activity collection.
//!
//! This module will provide functions called by `collector_worker` according to
//! the configured scope. System readings may include traffic counters per
//! interface. Per-process readings will require a source that can attribute
//! traffic to a registered target; interface totals will not be presented as
//! an individual process's traffic.
//!
//! Interfaces are ordered deterministically by name and mapped to
//! `SystemNetworkRecord` entries containing raw counters and optional rates.
//! Process-level network accounting remains deferred. Readings preserve
//! timestamps, counters, and units for preparation and encoding by `output_worker`.

use crate::output_model::{InterfaceCounters, SystemNetworkInterfaceIdentity, SystemNetworkRecord};
use anyhow::{Context, bail, ensure};
use neli::consts::nl::{NlmF, Nlmsg};
use neli::consts::rtnl::{Ifla, RtAddrFamily, Rtm};
use neli::consts::socket::NlFamily;
use neli::nl::{NlPayload, NlmsghdrBuilder};
use neli::rtnl::{Ifinfomsg, IfinfomsgBuilder};
use neli::socket::synchronous::NlSocketHandle;
use neli::utils::Groups;
use std::os::unix::fs::MetadataExt;

/// Reads interface identities and traffic counters from a routing netlink dump.
///
/// Loopback (`lo`) is excluded. Counters retain the semantics of `/proc/net/dev`.
pub fn read_system_network() -> anyhow::Result<Vec<SystemNetworkRecord>> {
    let network_namespace_inode = std::fs::metadata("/proc/thread-self/ns/net")
        .context("failed to identify network namespace")?
        .ino();

    collect_link_records(|| read_link_dump(network_namespace_inode))
}

fn collect_link_records(
    mut read_dump: impl FnMut() -> anyhow::Result<Option<Vec<SystemNetworkRecord>>>,
) -> anyhow::Result<Vec<SystemNetworkRecord>> {
    // A link change can interrupt a multipart dump. Retry with a fresh socket.
    for _ in 0..2 {
        if let Some(mut records) = read_dump()? {
            records.sort_by(|a, b| a.interface_identity.name.cmp(&b.interface_identity.name));
            return Ok(records);
        }
    }
    bail!("routing netlink link dump interrupted twice")
}

fn read_link_dump(
    network_namespace_inode: u64,
) -> anyhow::Result<Option<Vec<SystemNetworkRecord>>> {
    let socket = NlSocketHandle::connect(NlFamily::Route, None, Groups::empty())
        .context("failed to open routing netlink socket")?;
    let request = NlmsghdrBuilder::default()
        .nl_type(Rtm::Getlink)
        .nl_flags(NlmF::REQUEST | NlmF::DUMP)
        .nl_pid(socket.pid())
        .nl_payload(NlPayload::Payload(
            IfinfomsgBuilder::default()
                .ifi_family(RtAddrFamily::Unspecified)
                .build()?,
        ))
        .build()?;
    socket
        .send(&request)
        .context("failed to request routing netlink link dump")?;

    let mut records = Vec::new();
    loop {
        let (responses, _) = socket
            .recv::<Rtm, Ifinfomsg>()
            .context("failed to receive routing netlink link dump")?;
        for response in responses {
            let response = response.context("failed to decode routing netlink response")?;
            if response.nl_flags().contains(NlmF::DUMP_INTR) {
                return Ok(None);
            }
            match response.nl_payload() {
                NlPayload::Err(error) => bail!("routing netlink link dump failed: {error}"),
                NlPayload::DumpExtAck(error) if *error.error() != 0 => {
                    bail!("routing netlink link dump failed: {error}")
                }
                _ => {}
            }
            if u16::from(*response.nl_type()) == u16::from(Nlmsg::Done) {
                return Ok(Some(records));
            }
            if let Some(link) = response.get_payload()
                && let Some(record) = link_record(link, network_namespace_inode)?
            {
                records.push(record);
            }
        }
    }
}

fn link_record(
    link: &Ifinfomsg,
    network_namespace_inode: u64,
) -> anyhow::Result<Option<SystemNetworkRecord>> {
    let attrs = link.rtattrs().get_attr_handle();
    let name = attrs
        .get_attr_payload_as_with_len::<String>(Ifla::Ifname)
        .context("failed to read network interface name")?;
    if name == "lo" {
        return Ok(None);
    }

    let interface_index = u32::try_from(*link.ifi_index())?;
    ensure!(interface_index != 0, "invalid interface index for {name}");
    let stats = attrs
        .get_attribute(Ifla::Stats64)
        .with_context(|| format!("missing 64-bit network statistics for {name}"))?;
    let counters = link_counters(stats.rta_payload().as_ref())?;
    Ok(Some(SystemNetworkRecord {
        interface_identity: SystemNetworkInterfaceIdentity {
            network_namespace_inode,
            interface_index,
            name,
        },
        counters,
        rates: None,
    }))
}

fn link_counters(stats: &[u8]) -> anyhow::Result<InterfaceCounters> {
    // rtnl_link_stats64 is append-only. The final field we use is rx_missed_errors.
    let (fields, _) = stats.as_chunks::<8>();
    let [
        rx_packets,
        tx_packets,
        rx_bytes,
        tx_bytes,
        rx_errors,
        tx_errors,
        rx_dropped,
        tx_dropped,
        _,
        _,
        _,
        _,
        _,
        _,
        _,
        rx_missed_errors,
    ] = fields
        .first_chunk::<16>()
        .context("truncated 64-bit network statistics")?
        .map(u64::from_ne_bytes);

    Ok(InterfaceCounters {
        rx_bytes,
        tx_bytes,
        rx_packets,
        tx_packets,
        rx_errors,
        tx_errors,
        // /proc/net/dev folds missed receives into the drop counter.
        rx_dropped: rx_dropped.wrapping_add(rx_missed_errors),
        tx_dropped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use neli::rtnl::RtattrBuilder;
    use neli::types::{Buffer, RtBuffer};

    fn link(name: &str, index: i32, stats: Option<Vec<u8>>) -> Ifinfomsg {
        let mut attrs = RtBuffer::new();
        attrs.push(
            RtattrBuilder::default()
                .rta_type(Ifla::Ifname)
                .rta_payload(name)
                .build()
                .unwrap(),
        );
        if let Some(stats) = stats {
            attrs.push(
                RtattrBuilder::default()
                    .rta_type(Ifla::Stats64)
                    .rta_payload(Buffer::from(stats))
                    .build()
                    .unwrap(),
            );
        }
        IfinfomsgBuilder::default()
            .ifi_family(RtAddrFamily::Unspecified)
            .ifi_index(index)
            .rtattrs(attrs)
            .build()
            .unwrap()
    }

    #[test]
    fn read_system_network_returns_valid_records() {
        let records = read_system_network().unwrap();

        for record in records {
            assert_ne!(record.interface_identity.name, "lo");
            assert!(record.interface_identity.interface_index > 0);
            assert!(record.interface_identity.network_namespace_inode > 0);
            assert!(record.rates.is_none());
        }
    }

    #[test]
    fn link_record_reads_identity_and_procfs_compatible_counters() {
        let stats = (1u64..=17).flat_map(u64::to_ne_bytes).collect();
        let record = link_record(&link("eth0", 7, Some(stats)), 99)
            .unwrap()
            .unwrap();

        assert_eq!(
            record.interface_identity,
            SystemNetworkInterfaceIdentity {
                network_namespace_inode: 99,
                interface_index: 7,
                name: "eth0".into(),
            }
        );
        assert_eq!(
            record.counters,
            InterfaceCounters {
                rx_packets: 1,
                tx_packets: 2,
                rx_bytes: 3,
                tx_bytes: 4,
                rx_errors: 5,
                tx_errors: 6,
                rx_dropped: 7 + 16,
                tx_dropped: 8,
            }
        );
        assert!(record.rates.is_none());
    }

    #[test]
    fn link_record_skips_loopback_and_rejects_truncated_counters() {
        assert!(link_record(&link("lo", 1, None), 99).unwrap().is_none());
        assert!(link_record(&link("eth0", 7, Some(vec![0; 127])), 99).is_err());
    }

    #[test]
    fn complete_dump_returns_records_sorted_by_name() {
        let records = [("wlan0", 4), ("eth0", 7)]
            .into_iter()
            .map(|(name, index)| {
                link_record(&link(name, index, Some(vec![0; 128])), 99)
                    .unwrap()
                    .unwrap()
            })
            .collect();
        let mut dump = Some(records);

        let records =
            collect_link_records(|| Ok(Some(dump.take().expect("expected one dump")))).unwrap();
        let identities: Vec<_> = records
            .iter()
            .map(|record| {
                (
                    record.interface_identity.name.as_str(),
                    record.interface_identity.interface_index,
                )
            })
            .collect();
        assert_eq!(identities, [("eth0", 7), ("wlan0", 4)]);
    }

    #[test]
    fn interrupted_dump_retries_and_accepts_an_empty_snapshot() {
        let mut dumps = [None, Some(Vec::new())].into_iter();

        let records =
            collect_link_records(|| Ok(dumps.next().expect("expected two dumps"))).unwrap();

        assert!(records.is_empty());
        assert_eq!(dumps.len(), 0);
    }

    #[test]
    fn two_interrupted_dumps_return_an_error() {
        let mut attempts = 0;
        let error = collect_link_records(|| {
            attempts += 1;
            Ok(None)
        })
        .unwrap_err();

        assert_eq!(attempts, 2);
        assert_eq!(
            error.to_string(),
            "routing netlink link dump interrupted twice"
        );
    }

    #[test]
    fn dump_error_is_returned_without_retry() {
        let mut attempts = 0;
        let error = collect_link_records(|| {
            attempts += 1;
            bail!("failed to receive link dump")
        })
        .unwrap_err();

        assert_eq!(attempts, 1);
        assert_eq!(error.to_string(), "failed to receive link dump");
    }
}
