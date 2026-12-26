//! What a person types as an address, and which addresses count as the own network.
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};

/// Where a host listens unless its owner chose another port. Unassigned at IANA (2026-12-22).
pub const PORT: u16 = 47820;

/// Reads an address as a person types it: a number or a name, with or without a port.
pub fn parse(text: &str) -> Option<(String, u16)> {
    let text = text.trim();
    let port = |text: &str| text.parse::<u16>().ok().filter(|port| *port != 0);
    let (host, port) = if let Some(rest) = text.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        host.parse::<std::net::Ipv6Addr>().ok()?;
        (host, if after.is_empty() { PORT } else { port(after.strip_prefix(':')?)? })
    } else if text.parse::<std::net::Ipv6Addr>().is_ok() {
        (text, PORT)
    } else if let Some((host, after)) = text.split_once(':') {
        (host, port(after)?)
    } else {
        (text, PORT)
    };
    let fine = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ':');
    (!host.is_empty() && host.chars().all(fine)).then(|| (host.to_lowercase(), port))
}

/// An IPv4 address inside an IPv6 one is that IPv4 address.
pub fn plain(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    }
}

fn shared_range(ip: Ipv4Addr) -> bool {
    ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64
}

/// Whether an address is on the person's own network. 100.64.0.0/10 is what Tailscale gives,
/// and also what internet providers use between their customers, so it counts only over a VPN.
pub fn own_network(ip: IpAddr, over_vpn: bool) -> bool {
    match plain(ip) {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local() || (over_vpn && shared_range(v4)),
        IpAddr::V6(v6) => v6.is_loopback() || v6.segments()[0] & 0xfe00 == 0xfc00 || v6.segments()[0] & 0xffc0 == 0xfe80,
    }
}

/// Whether an interface with this name is a VPN's.
pub fn vpn_interface(name: &str) -> bool {
    let name = name.to_lowercase();
    ["utun", "tun", "wg", "tailscale", "wireguard"].iter().any(|start| name.starts_with(start))
}

/// Whether this address of this computer belongs to a VPN's interface.
pub fn is_vpn_address(local: IpAddr) -> bool {
    let local = plain(local);
    if_addrs::get_if_addrs().unwrap_or_default().iter().any(|i| i.ip() == local && vpn_interface(&i.name))
}

/// Whether this computer would reach `ip` through a VPN. Nothing is sent to find out.
pub fn reached_over_vpn(ip: IpAddr) -> bool {
    let any: SocketAddr = if ip.is_ipv4() { ([0, 0, 0, 0], 0).into() } else { ([0u16; 8], 0).into() };
    UdpSocket::bind(any).and_then(|s| s.connect((ip, PORT)).and_then(|()| s.local_addr())).is_ok_and(|local| is_vpn_address(local.ip()))
}

/// Whether a saved address is a number in a network this computer is in now. Only then does another
/// one there take its place: a name, or an address of a VPN or another network, is still good.
pub fn neighbour(typed: &str) -> bool {
    let own = if_addrs::get_if_addrs().unwrap_or_default();
    let nets = own.iter().filter(|i| !i.is_loopback() && !vpn_interface(&i.name)).filter_map(|i| match &i.addr {
        if_addrs::IfAddr::V4(v4) => Some((v4.ip, v4.netmask)),
        if_addrs::IfAddr::V6(_) => None,
    });
    in_one_of(typed, nets)
}

fn in_one_of(typed: &str, mut nets: impl Iterator<Item = (Ipv4Addr, Ipv4Addr)>) -> bool {
    let Some(ip) = parse(typed).and_then(|(host, _)| host.parse::<Ipv4Addr>().ok()) else { return false };
    nets.any(|(own, mask)| u32::from(mask) != 0 && u32::from(own) & u32::from(mask) == u32::from(ip) & u32::from(mask))
}

/// Of the addresses a name has, those that may be used.
pub fn usable(found: &[IpAddr], over_vpn: impl Fn(IpAddr) -> bool) -> Vec<IpAddr> {
    found.iter().copied().filter(|ip| own_network(*ip, false) || own_network(*ip, over_vpn(*ip))).collect()
}

/// The address this computer has on the network its other traffic goes through. The address
/// asked about is one of those kept for examples, and nothing is sent to it.
fn usual() -> Option<IpAddr> {
    let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket.connect(("192.0.2.1", 9)).ok()?;
    Some(socket.local_addr().ok()?.ip())
}

/// Where there are short addresses, the long ones are only noise to a person.
fn worth_telling(all: Vec<IpAddr>) -> Vec<IpAddr> {
    let short: Vec<IpAddr> = all.iter().copied().filter(IpAddr::is_ipv4).collect();
    if short.is_empty() { all } else { short }
}

