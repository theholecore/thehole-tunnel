use crate::{
    config::{Identity, Transport},
    link,
    state::{Ctx, WAIT},
    stream,
};
use anyhow::{Context, Result, bail, ensure};
use bytes::Bytes;
use std::{
    sync::{Arc, Mutex, atomic::Ordering::Relaxed},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{Notify, oneshot},
    task::JoinSet,
    time::{Instant, timeout},
};
use tokio_rustls::{TlsAcceptor, TlsConnector, TlsStream};

pub type Tls = Box<TlsStream<TcpStream>>;
type Mux = h2::client::SendRequest<Bytes>;
type Handoff = oneshot::Sender<(Tls, Lease)>;

enum Lane {
    Mux(Mux),
    Raw(oneshot::Sender<Handoff>),
    Exit,
}
struct Entry {
    lane: Lane,
    load: Arc<()>,
}
#[derive(Default)]
struct Registry {
    entries: Mutex<Vec<Entry>>,
    ready: Notify,
}
#[derive(Clone, Default)]
pub struct Pool(Arc<Registry>);
pub struct Lease {
    pool: Pool,
    ctx: Ctx,
    load: Arc<()>,
}
impl Drop for Lease {
    fn drop(&mut self) {
        let mut entries = self
            .pool
            .0
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        entries.retain(|e| !Arc::ptr_eq(&e.load, &self.load));
        let stats = &self.ctx.stats;
        if stats.lanes.fetch_sub(1, Relaxed) == 1 {
            stats.link.store(0, Relaxed);
            stats.rtt.store(0, Relaxed);
            stats.smooth.store(0, Relaxed);
            stats.selected.store(false, Relaxed);
            stats.drops.fetch_add(1, Relaxed);
        }
        stats.wake.notify_one();
    }
}
pub enum Selected {
    Mux(Mux, Arc<()>),
    Raw(Tls, Lease),
}
enum Ticket {
    Mux(Mux, Arc<()>),
    Raw(oneshot::Sender<Handoff>),
}
impl Pool {
    fn enter(&self, ctx: &Ctx, lane: Lane) -> Lease {
        let mut entries = self.0.entries.lock().unwrap_or_else(|e| e.into_inner());
        let load = Arc::new(());
        entries.push(Entry {
            lane,
            load: load.clone(),
        });
        let stats = &ctx.stats;
        let n = stats.lanes.fetch_add(1, Relaxed) + 1;
        stats.peak_lanes.fetch_max(n, Relaxed);
        if n == 1 {
            ctx.online(match ctx.plan.transport {
                Transport::Tcp => 4,
                Transport::Tcpmux => 5,
                Transport::Wss => 3,
                _ => 2,
            });
        }
        drop(entries);
        self.0.ready.notify_waiters();
        Lease {
            ctx: ctx.clone(),
            load,
            pool: self.clone(),
        }
    }
    pub fn register(&self, ctx: &Ctx, h: Option<Mux>) -> Lease {
        self.enter(ctx, h.map_or(Lane::Exit, Lane::Mux))
    }
    fn pick(&self) -> Option<Ticket> {
        let mut entries = self.0.entries.lock().unwrap_or_else(|e| e.into_inner());
        let i = entries
            .iter()
            .enumerate()
            .min_by_key(|(_, e)| Arc::strong_count(&e.load))?
            .0;
        match &entries[i].lane {
            Lane::Mux(h) => Some(Ticket::Mux(h.clone(), entries[i].load.clone())),
            Lane::Raw(_) => match entries.swap_remove(i).lane {
                Lane::Raw(tx) => Some(Ticket::Raw(tx)),
                _ => None,
            },
            Lane::Exit => None,
        }
    }
    pub async fn checkout(&self) -> Result<Selected> {
        timeout(WAIT, async {
            loop {
                let wait = self.0.ready.notified();
                match self.pick() {
                    Some(Ticket::Mux(h, load)) => return Selected::Mux(h, load),
                    Some(Ticket::Raw(tx)) => {
                        let (grant, rx) = oneshot::channel();
                        if tx.send(grant).is_ok()
                            && let Ok((tls, lease)) = rx.await
                        {
                            return Selected::Raw(tls, lease);
                        }
                    }
                    None => wait.await,
                }
            }
        })
        .await
        .context("no authenticated connection available")
    }
}

