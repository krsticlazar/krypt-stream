//! Reads Windows IPv4 addresses and default routes to order the pairing candidates.

use std::collections::{BTreeMap, HashSet};
use std::io;
use std::net::Ipv4Addr;
use std::ptr;

use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA, ERROR_NOT_FOUND};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
    GetAdaptersAddresses, GetIfEntry2, GetIpForwardTable2, IF_TYPE_IEEE80211, IF_TYPE_PPP,
    IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2,
    MIB_IPFORWARD_ROW2, MIB_IPFORWARD_TABLE2,
};
use windows_sys::Win32::NetworkManagement::Ndis::{IfOperStatusUp, TUNNEL_TYPE_NONE};
use windows_sys::Win32::Networking::WinSock::{
    AF_INET, IpDadStateDeprecated, IpDadStatePreferred, SOCKADDR_IN,
};

use crate::protocol::pairing::is_pairing_address;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum AdapterKind {
    Hardware,
    VirtualWifi,
}

struct Candidate {
    address: Ipv4Addr,
    kind: AdapterKind,
    metric: Option<u64>,
}

pub fn pairing_addresses() -> io::Result<Vec<Ipv4Addr>> {
    let mut bytes = 15 * 1024;
    let mut buffer;
    let adapters = loop {
        // Allocate with adapter alignment. Windows writes the records and their
        // linked address lists into this buffer.
        buffer = vec![
            IP_ADAPTER_ADDRESSES_LH::default();
            (bytes as usize).div_ceil(size_of::<IP_ADAPTER_ADDRESSES_LH>())
        ];
        let first = buffer.as_mut_ptr();
        let status = unsafe {
            GetAdaptersAddresses(
                AF_INET.into(),
                GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER,
                ptr::null(),
                first,
                &mut bytes,
            )
        };
        match status {
            0 => break first,
            ERROR_BUFFER_OVERFLOW => continue,
            ERROR_NO_DATA => return Ok(Vec::new()),
            error => return Err(io::Error::from_raw_os_error(error as i32)),
        }
    };

    let routes = default_route_metrics()?;
    let mut candidates = Vec::new();
    let mut next = adapters;
    // The successful call populated the lists, and buffer stays alive during traversal.
    while let Some(adapter) = unsafe { next.as_ref() } {
        next = adapter.Next;
        let Some(kind) = pairing_adapter(adapter)? else {
            continue;
        };
        let index = unsafe { adapter.Anonymous1.Anonymous.IfIndex };
        let metric = routes
            .get(&index)
            .map(|&route| u64::from(route) + u64::from(adapter.Ipv4Metric));
        let mut next_address = adapter.FirstUnicastAddress;
        while let Some(unicast) = unsafe { next_address.as_ref() } {
            next_address = unicast.Next;
            let socket = unicast.Address;
            if ![IpDadStatePreferred, IpDadStateDeprecated].contains(&unicast.DadState)
                || socket.iSockaddrLength < size_of::<SOCKADDR_IN>() as i32
            {
                continue;
            }
            if let Some(address) = unsafe { socket.lpSockaddr.cast::<SOCKADDR_IN>().as_ref() }
                && address.sin_family == AF_INET
            {
                // IPv4 octets are already in network byte order in memory.
                let ip = Ipv4Addr::from(unsafe { address.sin_addr.S_un.S_addr }.to_ne_bytes());
                if is_pairing_address(ip) {
                    candidates.push(Candidate {
                        address: ip,
                        kind,
                        metric,
                    });
                }
            }
        }
    }
    Ok(order_candidates(candidates))
}

fn pairing_adapter(adapter: &IP_ADAPTER_ADDRESSES_LH) -> io::Result<Option<AdapterKind>> {
    if adapter.OperStatus != IfOperStatusUp {
        return Ok(None);
    }
    let mut row = MIB_IF_ROW2 {
        InterfaceLuid: adapter.Luid,
        ..Default::default()
    };
    let status = unsafe { GetIfEntry2(&mut row) };
    if status == ERROR_NOT_FOUND {
        // The interface can disappear between the two Windows API calls.
        return Ok(None);
    }
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    Ok(eligible_adapter(&row))
}

fn eligible_adapter(row: &MIB_IF_ROW2) -> Option<AdapterKind> {
    if row.OperStatus != IfOperStatusUp
        || row.TunnelType != TUNNEL_TYPE_NONE
        || [IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, IF_TYPE_PPP].contains(&row.Type)
    {
        return None;
    }

    // HardwareInterface is bit 0 of the Windows interface flags.
    if row.InterfaceAndOperStatusFlags._bitfield & 1 != 0 {
        Some(AdapterKind::Hardware)
    } else if row.Type == IF_TYPE_IEEE80211 {
        // Windows Mobile Hotspot uses a Wi-Fi Direct virtual adapter.
        Some(AdapterKind::VirtualWifi)
    } else {
        None
    }
}

