use crate::{
    backend::Routes,
    config::{Map, Plan},
};
use anyhow::Result;
use serde_json::{Value, json};
use std::{
    net::IpAddr,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{
    net::TcpStream,
    sync::{OwnedSemaphorePermit, Semaphore},
};
pub const WAIT: Duration = Duration::from_secs(6);

#[derive(Default)]
pub struct Stats {
    pub link: AtomicU64,
    pub lanes: AtomicU64,
    pub peak_lanes: AtomicU64,
    pub wake: tokio::sync::Notify,
    pub sample: std::sync::Mutex<Option<(std::time::Instant, u64, u64)>>,
    pub tx: AtomicU64,
    pub rx: AtomicU64,
    pub errors: AtomicU64,
    pub connects: AtomicU64,
    pub rtt: AtomicU64,
    pub failovers: AtomicU64,
    pub dial_errors: AtomicU64,
    pub smooth: AtomicU64,
    pub switches: AtomicU64,
    pub drops: AtomicU64,
    pub selected: AtomicBool,
    pub probe: AtomicU64,
    pub requested: tokio::sync::Notify,
    pub checked: AtomicU64,
    pub kbps: AtomicU64,

    pub history: std::sync::Mutex<std::collections::VecDeque<u64>>,
}
impl Stats {
    pub fn latency(&self, rtt: u64) {
        self.rtt.store(rtt, Relaxed);
        let old = self.smooth.load(Relaxed);
        self.smooth
            .store(if old == 0 { rtt } else { (old * 3 + rtt) / 4 }, Relaxed);
        let mut h = self.history.lock().unwrap_or_else(|e| e.into_inner());
        if h.len() == 32 {
            h.pop_front();
        }
        h.push_back(rtt);
    }
    pub fn report(&self, ctx: &Ctx, version: u8) -> Value {
        let routes = ctx.routes.borrow();
        let mut value = json!({"id":ctx.plan.id,"revision":routes.plan.revision,"status":match self.link.load(Relaxed){1=>"quic",2=>"h2",3=>"wss",4=>"tcp",5=>"tcpmux",_=>"waiting"},"active":ctx.limit-ctx.slots.available_permits(),"sent":self.tx.load(Relaxed),"received":self.rx.load(Relaxed),"errors":self.errors.load(Relaxed),"connections":self.connects.load(Relaxed),"rtt_us":self.rtt.load(Relaxed)});
        if version >= 2 {
            value["failovers"] = json!(self.failovers.load(Relaxed));
            value["dial_errors"] = json!(self.dial_errors.load(Relaxed));
            value["cooling"] = json!(routes.cooling());
        }
        if version >= 3 {
            let mut h: Vec<_> = self
                .history
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .copied()
                .collect();
            h.sort_unstable();
            value["p95_us"] = json!(
                h.get((h.len() * 95).div_ceil(100).saturating_sub(1))
                    .copied()
                    .unwrap_or_default()
            );
            value["drops"] = json!(self.drops.load(Relaxed));
            value["selected"] = json!(self.selected.load(Relaxed));
            value["switches"] = json!(self.switches.load(Relaxed));
            let checked = self.checked.load(std::sync::atomic::Ordering::Acquire);
            value["checked"] = json!(checked);
            value["kbps"] = json!(self.kbps.load(Relaxed));
            value["compact"] = json!(ctx.window == 4 << 20);
        }
        if version >= 4 {
            let now = std::time::Instant::now();
            let tx = self.tx.load(Relaxed);
            let rx = self.rx.load(Relaxed);
            let last = self
                .sample
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .replace((now, tx, rx));
            if let Some((at, a, b)) = last {
                let elapsed = now.duration_since(at).as_secs_f64().max(0.001);
                value["tx_bps"] = json!((tx.saturating_sub(a) as f64 * 8.0 / elapsed) as u64);
                value["rx_bps"] = json!((rx.saturating_sub(b) as f64 * 8.0 / elapsed) as u64);
            }
            value["lanes"] = json!(self.lanes.load(Relaxed));
            value["peak_lanes"] = json!(self.peak_lanes.load(Relaxed));
        }
        value
    }
}
#[derive(Clone)]
pub struct Ctx {
    pub plan: Arc<Plan>,
    pub routes: tokio::sync::watch::Sender<Arc<Routes>>,
    pub stats: Arc<Stats>,
    pub slots: Arc<Semaphore>,
    pub limit: usize,
    pub bind: IpAddr,
    pub window: u32,
    pub chunk: usize,
    pub group: Option<Arc<crate::group::Group>>,
}
impl Ctx {
    pub fn new(mut plan: Plan, bind: IpAddr, limit: usize, lean: bool) -> Self {
        let lean = lean || plan.compact;
        let stats = Arc::new(Stats::default());
        stats.probe.store(std::mem::take(&mut plan.probe), Relaxed);
        Self {
            group: None,
            routes: tokio::sync::watch::Sender::new(Arc::new(Routes::new(plan.clone()))),
            plan: Arc::new(plan),
            stats,
            slots: Arc::new(Semaphore::new(limit)),
            limit,
            bind,
            window: if lean { 4 << 20 } else { 16 << 20 },
            chunk: if lean { 16 << 10 } else { 64 << 10 },
        }
    }
    pub fn reload(&self, plan: &Plan) -> bool {
        if !self.plan.compatible(plan) {
            return false;
        }
        if plan.probe != 0 && self.stats.probe.swap(plan.probe, Relaxed) != plan.probe {
            self.stats.requested.notify_one();
        }
        if self.routes.borrow().plan.revision != plan.revision
            || self.routes.borrow().plan.maps != plan.maps
        {
            self.routes
                .send_replace(Arc::new(Routes::new(plan.clone())));
            eprintln!("{} applied TCP targets", plan.id);
        }
        true
    }
    pub fn slot(&self) -> Option<OwnedSemaphorePermit> {
        let p = self.slots.clone().try_acquire_owned().ok();
        if p.is_some() && self.plan.pooled() {
            self.stats.wake.notify_one();
        }
        if p.is_none() {
            self.error();
        }
        p
    }
    pub fn error(&self) {
        self.stats.errors.fetch_add(1, Relaxed);
    }
    pub fn online(&self, kind: u64) {
        if !self.plan.pooled() {
            self.stats.lanes.store(1, Relaxed);
            self.stats.peak_lanes.store(1, Relaxed);
        }
        self.stats.connects.fetch_add(1, Relaxed);
        self.stats.link.store(kind, Relaxed);
        eprintln!(
            "{} online ({})",
            self.plan.id,
            match kind {
                1 => "QUIC",
                3 => "WSS",
                4 => "TCP/TLS",
                5 => "TCPMUX/TLS",
                _ => "TLS/H2",
            }
        );
    }
    pub fn target(&self, i: usize, udp: bool) -> Result<&Map> {
        self.plan
            .maps
            .get(i)
            .filter(|m| m.udp == udp)
            .ok_or_else(|| anyhow::anyhow!("unknown service"))
    }
    pub async fn tcp(&self, i: usize) -> Result<TcpStream> {
        let routes = self.routes.borrow().clone();
        routes.connect(i, &self.stats).await
    }
}