const PING: u8 = 253;
async fn raw(ctx: Ctx, pool: Pool, mut tls: Tls) -> Result<()> {
    if ctx.plan.ingress {
        let (tx, mut rx) = oneshot::channel();
        let lease = pool.enter(&ctx, Lane::Raw(tx));
        loop {
            tokio::select! {
                request=&mut rx=>{
                    let _=request?.send((tls,lease));
                    return Ok(())
                }
                _=tls.read_u8()=>bail!("unexpected idle TCP data or close"),
                _=tokio::time::sleep(Duration::from_secs(5))=>{
                    let now=Instant::now();
                    timeout(WAIT,async{
                        tls.write_u8(PING).await?;
                        tls.flush().await?;
                        ensure!(tls.read_u8().await?==PING,"invalid keepalive");
                        Ok::<_,anyhow::Error>(())
                    }).await??;
                    ctx.stats.latency(now.elapsed().as_micros() as u64);
                }
            }
        }
    }
    let _lease = pool.enter(&ctx, Lane::Exit);
    loop {
        let i = timeout(Duration::from_secs(15), tls.read_u8()).await??;
        if i == PING {
            tls.write_u8(PING).await?;
            tls.flush().await?;
            continue;
        }
        let _slot = ctx.slot().context("session limit")?;
        if i == stream::PROBE {
            timeout(Duration::from_secs(12), async {
                let mut buf = [0; 8192];
                for _ in 0..stream::PROBE_SIZE / buf.len() {
                    tls.read_exact(&mut buf).await?;
                }
                tls.write_u8(1).await?;
                tls.flush().await
            })
            .await??;
            return Ok(());
        }
        let socket = ctx.tcp(usize::from(i)).await?;
        return stream::raw_bridge(ctx, socket, tls).await;
    }
}

async fn session(ctx: Ctx, pool: Pool, tls: Tls) -> Result<()> {
    if ctx.plan.transport == Transport::Tcp {
        return raw(ctx, pool, tls).await;
    }
    if ctx.plan.transport == Transport::Wss {
        return crate::ws::serve(ctx, tls, Some(pool)).await;
    }
    stream::h2(ctx, *tls, Some(pool)).await
}

