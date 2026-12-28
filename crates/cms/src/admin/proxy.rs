use std::{net::IpAddr, str::FromStr};

use anyhow::{Context, Result, ensure};
use axum::http::HeaderMap;

#[derive(Clone, Debug)]
pub(crate) struct TrustedProxy {
    address: IpAddr,
    prefix: u8,
}

impl FromStr for TrustedProxy {
    type Err = anyhow::Error;

    fn from_str(raw: &str) -> Result<Self> {
        let (host, prefix) = raw
            .split_once('/')
            .context("expected a trusted proxy CIDR")?;
        let address: IpAddr = host.parse().context("invalid trusted proxy IP address")?;
        let prefix: u8 = prefix.parse().context("invalid trusted proxy prefix")?;
        let max = if address.is_ipv4() { 32 } else { 128 };
        ensure!(prefix <= max, "invalid trusted proxy prefix");
        ensure!(
            address == address.to_canonical(),
            "use native IPv4 CIDR notation"
        );
        Ok(Self { address, prefix })
    }
}

impl TrustedProxy {
    fn contains(&self, peer: IpAddr) -> bool {
        match (self.address, peer) {
            (IpAddr::V4(base), IpAddr::V4(addr)) => {
                let shift = 32 - u32::from(self.prefix);
                u32::from(base).checked_shr(shift) == u32::from(addr).checked_shr(shift)
            }
            (IpAddr::V6(base), IpAddr::V6(addr)) => {
                let shift = 128 - u32::from(self.prefix);
                u128::from(base).checked_shr(shift) == u128::from(addr).checked_shr(shift)
            }
            _ => false,
        }
    }
}

pub(super) fn login_address(peer: IpAddr, headers: &HeaderMap, proxies: &[TrustedProxy]) -> IpAddr {
    let peer = peer.to_canonical();
    let trusted = |address| proxies.iter().any(|proxy| proxy.contains(address));
    if !trusted(peer) {
        return peer;
    }
    let mut chain = Vec::new();
    for value in headers.get_all("x-forwarded-for") {
        let Ok(value) = value.to_str() else {
            return peer;
        };
        for field in value.split(',') {
            let Ok(address) = field.trim().parse::<IpAddr>() else {
                return peer;
            };
            if chain.len() == 16 {
                return peer;
            }
            chain.push(address.to_canonical());
        }
    }
    chain
        .into_iter()
        .rev()
        .find(|address| !trusted(*address))
        .unwrap_or(peer)
}
