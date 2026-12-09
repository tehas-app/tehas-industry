//! 10.3's address checks, which the adapter listener runs itself on every
//! connection to a supplier (10.4, "Destinations"): an address a supplier's
//! name resolves to is connected to only if none of these hold. Loopback,
//! the private ranges of RFC 1918, link-local, the carrier-grade range of
//! RFC 6598, IPv4-mapped IPv6, `0.0.0.0/8`, NAT64's prefixes (RFC 6052 and
//! RFC 8215), 6to4 (RFC 3056), IPv6 unique local addresses (RFC 4193),
//! multicast and cloud metadata addresses. Beside those, what is never a
//! supplier's address: unspecified, broadcast, the reserved and the
//! documentation ranges, IPv4-compatible IPv6, IPv6 site-local and Teredo,
//! whose addresses carry an IPv4 address the checks above would not see.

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
        || a >= 224                                 // multicast, reserved and broadcast
        || (a, b, c, d) == (168, 63, 129, 16) // a cloud's metadata address in public space
}

fn refused_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    // An IPv4 address inside: mapped (`::ffff:0:0/96`) or the deprecated
    // compatible form (`::/96`), unspecified and loopback among them.
    if s[..5] == [0; 5] && (s[5] == 0xffff || s[5] == 0) {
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

    #[test]
    fn each_refused_range_is_refused_and_a_public_address_passes() {
        let refused_all = [
            // loopback
            "127.0.0.1",
            "127.255.255.254",
            "::1",
            // RFC 1918
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            // link-local
            "169.254.0.1",
            "fe80::1",
            // RFC 6598, a tailnet's
            "100.64.0.1",
            "100.100.100.100",
            "100.127.255.255",
            // IPv4-mapped IPv6, of a public address too
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "::ffff:8.8.8.8",
            // 0.0.0.0/8 and unspecified
            "0.0.0.0",
            "0.1.2.3",
            "::",
            // NAT64 (RFC 6052) and its local use prefix
            "64:ff9b::8.8.8.8",
            "64:ff9b:1::1",
            // 6to4 (RFC 3056)
            "2002:808:808::1",
            // ULA (RFC 4193)
            "fc00::1",
            "fd12:3456::1",
            // multicast
            "224.0.0.1",
            "239.255.255.250",
            "ff02::1",
            // cloud metadata
            "169.254.169.254",
            "100.100.100.200",
            "fd00:ec2::254",
            "168.63.129.16",
            "192.0.0.192",
            // the rest that is never a supplier's
            "255.255.255.255",
            "240.0.0.1",
            "192.0.2.7",
            "198.51.100.7",
            "203.0.113.7",
            "198.18.0.1",
            "::8.8.8.8",
            "2001::1",
            "2001:db8::1",
            "fec0::1",
        ];
        for text in refused_all {
            let ip: IpAddr = text.parse().unwrap();
            assert!(refused(ip), "{text} passed");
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
            "223.255.255.254",
            "2606:4700:4700::1111",
            "2a00:1450:4001::200e",
        ] {
            let ip: IpAddr = text.parse().unwrap();
            assert!(!refused(ip), "{text} refused");
        }
    }
}
