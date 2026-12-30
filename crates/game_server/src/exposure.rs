//! The exposure barrier (INV-20): which bind addresses are allowed before X1.

use std::net::IpAddr;

/// The variable that allows the local network, which the refusal names (`config::env` reads it).
pub const ALLOW_LAN_VARIABLE: &str = "VOXEL_ALLOW_LAN";

/// Refused bind addresses: lightyear 0.31.0 must not be reachable beyond the local machine or
/// the local network until barrier X1 is lifted (INV-20, ADR 0003 amended on 2026-12-07).
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ExposureError {
    #[error(
        "{0} is not a loopback address: set `allow_lan: true` in the server configuration (or \
         {ALLOW_LAN_VARIABLE}=1) to serve the local network (development only, barrier X1 / INV-20)"
    )]
    NeedsLanFlag(IpAddr),
    #[error(
        "{0} is neither loopback nor a private LAN address: no server may be reachable from \
         the Internet before barrier X1 (lightyear fixes #1808, #1812, #1818; INV-20)"
    )]
    Public(IpAddr),
    #[error(
        "{0} listens on every interface, public ones included (and netcode only accepts \
         tokens naming the loopback address there): bind an explicit loopback or LAN address \
         (barrier X1 / INV-20)"
    )]
    Unspecified(IpAddr),
}

/// How far a bind address can be reached.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Exposure {
    /// This machine only.
    Loopback,
    /// The local network (private, link-local or unique-local address).
    Lan,
}

/// Checks `ip` against the X1 barrier: loopback always passes; a private LAN address only
/// with `allow_lan`; anything else never. `0.0.0.0` / `::` are refused: on a host with a
/// public address (or any global IPv6) they are reachable from the Internet.
pub fn check_exposure(ip: IpAddr, allow_lan: bool) -> Result<Exposure, ExposureError> {
    let exposure = match ip {
        ip if ip.is_loopback() => return Ok(Exposure::Loopback),
        ip if ip.is_unspecified() => return Err(ExposureError::Unspecified(ip)),
        IpAddr::V4(v4) if v4.is_private() || v4.is_link_local() => Exposure::Lan,
        IpAddr::V6(v6) if v6.is_unique_local() || v6.is_unicast_link_local() => Exposure::Lan,
        ip => return Err(ExposureError::Public(ip)),
    };
    if allow_lan {
        Ok(exposure)
    } else {
        Err(ExposureError::NeedsLanFlag(ip))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(ip: &str, allow_lan: bool) -> Result<Exposure, ExposureError> {
        check_exposure(ip.parse().unwrap(), allow_lan)
    }

    #[test]
    fn loopback_always_passes() {
        for ip in ["127.0.0.1", "::1"] {
            assert_eq!(check(ip, false), Ok(Exposure::Loopback));
        }
    }

    #[test]
    fn lan_needs_the_flag() {
        for ip in ["192.168.1.10", "fd00::1", "169.254.1.1", "10.0.0.2"] {
            assert!(
                matches!(check(ip, false), Err(ExposureError::NeedsLanFlag(_))),
                "{ip}"
            );
            assert_eq!(check(ip, true), Ok(Exposure::Lan), "{ip}");
        }
    }

    #[test]
    fn every_interface_and_public_are_always_refused() {
        for allow_lan in [false, true] {
            for ip in ["0.0.0.0", "::"] {
                assert!(matches!(
                    check(ip, allow_lan),
                    Err(ExposureError::Unspecified(_))
                ));
            }
            for ip in ["8.8.8.8", "2001:db8::1"] {
                assert!(matches!(
                    check(ip, allow_lan),
                    Err(ExposureError::Public(_))
                ));
            }
        }
    }
}