/// This computer's addresses worth telling a person: where another one can reach it.
pub fn here() -> Vec<IpAddr> {
    let mut all: Vec<IpAddr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .iter()
        .filter(|i| !i.is_loopback() && !i.is_link_local() && own_network(i.ip(), vpn_interface(&i.name)))
        .map(|i| i.ip())
        .collect();
    // First the one this computer uses to reach others: not one of a virtual network inside it.
    // Then the short ones: that is what a person types.
    let usual = usual();
    all.sort_by_key(|ip| (Some(*ip) != usual, ip.is_ipv6()));
    all.dedup();
    worth_telling(all)
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn an_address_is_read_with_and_without_a_port() {
        let read = |text: &str| parse(text);
        let some = |host: &str, port: u16| Some((host.to_owned(), port));
        assert_eq!(read(" 192.168.1.20 "), some("192.168.1.20", PORT));
        assert_eq!(read("192.168.1.20:5000"), some("192.168.1.20", 5000));
        assert_eq!(read("office-pc.local"), some("office-pc.local", PORT));
        assert_eq!(read("Office-PC:5000"), some("office-pc", 5000));
        assert_eq!(read("[fd00::1]:5000"), some("fd00::1", 5000));
        assert_eq!(read("[fd00::1]"), some("fd00::1", PORT));
        assert_eq!(read("fd00::1"), some("fd00::1", PORT));
        for bad in [
            "",
            "  ",
            "192.168.1.20:",
            "192.168.1.20:0",
            "192.168.1.20:70000",
            "a b",
            "http://192.168.1.20",
            "pc/one",
            "[fd00::1",
            "pc#x",
            "user@pc",
        ] {
            assert_eq!(read(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_the_own_network_counts() {
        for own in [
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.1",
            "192.168.1.20",
            "169.254.3.4",
            "127.0.0.1",
            "fd12::1",
            "fe80::1",
            "::1",
            "::ffff:192.168.1.2",
        ] {
            assert!(own_network(ip(own), false), "{own}");
        }
        for other in
            ["8.8.8.8", "172.32.0.1", "100.80.1.4", "2001:db8::1", "::ffff:8.8.8.8", "0.0.0.0", "::", "224.0.0.1", "255.255.255.255"]
        {
            assert!(!own_network(ip(other), false), "{other}");
        }
    }

    #[test]
    fn the_shared_range_counts_only_over_a_vpn() {
        assert!(own_network(ip("100.80.1.4"), true));
        assert!(own_network(ip("::ffff:100.80.1.4"), true));
        assert!(!own_network(ip("100.128.0.1"), true), "outside 100.64.0.0/10");
        assert!(!own_network(ip("8.8.8.8"), true), "a VPN makes nothing else local");
    }

    #[test]
    fn long_addresses_are_told_only_when_there_is_no_short_one() {
        assert_eq!(worth_telling(vec![ip("192.168.1.21"), ip("100.80.1.4"), ip("fd00::1")]), [ip("192.168.1.21"), ip("100.80.1.4")]);
        assert_eq!(worth_telling(vec![ip("fd00::1")]), [ip("fd00::1")]);
    }

    #[test]
    fn a_vpn_is_known_by_its_interface() {
        for vpn in ["utun4", "tun0", "wg0", "tailscale0", "Tailscale", "WireGuard Tunnel"] {
            assert!(vpn_interface(vpn), "{vpn}");
        }
        for other in ["en0", "eth0", "Ethernet", "Wi-Fi", "wlan0", "wwan0", "rmnet0"] {
            assert!(!vpn_interface(other), "{other}");
        }
    }

    #[test]
    fn only_a_number_in_this_network_gives_way_to_a_new_address() {
        let home = || [(Ipv4Addr::new(192, 168, 1, 5), Ipv4Addr::new(255, 255, 255, 0))].into_iter();
        assert!(in_one_of("192.168.1.20", home()) && in_one_of("192.168.1.20:5000", home()));
        for stays in ["office-pc.local", "100.80.1.4", "10.8.0.2", "192.168.2.20", "fd00::1", ""] {
            assert!(!in_one_of(stays, home()), "{stays}");
        }
        assert!(!in_one_of("10.8.0.2", [(Ipv4Addr::new(192, 168, 1, 5), Ipv4Addr::UNSPECIFIED)].into_iter()));
    }

    #[test]
    fn a_name_with_a_public_and_a_private_address_uses_the_private_one() {
        assert_eq!(usable(&[ip("2001:db8::1"), ip("192.168.1.20")], |_| false), [ip("192.168.1.20")]);
        assert!(usable(&[ip("2001:db8::1")], |_| false).is_empty());
        assert_eq!(usable(&[ip("100.80.1.4")], |_| true), [ip("100.80.1.4")]);
    }
}
