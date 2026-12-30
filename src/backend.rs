use crate::{
    config::{Map, Plan},
    state::Stats,
};
use anyhow::{Result, bail};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};
use tokio::{net::TcpStream, time::timeout};

pub struct Routes {
    pub plan: Plan,
    groups: Vec<Group>,
}

struct Group {
    ports: Vec<Backend>,
    cursor: AtomicUsize,
    start: Instant,
    balance: bool,
}
struct Backend {
    port: u16,
    retry_ms: AtomicU64,
}

impl Routes {
    pub fn new(plan: Plan) -> Self {
        let groups = plan.maps.iter().map(Group::new).collect();
        Self { plan, groups }
    }

    pub async fn connect(&self, index: usize, stats: &Stats) -> Result<TcpStream> {
        let Some(group) = self.groups.get(index) else {
            bail!("unknown service")
        };
        if self.plan.maps[index].udp {
            bail!("not a TCP mapping")
        }
        group.connect(stats).await
    }

    pub fn cooling(&self) -> usize {
        self.groups
            .iter()
            .map(|g| {
                let now = g.now();
                g.ports
                    .iter()
                    .filter(|p| p.retry_ms.load(Relaxed) > now)
                    .count()
            })
            .sum()
    }
}
impl Group {
    fn new(map: &Map) -> Self {
        let ports = map
            .ports()
            .map(|port| Backend {
                port,
                retry_ms: AtomicU64::new(0),
            })
            .collect();
        Self {
            ports,
            cursor: AtomicUsize::new(0),
            start: Instant::now(),
            balance: map.balance,
        }
    }
    fn now(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
    async fn connect(&self, stats: &Stats) -> Result<TcpStream> {
        let n = self.ports.len();
        let first = if self.balance {
            self.cursor.fetch_add(1, Relaxed) % n
        } else {
            0
        };
        let wait = Duration::from_millis(if n == 1 { 4500 } else { 800 });
        for offset in 0..n {
            let backend = &self.ports[(first + offset) % n];
            let retry = backend.retry_ms.load(Relaxed);
            let now = self.now();
            if retry > now {
                continue;
            }
            if retry != 0
                && backend
                    .retry_ms
                    .compare_exchange(retry, now + 5000, Relaxed, Relaxed)
                    .is_err()
            {
                continue;
            }
            let addr = std::net::SocketAddr::from(([127, 0, 0, 1], backend.port));
            if let Ok(Ok(socket)) = timeout(wait, TcpStream::connect(addr)).await {
                socket.set_nodelay(true)?;
                backend.retry_ms.store(0, Relaxed);
                if offset > 0 {
                    stats.failovers.fetch_add(1, Relaxed);
                }
                return Ok(socket);
            }
            stats.dial_errors.fetch_add(1, Relaxed);
            if n > 1 {
                backend.retry_ms.store(self.now() + 5000, Relaxed);
            }
        }
        bail!("no local service available")
    }
}
