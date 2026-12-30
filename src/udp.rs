use crate::state::Ctx;
use anyhow::Result;
use bytes::{Buf, BufMut, Bytes, BytesMut};
use quinn::Connection;
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, atomic::Ordering::Relaxed},
    time::{Duration, Instant},
};
use tokio::{
    net::UdpSocket,
    sync::{OwnedSemaphorePermit, mpsc},
    task::JoinSet,
    time::timeout,
};

const IDLE: Duration = Duration::from_secs(60);
const MAX: usize = 1150;
type Flow = (u8, u64);
type Source = (u8, SocketAddr);

fn send(ctx: &Ctx, q: &Transport, key: Flow, data: &[u8]) {
    if data.len() > MAX {
        ctx.error();
        return;
    }
    let mut packet = BytesMut::with_capacity(data.len() + 9);
    packet.put_u8(key.0);
    packet.put_u64(key.1);
    packet.extend_from_slice(data);
    if q.send_datagram(packet.freeze()).is_ok() {
        ctx.stats.tx.fetch_add(data.len() as u64, Relaxed);
    } else {
        ctx.error()
    }
}
fn decode(ctx: &Ctx, mut packet: Bytes) -> Option<(Flow, Bytes)> {
    if !(9..=MAX + 9).contains(&packet.len()) {
        ctx.error();
        return None;
    }
    let key = (packet.get_u8(), packet.get_u64());
    if ctx.target(usize::from(key.0), true).is_err() {
        ctx.error();
        return None;
    }
    Some((key, packet))
}
async fn relay(
    ctx: Ctx,
    q: Transport,
    key: Flow,
    mut rx: mpsc::Receiver<Bytes>,
    _permit: OwnedSemaphorePermit,
) -> Result<()> {
    let port = ctx.target(usize::from(key.0), true)?.target;
    let socket = UdpSocket::bind("127.0.0.1:0").await?;
    socket.connect(("127.0.0.1", port)).await?;
    let mut buf = [0; MAX + 1];
    loop {
        tokio::select! {
            data=timeout(IDLE,rx.recv())=>{
                let Ok(Some(data))=data else{return Ok(())};
                let n=socket.send(&data).await?;
                ctx.stats.rx.fetch_add(n as u64,Relaxed);
            }
            n=socket.recv(&mut buf)=>send(&ctx,&q,key,&buf[..n?]),
        }
    }
}
async fn target(ctx: Ctx, q: Transport) -> Result<()> {
    let mut tasks = JoinSet::new();
    let mut flows = HashMap::<Flow, mpsc::Sender<Bytes>>::new();
    loop {
        tokio::select! {
            packet=q.read_datagram()=>{
                let Some((key,data))=decode(&ctx,packet?) else{continue};
                if let std::collections::hash_map::Entry::Vacant(slot)=flows.entry(key){
                    let Some(permit)=ctx.slot() else{continue};
                    let (tx,rx)=mpsc::channel(16);
                    slot.insert(tx);
                    let (ctx,q)=(ctx.clone(),q.clone());
                    tasks.spawn(async move{(key,relay(ctx,q,key,rx,permit).await)});
                }
                if flows.get(&key).is_none_or(|tx|tx.try_send(data).is_err()){ctx.error()}
            }
            Some(done)=tasks.join_next(),if !tasks.is_empty()=>{
                let (key,res)=done?;
                flows.remove(&key);
                if res.is_err(){ctx.error()}
            }
        }
    }
}
pub async fn serve(ctx: Ctx, q: Transport) -> Result<()> {
    if !ctx.plan.ingress {
        return target(ctx, q).await;
    }
    let (tx, mut rx) = mpsc::channel(128);
    let mut tasks = JoinSet::<Result<()>>::new();
    let mut sockets = HashMap::new();
    for (i, m) in ctx.plan.maps.iter().enumerate().filter(|(_, m)| m.udp) {
        let index = u8::try_from(i)?;
        let socket = Arc::new(UdpSocket::bind((ctx.bind, m.listen)).await?);
        sockets.insert(index, socket.clone());
        let tx = tx.clone();
        tasks.spawn(async move {
            let mut buf = [0; MAX + 1];
            loop {
                let (n, from) = socket.recv_from(&mut buf).await?;
                tx.send(((index, from), Bytes::copy_from_slice(&buf[..n])))
                    .await?;
            }
        });
    }
    let mut by_peer = HashMap::<Source, (u64, Instant, OwnedSemaphorePermit)>::new();
    let mut by_id = HashMap::<u64, Source>::new();
    let mut next = 0u64;
    let mut reap = tokio::time::interval(Duration::from_secs(5));
    loop {
        tokio::select! {
            Some(result)=tasks.join_next()=>result??,
            Some((src,data))=rx.recv()=>{
                if data.len()>MAX{ctx.error();continue}
                let entry=match by_peer.entry(src){
                    std::collections::hash_map::Entry::Occupied(o)=>o.into_mut(),
                    std::collections::hash_map::Entry::Vacant(v)=>{
                        let Some(p)=ctx.slot() else{continue};
                        next=next.wrapping_add(1);
                        by_id.insert(next,src);
                        v.insert((next,Instant::now(),p))
                    }
                };
                entry.1=Instant::now();
                send(&ctx,&q,(src.0,entry.0),&data);
            }
            packet=q.read_datagram()=>{
                let Some(((index,id),data))=decode(&ctx,packet?) else{continue};
                if let Some(&(i,addr))=by_id.get(&id) && i==index && let Some(s)=sockets.get(&i){
                    if s.send_to(&data,addr).await.is_ok(){ctx.stats.rx.fetch_add(data.len() as u64,Relaxed);}else{ctx.error()}
                }
            }
            _=reap.tick()=>by_peer.retain(|_,(id,last,_)|{
                if last.elapsed()>=IDLE{by_id.remove(id);false}else{true}
            }),
        }
    }
}
#[derive(Clone)]
pub enum Transport {
    Quic(Connection),
    Stream(
        mpsc::Sender<Bytes>,
        Arc<tokio::sync::Mutex<mpsc::Receiver<Bytes>>>,
    ),
}
impl Transport {
    fn send_datagram(&self, packet: Bytes) -> Result<()> {
        match self {
            Self::Quic(q) => q.send_datagram(packet)?,
            Self::Stream(tx, _) => tx
                .try_send(packet)
                .map_err(|_| anyhow::anyhow!("datagram queue full"))?,
        }
        Ok(())
    }
    async fn read_datagram(&self) -> Result<Bytes> {
        match self {
            Self::Quic(q) => Ok(q.read_datagram().await?),
            Self::Stream(_, rx) => rx
                .lock()
                .await
                .recv()
                .await
                .ok_or_else(|| anyhow::anyhow!("datagram channel closed")),
        }
    }
}