async fn accept(ctx: Ctx, id: Identity, pool: Pool) -> Result<()> {
    let dst = ctx.plan.endpoints[0];
    let addr = if dst.ip().is_loopback() {
        dst
    } else if dst.is_ipv4() {
        ([0, 0, 0, 0], dst.port()).into()
    } else {
        ([0; 16], dst.port()).into()
    };
    let listener = TcpListener::bind(addr).await?;
    let mut updates = ctx.routes.subscribe();
    let mut acceptor = TlsAcceptor::from(Arc::new(link::server_config(&ctx, &id)?));
    let mut handshakes = JoinSet::<Result<Tls>>::new();
    let mut sessions = JoinSet::new();
    let max_lanes = if ctx.plan.pool == 0 {
        8
    } else {
        ctx.plan.pool as usize
    };
    let limit = if ctx.plan.transport == Transport::Tcp {
        ctx.limit + max_lanes
    } else {
        max_lanes
    };
    loop {
        tokio::select! {
            _=updates.changed()=>{acceptor=TlsAcceptor::from(Arc::new(link::server_config(&ctx,&id)?));}
            res=listener.accept(),if handshakes.len()<16=>{
                let (sock,_)=res?;
                let a=acceptor.clone();
                handshakes.spawn(async move{
                    sock.set_nodelay(true)?;
                    let tls=timeout(WAIT,a.accept(sock)).await??;
                    ensure!(tls.get_ref().1.alpn_protocol().is_some(),"missing protocol");
                    Ok(Box::new(tls.into()))
                });
            }
            Some(result)=handshakes.join_next()=>{
                if let Ok(Ok(tls))=result && sessions.len()<limit{
                    sessions.spawn(session(ctx.clone(),pool.clone(),tls));
                }else{ctx.error();}
            }
            Some(result)=sessions.join_next()=>if !matches!(result,Ok(Ok(()))){ctx.error();},
        }
    }
}
fn desired(raw: bool, cap: usize, active: usize) -> usize {
    let warm = cap.min(2 + active);
    if raw { active + warm } else { warm }
}
async fn dial(ctx: Ctx, id: Identity, pool: Pool) -> Result<()> {
    let raw = ctx.plan.transport == Transport::Tcp;
    let cap = ctx.plan.pool_limit(ctx.window == 4 << 20);
    let mut tasks = JoinSet::new();
    let mut connector = TlsConnector::from(Arc::new(link::client_config(&ctx, &id)?));
    let mut handles = Vec::<tokio::task::AbortHandle>::new();
    let mut updates = ctx.routes.subscribe();
    let mut retry = Instant::now();
    let mut failures = 0usize;
    let mut last_busy = Instant::now();
    let mut idle = tokio::time::interval(Duration::from_secs(2));
    idle.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        let active = ctx.limit - ctx.slots.available_permits();
        if active > 0 {
            last_busy = Instant::now();
        }
        let count = if raw && ctx.plan.ingress {
            cap.min(2 + active)
        } else {
            desired(raw, cap, active)
        };
        let deadline = retry > Instant::now();
        if !deadline {
            let requests = count.saturating_sub(tasks.len()).min(8);
            for _ in 0..requests {
                let (c, dialer, p) = (ctx.clone(), connector.clone(), pool.clone());
                let turn = failures.wrapping_add(tasks.len());
                handles.retain(|h| !h.is_finished());
                handles.push(tasks.spawn(async move {
                    let dst = c.plan.endpoints[turn % c.plan.endpoints.len()];
                    let tls = link::dial_tls(dst, dialer).await?;
                    session(c, p, tls).await
                }));
            }
        }
        tokio::select! {
            _=ctx.stats.wake.notified()=>{},
            _=updates.changed()=>{connector=TlsConnector::from(Arc::new(link::client_config(&ctx,&id)?));retry=Instant::now();failures=0;}
            _=tokio::time::sleep_until(retry),if deadline=>{},
            _=idle.tick()=>{
                if ctx.slots.available_permits()==ctx.limit && active==0 && last_busy.elapsed()>Duration::from_secs(30) && tasks.len()>count{
                    handles.retain(|h|!h.is_finished());
                    if let Some(task)=handles.pop(){task.abort();}
                }
            }
            Some(result)=tasks.join_next()=>{
                if matches!(result,Ok(Ok(())))||result.as_ref().is_err_and(|e|e.is_cancelled()){
                    failures=0;
                }else{
                    ctx.error();
                    failures=failures.wrapping_add(1);
                    let backoff=if ctx.stats.lanes.load(Relaxed)>0{250}else{100u64<<failures.min(5)};
                    retry=Instant::now()+Duration::from_millis(backoff);
                }
            }
        }
    }
}
pub async fn run(ctx: Ctx, id: Identity) -> Result<()> {
    let pool = Pool::default();
    let transport = async {
        if ctx.plan.server() {
            accept(ctx.clone(), id, pool.clone()).await
        } else {
            dial(ctx.clone(), id, pool.clone()).await
        }
    };
    tokio::select! {
        result=transport=>result,
        result=stream::pooled_ingress(ctx.clone(),pool.clone()),if ctx.plan.ingress=>result
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn idle_replenishment_and_pressure_are_bounded() {
        for cap in 1..=8 {
            assert_eq!(super::desired(false, cap, 0), cap.min(2));
            assert_eq!(super::desired(false, cap, 64), cap);
            assert_eq!(super::desired(true, cap, 64), cap + 64);
        }
    }
}
