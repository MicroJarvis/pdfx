//! Magpie endpoint validation only. No DNS, port scan or network access.
use pdfx_contracts::ErrorCode;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MagpieEndpoint(SocketAddr);

impl MagpieEndpoint {
    /// Accept a bare MAGPIE_ADDR or an HTTP origin without a path.
    /// Check the original spelling before a URL library can normalize it.
    pub fn parse(raw: &str) -> Result<Self, ErrorCode> {
        let address = raw.strip_prefix("http://").unwrap_or(raw);
        let (host, port) = address.rsplit_once(':').ok_or(ErrorCode::BadInput)?;
        let ip = match host {
            "127.0.0.1" => IpAddr::V4(Ipv4Addr::LOCALHOST),
            "[::1]" => IpAddr::V6(Ipv6Addr::LOCALHOST),
            _ => return Err(ErrorCode::BadInput),
        };
        if port.starts_with('0') || !port.bytes().all(|b| b.is_ascii_digit()) {
            return Err(ErrorCode::BadInput);
        }
        let port = port.parse::<u16>().map_err(|_| ErrorCode::BadInput)?;
        Ok(Self(SocketAddr::new(ip, port)))
    }

    pub fn address(self) -> SocketAddr {
        self.0
    }

    /// Check the actual socket before sending even the credential-free hello.
    pub fn check_peer(self, peer: SocketAddr) -> Result<(), ErrorCode> {
        if self.0 != peer {
            return Err(ErrorCode::WrongService);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_loopback_and_explicit_custom_ports() {
        for input in [
            "127.0.0.1:1",
            "http://127.0.0.1:4519",
            "[::1]:3425",
            "http://[::1]:65535",
        ] {
            let endpoint = MagpieEndpoint::parse(input).unwrap();
            assert_eq!(
                endpoint.address().to_string(),
                input.trim_start_matches("http://")
            );
            assert_eq!(endpoint.check_peer(endpoint.address()), Ok(()));
        }
    }

    #[test]
    fn rejects_aliases_other_hosts_and_url_extras() {
        for input in [
            "",
            "localhost:3425",
            "127.0.0.2:3425",
            "127.1:3425",
            "2130706433:3425",
            "0x7f000001:3425",
            "0.0.0.0:3425",
            "127.0.0.1.example:3425",
            "192.168.0.1:3425",
            "[::]:3425",
            "::1:3425",
            "[::ffff:127.0.0.1]:3425",
            "[::1%25lo0]:3425",
            "https://127.0.0.1:3425",
            "http://user@127.0.0.1:3425",
            "127.0.0.1:3425@evil:80",
            "http://127.0.0.1:3425/",
            "127.0.0.1:3425/api/hello",
            "127.0.0.1:3425?q=1",
            "127.0.0.1:3425#fragment",
            " 127.0.0.1:3425",
            "127.0.0.1:3425\n",
        ] {
            assert_eq!(
                MagpieEndpoint::parse(input),
                Err(ErrorCode::BadInput),
                "{input:?}"
            );
        }
    }

    #[test]
    fn rejects_implicit_or_invalid_ports() {
        for address in ["127.0.0.1", "[::1]"] {
            for suffix in [
                "", ":", ":0", ":01", ":-1", ":+1", ":65536", ":1.2", ":１２",
            ] {
                assert!(MagpieEndpoint::parse(&format!("{address}{suffix}")).is_err());
            }
        }
    }

    #[test]
    fn even_another_loopback_peer_is_rejected() {
        let endpoint = MagpieEndpoint::parse("127.0.0.1:4519").unwrap();
        for peer in ["127.0.0.1:3425", "[::1]:4519", "10.0.0.1:4519"] {
            assert_eq!(
                endpoint.check_peer(peer.parse().unwrap()),
                Err(ErrorCode::WrongService)
            );
        }
    }
}
