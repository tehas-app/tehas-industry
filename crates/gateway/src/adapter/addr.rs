//! 10.3's address checks, which the adapter listener runs itself on every
//! connection to a supplier (10.4, "Destinations"): an address a supplier's
//! name resolves to is connected to only if none of these hold. Loopback,
//! the private ranges of RFC 1918, link-local, the carrier-grade range of
//! RFC 6598, IPv4-mapped IPv6, `0.0.0.0/8`, NAT64's prefixes (RFC 6052 and
//! RFC 8215), 6to4 (RFC 3056), IPv6 unique local addresses (RFC 4193),
//! multicast and cloud metadata addresses. Beside those, what is never a
//! supplier's address: unspecified, broadcast, the reserved and the
//! documentation ranges, the 6to4 relay anycast range (RFC 3068),
//! IPv4-compatible and IPv4-translated IPv6 (RFC 2765), IPv6 site-local
//! and Teredo, whose addresses carry an IPv4 address the checks above
//! would not see.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Whether `ip` is refused as a supplier's address.
pub(crate) fn refused(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => refused_v4(v4),
        IpAddr::V6(v6) => refused_v6(v6),
    }
}

fn refused_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, d] = ip.octets();
    a == 0                                          // 0.0.0.0/8
        || a == 10                                  // RFC 1918
        || a == 127                                 // loopback
        || (a == 169 && b == 254)                   // link-local, metadata among it
        || (a == 172 && (b & 0xf0) == 16)           // RFC 1918
        || (a == 192 && b == 168)                   // RFC 1918
        || (a == 100 && (b & 0xc0) == 64)           // RFC 6598, a tailnet's among it
        || (a == 192 && b == 0 && c == 0)           // IETF protocol assignments, a metadata address among them
        || matches!((a, b, c), (192, 0, 2) | (198, 51, 100) | (203, 0, 113)) // documentation
        || (a == 198 && (b & 0xfe) == 18)           // benchmarking
        || (a, b, c) == (192, 88, 99)               // 6to4 relay anycast (RFC 3068)
        || a >= 224                                 // multicast, reserved and broadcast
        || (a, b, c, d) == (168, 63, 129, 16) // a cloud's metadata address in public space
}

fn refused_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    // An IPv4 address inside: mapped (`::ffff:0:0/96`) or the deprecated
    // compatible form (`::/96`), unspecified and loopback among them, or
    // translated (`::ffff:0:0:0/96`, RFC 2765).
    if s[..5] == [0; 5] && (s[5] == 0xffff || s[5] == 0) {
        return true;
    }
    if s[..4] == [0; 4] && s[4] == 0xffff && s[5] == 0 {
        return true;
    }
    (s[0], s[1]) == (0x0064, 0xff9b)                // NAT64 (RFC 6052), and RFC 8215's 64:ff9b:1::/48
        || s[0] == 0x2002                           // 6to4
        || (s[0], s[1]) == (0x2001, 0x0000)         // Teredo
        || (s[0], s[1]) == (0x2001, 0x0db8)         // documentation
        || (s[0] & 0xfe00) == 0xfc00                // unique local, a cloud's metadata among it
        || (s[0] & 0xffc0) == 0xfe80                // link-local
        || (s[0] & 0xffc0) == 0xfec0                // site-local
        || (s[0] & 0xff00) == 0xff00 // multicast
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An IPv4 address from its four numbers.
    fn v4(a: u8, b: u8, c: u8, d: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(a, b, c, d))
    }

    /// An IPv6 address from its eight segments.
    fn v6(s: [u16; 8]) -> IpAddr {
        IpAddr::V6(Ipv6Addr::from(s))
    }

    /// The private addresses are built from their numbers, so no file holds
    /// one written out.
    #[test]
    fn each_refused_range_is_refused_and_a_public_address_passes() {
        let refused_all = [
            // loopback
            v4(127, 0, 0, 1),
            v4(127, 255, 255, 254),
            v6([0, 0, 0, 0, 0, 0, 0, 1]),
            // RFC 1918
            v4(10, 0, 0, 1),
            v4(172, 16, 0, 1),
            v4(172, 31, 255, 255),
            v4(192, 168, 1, 1),
            // link-local
            v4(169, 254, 0, 1),
            v6([0xfe80, 0, 0, 0, 0, 0, 0, 1]),
            // RFC 6598, a tailnet's
            v4(100, 64, 0, 1),
            v4(100, 100, 100, 100),
            v4(100, 127, 255, 255),
            // IPv4-mapped IPv6, of a public address too
            v6([0, 0, 0, 0, 0, 0xffff, 0x7f00, 1]),
            v6([0, 0, 0, 0, 0, 0xffff, 0x0a00, 1]),
            v6([0, 0, 0, 0, 0, 0xffff, 0x0808, 0x0808]),
            // IPv4-translated IPv6 (RFC 2765), of a public address too
            v6([0, 0, 0, 0, 0xffff, 0, 0x0808, 0x0808]),
            v6([0, 0, 0, 0, 0xffff, 0, 0x7f00, 1]),
            // 0.0.0.0/8 and unspecified
            v4(0, 0, 0, 0),
            v4(0, 1, 2, 3),
            v6([0; 8]),
            // NAT64 (RFC 6052) and its local use prefix
            v6([0x64, 0xff9b, 0, 0, 0, 0, 0x0808, 0x0808]),
            v6([0x64, 0xff9b, 1, 0, 0, 0, 0, 1]),
            // 6to4 (RFC 3056) and its relay anycast (RFC 3068)
            v6([0x2002, 0x0808, 0x0808, 0, 0, 0, 0, 1]),
            v4(192, 88, 99, 1),
            v4(192, 88, 99, 255),
            // ULA (RFC 4193)
            v6([0xfc00, 0, 0, 0, 0, 0, 0, 1]),
            v6([0xfd12, 0x3456, 0, 0, 0, 0, 0, 1]),
            // multicast
            v4(224, 0, 0, 1),
            v4(239, 255, 255, 250),
            v6([0xff02, 0, 0, 0, 0, 0, 0, 1]),
            // cloud metadata
            v4(169, 254, 169, 254),
            v4(100, 100, 100, 200),
            v6([0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x254]),
            v4(168, 63, 129, 16),
            v4(192, 0, 0, 192),
            // the rest that is never a supplier's
            v4(255, 255, 255, 255),
            v4(240, 0, 0, 1),
            v4(192, 0, 2, 7),
            v4(198, 51, 100, 7),
            v4(203, 0, 113, 7),
            v4(198, 18, 0, 1),
            v6([0, 0, 0, 0, 0, 0, 0x0808, 0x0808]),
            v6([0x2001, 0, 0, 0, 0, 0, 0, 1]),
            v6([0x2001, 0x0db8, 0, 0, 0, 0, 0, 1]),
            v6([0xfec0, 0, 0, 0, 0, 0, 0, 1]),
        ];
        for ip in refused_all {
            assert!(refused(ip), "{ip} passed");
        }
        for text in [
            "8.8.8.8",
            "1.1.1.1",
            "140.82.112.3",
            "172.15.255.255",
            "172.32.0.1",
            "100.63.255.255",
            "100.128.0.1",
            "169.253.0.1",
            "192.88.98.255",
            "192.88.100.1",
            "223.255.255.254",
            "2606:4700:4700::1111",
            "2a00:1450:4001::200e",
        ] {
            let ip: IpAddr = text.parse().unwrap();
            assert!(!refused(ip), "{text} refused");
        }
    }
}