pub async fn over_h2(
    ctx: Ctx,
    mut sender: h2::SendStream<Bytes>,
    mut receiver: h2::RecvStream,
) -> Result<()> {
    let queue = if ctx.chunk == 16384 { 32 } else { 128 };
    let (to_wire, mut packets) = mpsc::channel::<Bytes>(queue);
    let (from_wire, local) = mpsc::channel::<Bytes>(queue);
    let t = Transport::Stream(to_wire, Arc::new(tokio::sync::Mutex::new(local)));
    let out = async {
        while let Some(packet) = packets.recv().await {
            let mut frame = BytesMut::with_capacity(2 + packet.len());
            frame.put_u16(u16::try_from(packet.len())?);
            frame.extend_from_slice(&packet);
            crate::stream::send_frame(&mut sender, frame.freeze()).await?;
        }
        anyhow::bail!("datagram sender closed")
    };
    let input = async {
        let mut pending = BytesMut::with_capacity(2048);
        while let Some(frame) = receiver.data().await {
            let frame = frame?;
            pending.extend_from_slice(&frame);
            receiver.flow_control().release_capacity(frame.len())?;
            while pending.len() >= 2 {
                let n = usize::from(u16::from_be_bytes([pending[0], pending[1]]));
                anyhow::ensure!((9..=MAX + 9).contains(&n), "invalid datagram length");
                if pending.len() < n + 2 {
                    break;
                }
                pending.advance(2);
                if from_wire
                    .try_send(Bytes::copy_from_slice(&pending.split_to(n)))
                    .is_err()
                {
                    ctx.error();
                }
            }
        }
        anyhow::bail!("datagram stream closed")
    };
    tokio::select! {
        result=out=>result,
        result=input=>result,
        result=serve(ctx.clone(),t)=>result,
    }
}
