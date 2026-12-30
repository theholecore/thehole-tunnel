use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use serde::{Deserialize, Serialize};
use std::{
    fs::OpenOptions,
    io::Write,
    net::{IpAddr, SocketAddr},
    path::Path,
    str::FromStr,
};
use uuid::Uuid;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    pub cert: String,
    pub key: String,
}

impl Identity {
    pub fn generate() -> Result<Self> {
        let pair = rcgen::generate_simple_self_signed(vec!["tunnel.internal".into()])?;
        Ok(Self {
            cert: B64.encode(pair.cert.der()),
            key: B64.encode(pair.key_pair.serialize_der()),
        })
    }
}
pub fn save(path: &Path, obj: &impl Serialize) -> Result<()> {
    let mut opt = OpenOptions::new();
    opt.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opt.mode(0o600);
    }
    let mut f = opt
        .open(path)
        .with_context(|| format!("create {}", path.display()))?;
    f.write_all(&serde_json::to_vec_pretty(obj)?)?;
    f.sync_all()?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    Quic,
    H2,
    Wss,
    Tcp,
    #[value(name = "tcpmux")]
    Tcpmux,
    Auto,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Map {
    pub listen: u16,
    pub target: u16,
    pub udp: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub backups: Vec<u16>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub balance: bool,
}
impl Map {
    pub fn ports(&self) -> impl Iterator<Item = u16> + '_ {
        std::iter::once(self.target).chain(self.backups.iter().copied())
    }
}
impl FromStr for Map {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        let parts: Vec<_> = s.split(':').collect();
        ensure!(
            parts.len() == 3 && matches!(parts[0], "tcp" | "udp" | "rr"),
            "use tcp:listen:primary,backup or rr:listen:a,b or udp:listen:target"
        );
        let mut targets = parts[2].split(',');
        let target = targets.next().context("missing target")?.parse()?;
        Ok(Self {
            listen: parts[1].parse()?,
            target,
            backups: targets.map(str::parse).collect::<Result<_, _>>()?,
            balance: parts[0] == "rr",
            udp: parts[0] == "udp",
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub id: Uuid,
    pub revision: Uuid,
    pub ingress: bool,
    pub reverse: bool,
    pub transport: Transport,
    pub endpoints: Vec<SocketAddr>,
    pub maps: Vec<Map>,
    pub peer_cert: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(default)]
    pub priority: u8,
    #[serde(default)]
    pub probe: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub survey: bool,
    #[serde(default)]
    pub compact: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pool: u8,
}

fn is_zero(v: &u8) -> bool {
    *v == 0
}

impl Plan {
    pub fn pooled(&self) -> bool {
        matches!(self.transport, Transport::Tcp | Transport::Tcpmux) || self.pool > 1
    }
    pub fn pool_limit(&self, lean: bool) -> usize {
        if !self.pooled() {
            1
        } else if self.pool == 0 {
            if lean { 2 } else { 6 }
        } else {
            self.pool.into()
        }
    }

    pub fn server(&self) -> bool {
        self.ingress == self.reverse
    }
    pub fn compatible(&self, other: &Self) -> bool {
        self.id == other.id
            && self.group == other.group
            && self.priority == other.priority
            && self.pool == other.pool
            && self.survey == other.survey
            && self.compact == other.compact
            && self.ingress == other.ingress
            && self.reverse == other.reverse
            && self.transport == other.transport
            && self.endpoints == other.endpoints
            && self.peer_cert == other.peer_cert
            && self.maps.len() == other.maps.len()
            && self
                .maps
                .iter()
                .zip(&other.maps)
                .all(|(a, b)| a.listen == b.listen && a.udp == b.udp && (!a.udp || a == b))
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1..=4).contains(&self.endpoints.len()),
            "need 1–4 endpoints"
        );
        ensure!(
            self.group.len() <= 40
                && self
                    .group
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                && (self.group.is_empty() || self.maps.iter().all(|m| !m.udp)),
            "shared groups support TCP mappings only"
        );
        ensure!(
            self.pool <= 8
                && (self.pool == 0 || !matches!(self.transport, Transport::Quic | Transport::Auto)),
            "pool requires TCP, TCPMUX, H2 or WSS and at most eight lanes"
        );
        ensure!(
            !self.pooled() || !self.maps.iter().any(|m| m.udp),
            "pooled links support TCP services only"
        );
        let first = self.endpoints[0];
        ensure!(
            first.port() != 0
                && self.endpoints.iter().all(|e| e.port() == first.port()
                    && e.is_ipv4() == first.is_ipv4()
                    && !e.ip().is_unspecified()
                    && !e.ip().is_multicast()),
            "require unicast endpoints with same port and IP family"
        );
        ensure!((1..=32).contains(&self.maps.len()), "need 1–32 mappings");
        for (i, m) in self.maps.iter().enumerate() {
            ensure!(
                m.backups.len() <= 3
                    && (!m.udp || m.backups.is_empty())
                    && (!m.balance || !m.backups.is_empty()),
                "need 2–4 targets for rr, one for UDP"
            );
            for (j, p) in m.backups.iter().enumerate() {
                ensure!(
                    *p != 0
                        && *p != m.target
                        && !m.backups[..j].contains(p)
                        && (self.reverse || *p != first.port()),
                    "invalid backup port"
                );
            }
            ensure!(m.listen != 0 && m.target != 0, "invalid port");
            ensure!(
                !self.maps[..i]
                    .iter()
                    .any(|a| a.listen == m.listen && a.udp == m.udp),
                "duplicate mapping"
            );
            ensure!(
                if self.reverse { m.listen } else { m.target } != first.port(),
                "link port overlaps service"
            );
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Runtime {
    pub lean: bool,
    pub limit: usize,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub identity: Identity,
    pub plan: Plan,
    pub bind: IpAddr,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<Runtime>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub managed: bool,
}