fn default_route_metrics() -> io::Result<BTreeMap<u32, u32>> {
    let mut table: *mut MIB_IPFORWARD_TABLE2 = ptr::null_mut();
    let status = unsafe { GetIpForwardTable2(AF_INET, &mut table) };
    if status == ERROR_NOT_FOUND {
        return Ok(BTreeMap::new());
    }
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }

    let mut metrics = BTreeMap::<u32, u32>::new();
    // Windows allocates NumEntries rows in the trailing array on success.
    unsafe {
        let first = (&raw const (*table).Table).cast::<MIB_IPFORWARD_ROW2>();
        for index in 0..(*table).NumEntries as usize {
            let row = &*first.add(index);
            if row.DestinationPrefix.PrefixLength == 0 {
                metrics
                    .entry(row.InterfaceIndex)
                    .and_modify(|metric| *metric = (*metric).min(row.Metric))
                    .or_insert(row.Metric);
            }
        }
        FreeMibTable(table.cast());
    }
    Ok(metrics)
}

fn order_candidates(mut candidates: Vec<Candidate>) -> Vec<Ipv4Addr> {
    let preferred = candidates
        .iter()
        .filter(|candidate| candidate.kind == AdapterKind::Hardware)
        .filter_map(|candidate| candidate.metric.map(|metric| (metric, candidate.address)))
        .min()
        .map(|(_, address)| address);
    candidates.sort_unstable_by_key(|candidate| {
        (
            candidate.kind,
            Some(candidate.address) != preferred,
            candidate.address,
        )
    });
    let mut seen = HashSet::new();
    candidates
        .into_iter()
        .map(|candidate| candidate.address)
        .filter(|&address| seen.insert(address))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        IF_TYPE_ETHERNET_CSMACD, IF_TYPE_PROP_VIRTUAL,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::{IfOperStatusDown, TUNNEL_TYPE_DIRECT};

    #[test]
    fn accepts_hardware_and_virtual_wifi_on_active_lan_interfaces() {
        let mut row = MIB_IF_ROW2 {
            Type: IF_TYPE_IEEE80211,
            OperStatus: IfOperStatusUp,
            TunnelType: TUNNEL_TYPE_NONE,
            ..Default::default()
        };
        assert_eq!(eligible_adapter(&row), Some(AdapterKind::VirtualWifi));

        row.OperStatus = IfOperStatusDown;
        assert_eq!(eligible_adapter(&row), None);
        row.OperStatus = IfOperStatusUp;
        row.TunnelType = TUNNEL_TYPE_DIRECT;
        assert_eq!(eligible_adapter(&row), None);
        row.TunnelType = TUNNEL_TYPE_NONE;

        for interface_type in [IF_TYPE_ETHERNET_CSMACD, IF_TYPE_PROP_VIRTUAL] {
            row.Type = interface_type;
            assert_eq!(eligible_adapter(&row), None);
        }
        row.InterfaceAndOperStatusFlags._bitfield = 1;
        row.Type = IF_TYPE_ETHERNET_CSMACD;
        assert_eq!(eligible_adapter(&row), Some(AdapterKind::Hardware));
        row.Type = IF_TYPE_IEEE80211;
        assert_eq!(eligible_adapter(&row), Some(AdapterKind::Hardware));
        for interface_type in [IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, IF_TYPE_PPP] {
            row.Type = interface_type;
            assert_eq!(eligible_adapter(&row), None);
        }
    }

    #[test]
    fn orders_virtual_wifi_after_hardware_and_preserves_default_route_preference() {
        let a = Ipv4Addr::new(10, 0, 0, 2);
        let b = Ipv4Addr::new(10, 0, 0, 10);
        let c = Ipv4Addr::new(192, 168, 0, 5);
        let d = Ipv4Addr::new(192, 168, 0, 10);
        let hotspot = Ipv4Addr::new(10, 0, 0, 1);
        let hardware = |address, metric| Candidate {
            address,
            kind: AdapterKind::Hardware,
            metric,
        };
        let virtual_wifi = |address, metric| Candidate {
            address,
            kind: AdapterKind::VirtualWifi,
            metric,
        };
        assert_eq!(
            order_candidates(vec![
                hardware(d, Some(10)),
                hardware(b, Some(20)),
                hardware(c, Some(10)),
                hardware(a, None),
                virtual_wifi(a, None),
                virtual_wifi(hotspot, Some(1)),
            ]),
            [c, a, b, d, hotspot]
        );
        assert_eq!(
            order_candidates(vec![hardware(b, None), hardware(a, None)]),
            [a, b]
        );
        assert_eq!(
            order_candidates(vec![virtual_wifi(hotspot, None)]),
            [hotspot]
        );
    }
}
