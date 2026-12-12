//! Reads Windows IPv4 addresses and default routes to order the pairing candidates.

use std::collections::BTreeMap;
use std::io;
use std::net::Ipv4Addr;
use std::ptr;

use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA, ERROR_NOT_FOUND};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
    GetAdaptersAddresses, GetIfEntry2, GetIpForwardTable2, IF_TYPE_PPP, IF_TYPE_SOFTWARE_LOOPBACK,
    IF_TYPE_TUNNEL, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2, MIB_IPFORWARD_ROW2, MIB_IPFORWARD_TABLE2,
};
use windows_sys::Win32::NetworkManagement::Ndis::{IfOperStatusUp, TUNNEL_TYPE_NONE};
use windows_sys::Win32::Networking::WinSock::{
    AF_INET, IpDadStateDeprecated, IpDadStatePreferred, SOCKADDR_IN,
};

use crate::protocol::pairing::is_pairing_address;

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
        if !eligible_adapter(adapter)? {
            continue;
        }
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
                    candidates.push((ip, metric));
                }
            }
        }
    }
    Ok(order_candidates(candidates))
}

fn eligible_adapter(adapter: &IP_ADAPTER_ADDRESSES_LH) -> io::Result<bool> {
    if adapter.OperStatus != IfOperStatusUp
        || adapter.TunnelType != TUNNEL_TYPE_NONE
        || [IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, IF_TYPE_PPP].contains(&adapter.IfType)
    {
        return Ok(false);
    }
    let mut row = MIB_IF_ROW2 {
        InterfaceLuid: adapter.Luid,
        ..Default::default()
    };
    let status = unsafe { GetIfEntry2(&mut row) };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    // HardwareInterface is bit 0 of the Windows interface flags.
    Ok(row.InterfaceAndOperStatusFlags._bitfield & 1 != 0)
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

fn order_candidates(candidates: Vec<(Ipv4Addr, Option<u64>)>) -> Vec<Ipv4Addr> {
    let preferred = candidates
        .iter()
        .filter_map(|&(address, metric)| metric.map(|metric| (metric, address)))
        .min()
        .map(|(_, address)| address);
    let mut addresses: Vec<_> = candidates.into_iter().map(|(address, _)| address).collect();
    addresses.sort_unstable();
    addresses.dedup();
    if let Some(preferred) = preferred {
        let index = addresses.binary_search(&preferred).unwrap();
        addresses[..=index].rotate_right(1);
    }
    addresses
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_lowest_metric_and_address_then_sorts_remaining_addresses() {
        let a = Ipv4Addr::new(10, 0, 0, 2);
        let b = Ipv4Addr::new(10, 0, 0, 10);
        let c = Ipv4Addr::new(192, 168, 0, 5);
        let d = Ipv4Addr::new(192, 168, 0, 10);
        assert_eq!(
            order_candidates(vec![
                (d, Some(10)),
                (b, Some(20)),
                (c, Some(10)),
                (a, None),
                (c, None)
            ]),
            [c, a, b, d]
        );
        assert_eq!(order_candidates(vec![(b, None), (a, None)]), [a, b]);
    }
}
