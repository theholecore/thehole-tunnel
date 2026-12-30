use crate::{
    pool::{Pool, Selected, Tls},
    state::{Ctx, WAIT},
};
use anyhow::{Context, Result, bail, ensure};
use bytes::{Bytes, BytesMut};
use h2::{RecvStream, SendStream};
use std::io::{ErrorKind, IoSlice};
use std::{
    future::poll_fn,
    sync::atomic::Ordering::Relaxed,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::timeout,
};

#[derive(Clone)]
enum Sender {
    Pool(Pool),
    Quic(quinn::Connection),
    H2(h2::client::SendRequest<Bytes>),
}

async fn next_chunk(socket: &TcpStream, capacity: &mut usize, max: usize) -> Result<Bytes> {
    loop {
        socket.readable().await?;
        let mut data = BytesMut::with_capacity(*capacity);
        match socket.try_read_buf(&mut data) {
            Err(e) if e.kind() == ErrorKind::WouldBlock => continue,
            Err(e) => return Err(e.into()),
            Ok(n) => {
                *capacity = if n == *capacity {
                    (*capacity * 2).min(max)
                } else if n < *capacity / 4 {
                    (n.next_power_of_two() * 2).clamp(4096, max)
                } else {
                    *capacity
                };
                return Ok(data.freeze());
            }
        }
    }
}

async fn h2_bridge(
    ctx: Ctx,
    mut socket: TcpStream,
    mut send: SendStream<Bytes>,
    mut recv: RecvStream,
) -> Result<()> {
    let (reader, mut writer) = socket.split();
    let up = async {
        let mut capacity = 4096;
        loop {
            let chunk = next_chunk(reader.as_ref(), &mut capacity, ctx.chunk).await?;
            if chunk.is_empty() {
                send.send_data(Bytes::new(), true)?;
                return Ok::<_, anyhow::Error>(());
            }
            let n = chunk.len() as u64;
            send_frame(&mut send, chunk).await?;
            ctx.stats.tx.fetch_add(n, Relaxed);
        }
    };
    let down = async {
        while let Some(data) = recv.data().await {
            let data = data?;
            writer.write_all(&data).await?;
            recv.flow_control().release_capacity(data.len())?;
            ctx.stats.rx.fetch_add(data.len() as u64, Relaxed);
        }
        writer.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    };
    tokio::try_join!(up, down)?;
    Ok(())
}
async fn quic_bridge(
    ctx: Ctx,
    mut tcp: TcpStream,
    mut send: quinn::SendStream,
    mut recv: quinn::RecvStream,
) -> Result<()> {
    let (r, mut w) = tcp.split();
    let up = async {
        let mut capacity = 4096;
        loop {
            let data = next_chunk(r.as_ref(), &mut capacity, ctx.chunk).await?;
            let n = data.len();
            if n == 0 {
                send.finish()?;
                return Ok::<_, anyhow::Error>(());
            }
            send.write_chunk(data).await?;
            ctx.stats.tx.fetch_add(n as u64, Relaxed);
        }
    };
    let down = async {
        let mut bufs = [const { Bytes::new() }; 32];
        while let Some(n) = recv.read_chunks(&mut bufs).await? {
            let mut slices = [IoSlice::new(&[]); 32];
            for (dst, src) in slices.iter_mut().zip(&bufs[..n]) {
                *dst = IoSlice::new(src);
            }
            let mut pending = &mut slices[..n];
            while !pending.is_empty() {
                let written = w.write_vectored(pending).await?;
                ensure!(written != 0, "socket closed during write");
                IoSlice::advance_slices(&mut pending, written);
            }
            ctx.stats
                .rx
                .fetch_add(bufs[..n].iter().map(|b| b.len() as u64).sum(), Relaxed);
            bufs[..n].fill(Bytes::new());
        }
        w.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    };
    tokio::try_join!(up, down)?;
    Ok(())
}

pub async fn raw_bridge(ctx: Ctx, mut socket: TcpStream, mut tls: Tls) -> Result<()> {
    let (read, mut write) = socket.split();
    let (mut incoming, mut outgoing) = tokio::io::split(tls.as_mut());
    let up = async {
        let mut size = 4096;
        loop {
            let b = next_chunk(read.as_ref(), &mut size, ctx.chunk).await?;
            if b.is_empty() {
                outgoing.shutdown().await?;
                return Ok::<_, anyhow::Error>(());
            }
            outgoing.write_all(&b).await?;
            outgoing.flush().await?;
            ctx.stats.tx.fetch_add(b.len() as u64, Relaxed);
        }
    };
    let down = async {
        let mut buf = vec![0u8; 4096];
        loop {
            let n = incoming.read(&mut buf).await?;
            if n == 0 {
                write.shutdown().await?;
                return Ok::<_, anyhow::Error>(());
            }
            write.write_all(&buf[..n]).await?;
            ctx.stats.rx.fetch_add(n as u64, Relaxed);
            if n == buf.len() && n < 16384 {
                buf.resize(n * 2, 0);
            }
        }
    };
    tokio::try_join!(up, down)?;
    Ok(())
}
async fn forward(ctx: Ctx, i: usize, socket: TcpStream, link: Sender) -> Result<()> {
    socket.set_nodelay(true)?;
    let _hold;
    let link = match link {
        Sender::Pool(p) => match p.checkout().await? {
            Selected::Raw(mut tls, _lease) => {
                tls.write_u8(u8::try_from(i)?).await?;
                tls.flush().await?;
                return raw_bridge(ctx, socket, tls).await;
            }
            Selected::Mux(h, hold) => {
                _hold = hold;
                Sender::H2(h)
            }
        },
        one => one,
    };
    match link {
        Sender::Pool(_) => bail!("unresolved lane"),
        Sender::Quic(q) => {
            let (mut s, r) = timeout(WAIT, q.open_bi()).await??;
            s.write_all(&[u8::try_from(i)?]).await?;
            quic_bridge(ctx, socket, s, r).await
        }
        Sender::H2(h) => {
            let mut h = timeout(WAIT, h.ready()).await??;
            let req = http::Request::post(format!("https://tunnel.internal/{i}")).body(())?;
            let (response, s) = h.send_request(req, false)?;
            let response = timeout(WAIT, response).await??;
            ensure!(response.status().is_success(), "service unavailable");
            h2_bridge(ctx, socket, s, response.into_body()).await
        }
    }
}

pub async fn send_frame(send: &mut SendStream<Bytes>, mut chunk: Bytes) -> Result<()> {
    while !chunk.is_empty() {
        if send.capacity() >= chunk.len() {
            send.send_data(chunk, false)?;
            break;
        }
        send.reserve_capacity(chunk.len());
        let cap = poll_fn(|cx| send.poll_capacity(cx))
            .await
            .context("stream closed")??;
        if cap >= chunk.len() {
            send.send_data(chunk, false)?;
            break;
        }
        if cap > 0 {
            send.send_data(chunk.split_to(cap), false)?;
        }
    }
    Ok(())
}

pub const PROBE_SIZE: usize = 256 * 1024;
pub const PROBE: u8 = 255;
const UDP: u8 = 254;

async fn test_path(link: Sender) -> Result<()> {
    let chunk = Bytes::from_static(&[0x5a; 16384]);
    let _hold;
    let link = match link {
        Sender::Pool(p) => match p.checkout().await? {
            Selected::Raw(mut tls, _lease) => {
                tls.write_u8(PROBE).await?;
                for _ in 0..PROBE_SIZE / chunk.len() {
                    tls.write_all(&chunk).await?;
                }
                tls.flush().await?;
                ensure!(tls.read_u8().await? == 1, "probe rejected");
                return Ok(());
            }
            Selected::Mux(h, hold) => {
                _hold = hold;
                Sender::H2(h)
            }
        },
        one => one,
    };
    match link {
        Sender::Pool(_) => bail!("unresolved lane"),
        Sender::H2(h) => {
            let mut h = h.ready().await?;
            let req = http::Request::post("https://tunnel.internal/255").body(())?;
            let (response, mut s) = h.send_request(req, false)?;
            for _ in 0..PROBE_SIZE / chunk.len() {
                send_frame(&mut s, chunk.clone()).await?;
            }
            s.send_data(Bytes::new(), true)?;
            ensure!(response.await?.status() == 204, "probe rejected");
        }
        Sender::Quic(q) => {
            let (mut s, mut r) = q.open_bi().await?;
            s.write_all(&[PROBE]).await?;
            for _ in 0..PROBE_SIZE / chunk.len() {
                s.write_chunk(chunk.clone()).await?;
            }
            s.finish()?;
            ensure!(
                r.read_to_end(1).await? == [1],
                "missing probe acknowledgement"
            );
        }
    }
    Ok(())
}
async fn probes(ctx: &Ctx, link: Sender) {
    loop {
        let requested = ctx.stats.probe.load(Relaxed);
        if requested > ctx.stats.checked.load(Relaxed) {
            let count = if ctx.plan.survey { 8.min(ctx.limit) } else { 1 };
            let batch = async {
                let mut permits = Vec::with_capacity(count);
                for _ in 0..count {
                    permits.push(ctx.slot().context("no free slots for probe")?);
                }
                futures_util::future::try_join_all((0..count).map(|_| test_path(link.clone())))
                    .await?;
                Ok::<_, anyhow::Error>(())
            };
            let start = Instant::now();
            let ok = matches!(timeout(Duration::from_secs(12), batch).await, Ok(Ok(())));
            let rate = if ok {
                count as u64 * PROBE_SIZE as u64 * 8000
                    / (start.elapsed().as_micros() as u64).max(1)
            } else {
                0
            };
            ctx.stats.kbps.store(rate, Relaxed);
            ctx.stats
                .checked
                .store(requested, std::sync::atomic::Ordering::Release);
        }
        ctx.stats.requested.notified().await;
    }
}

async fn udp_client(ctx: Ctx, h: h2::client::SendRequest<Bytes>) -> Result<()> {
    let mut h = h.ready().await?;
    let req = http::Request::post("https://tunnel.internal/254").body(())?;
    let (response, s) = h.send_request(req, false)?;
    let res = timeout(WAIT, response).await??;
    ensure!(res.status().is_success(), "datagrams unavailable");
    crate::udp::over_h2(ctx, s, res.into_body()).await
}

async fn listen(ctx: &Ctx, local: tokio::sync::mpsc::Sender<(usize, TcpStream)>) -> Result<()> {
    let _guard = match &ctx.group {
        Some(g) => Some(g.listener.lock().await),
        None => None,
    };
    let mut listeners = Vec::new();
    for (i, m) in ctx.plan.maps.iter().enumerate().filter(|(_, m)| !m.udp) {
        let listener = TcpListener::bind((ctx.bind, m.listen)).await?;
        let tx = local.clone();
        listeners.push(async move {
            loop {
                let (s, _) = listener.accept().await?;
                if let Some(g) = &ctx.group {
                    if let Some(member) = g.pick() {
                        if member.tx.try_send((i, s)).is_err() {
                            ctx.error();
                        }
                    } else {
                        ctx.error();
                    }
                } else if tx.send((i, s)).await.is_err() {
                    bail!("listener stopped");
                }
            }
        });
    }
    if listeners.is_empty() {
        return std::future::pending().await;
    }
    let _: Vec<()> = futures_util::future::try_join_all(listeners).await?;
    Ok(())
}

pub async fn pooled_ingress(ctx: Ctx, pool: Pool) -> Result<()> {
    ingress(ctx, Sender::Pool(pool)).await
}

async fn ingress(ctx: Ctx, link: Sender) -> Result<()> {
    let mut tasks = JoinSet::<Result<()>>::new();
    let (tx, mut rx) = tokio::sync::mpsc::channel(32);
    let _member = ctx.group.as_ref().map(|g| g.join(ctx.clone(), tx.clone()));
    let listening = listen(&ctx, tx);
    let testing = probes(&ctx, link.clone());
    tokio::pin!(listening, testing);
    loop {
        tokio::select! {
            result=&mut listening=>return result,
            _=&mut testing=>bail!("diagnostics stopped"),
            Some((i,s))=rx.recv()=>{
                if let Some(permit)=ctx.slot(){
                    let (c,h)=(ctx.clone(),link.clone());
                    tasks.spawn(async move{
                        let _permit=permit;
                        if forward(c.clone(),i,s,h).await.is_err(){c.error();}
                        Ok(())
                    });
                }
            }
            Some(result)=tasks.join_next(),if !tasks.is_empty()=>result??,
        }
    }
}
async fn quic_target(ctx: Ctx, q: quinn::Connection) -> Result<()> {
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            incoming=q.accept_bi()=>{
                let (mut s,mut r)=incoming?;
                if let Some(permit)=ctx.slot(){
                    let c=ctx.clone();
                    tasks.spawn(async move{
                        let _permit=permit;
                        let mut b=[0u8;1];
                        timeout(WAIT,r.read_exact(&mut b)).await??;
                        if b[0]==PROBE {
                            timeout(Duration::from_secs(12),async{
                                let mut remaining=PROBE_SIZE;
                                while let Some(chunk)=r.read_chunk(16384,true).await?{
                                    remaining=remaining.checked_sub(chunk.bytes.len()).context("probe too large")?;
                                }
                                ensure!(remaining==0,"probe too short");
                                s.write_all(&[1]).await?;
                                s.finish()?;
                                Ok::<_,anyhow::Error>(())
                            }).await??;
                            return Ok(());
                        }
                        let tcp=c.tcp(usize::from(b[0])).await?;
                        quic_bridge(c,tcp,s,r).await
                    });
                }
            }
            Some(done)=tasks.join_next(),if !tasks.is_empty()=>if !matches!(done,Ok(Ok(()))){ctx.error()},
        }
    }
}
pub async fn quic(ctx: Ctx, q: quinn::Connection) -> Result<()> {
    ctx.online(1);
    let tcp = async {
        if ctx.plan.ingress {
            ingress(ctx.clone(), Sender::Quic(q.clone())).await
        } else {
            quic_target(ctx.clone(), q.clone()).await
        }
    };
    let monitor = async {
        loop {
            ctx.stats.latency(q.rtt().as_micros() as u64);
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    };
    tokio::select! {
        err=q.closed()=>bail!("link closed: {err}"),
        result=tcp=>result,
        result=crate::udp::serve(ctx.clone(),crate::udp::Transport::Quic(q.clone())),if ctx.plan.maps.iter().any(|m|m.udp)=>result,
        _=monitor=>Ok(())
    }
}
async fn monitor(ctx: &Ctx, mut ping: h2::PingPong) -> Result<()> {
    loop {
        let now = Instant::now();
        timeout(Duration::from_secs(12), ping.ping(h2::Ping::opaque())).await??;
        ctx.stats.latency(now.elapsed().as_micros() as u64);
        tokio::time::sleep(Duration::from_secs(8)).await;
    }
}
pub async fn h2<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static>(
    ctx: Ctx,
    tls: T,
    pool: Option<Pool>,
) -> Result<()> {
    let has_udp = ctx.plan.maps.iter().any(|m| m.udp);
    let lanes = ctx.plan.pool_limit(ctx.window == 4 << 20) as u32;
    let connection_window = ctx.window / lanes.min(4);
    let protocol = if ctx.plan.transport == crate::config::Transport::Wss {
        3
    } else {
        2
    };
    if ctx.plan.ingress {
        let (sender, mut conn) = timeout(
            WAIT,
            h2::client::Builder::new()
                .max_frame_size(ctx.chunk as u32)
                .initial_window_size(ctx.window / 8)
                .initial_connection_window_size(connection_window)
                .max_concurrent_streams(0)
                .handshake(tls),
        )
        .await??;
        let ping = conn.ping_pong().context("missing ping")?;
        if let Some(p) = pool {
            let _lease = p.register(&ctx, Some(sender));
            return tokio::select! {
                result=conn=>Ok(result?),
                result=monitor(&ctx,ping)=>result
            };
        }
        ctx.online(protocol);
        tokio::select! {
            result=ingress(ctx.clone(),Sender::H2(sender.clone()))=>result,
            result=udp_client(ctx.clone(),sender.clone()),if has_udp=>result,
            result=conn=>Ok(result?),
            result=monitor(&ctx,ping)=>result
        }
    } else {
        let mut conn = timeout(
            WAIT,
            h2::server::Builder::new()
                .max_frame_size(ctx.chunk as u32)
                .initial_window_size(ctx.window / 8)
                .initial_connection_window_size(connection_window)
                .max_concurrent_streams(u32::try_from(ctx.limit + usize::from(has_udp))?)
                .handshake(tls),
        )
        .await??;
        let ping = conn.ping_pong().context("missing ping")?;
        let lease = pool.map(|p| p.register(&ctx, None));
        if lease.is_none() {
            ctx.online(protocol);
        }
        let mut tasks = JoinSet::new();
        let mut udp = JoinSet::<Result<()>>::new();
        let check = monitor(&ctx, ping);
        tokio::pin!(check);
        loop {
            tokio::select! {
                result=&mut check=>return result,
                Some(done)=udp.join_next(),if !udp.is_empty()=>return done?,
                req=conn.accept()=>{
                    let (req,mut respond)=req.context("peer closed")??;
                    let Ok(i)=req.uri().path().trim_start_matches('/').parse::<u8>() else{ctx.error();continue};
                    if i==UDP && has_udp && udp.is_empty(){
                        let c=ctx.clone();
                        let send=respond.send_response(http::Response::new(()),false)?;
                        udp.spawn(crate::udp::over_h2(c,send,req.into_body()));
                        continue;
                    }
                    if let Some(permit)=ctx.slot(){
                        let c=ctx.clone();
                        tasks.spawn(async move{
                            let _permit=permit;
                            if i==PROBE{
                                let mut recv=req.into_body();
                                timeout(Duration::from_secs(12),async{
                                    let mut left=PROBE_SIZE;
                                    while let Some(data)=recv.data().await{
                                        let n=data?.len();
                                        left=left.checked_sub(n).context("oversize probe")?;
                                        recv.flow_control().release_capacity(n)?;
                                    }
                                    ensure!(left==0,"short probe");
                                    respond.send_response(http::Response::builder().status(204).body(())?,true)?;
                                    Ok::<_,anyhow::Error>(())
                                }).await??;
                                return Ok(());
                            }
                            let i=usize::from(i);
                            let socket=c.tcp(i).await?;
                            let send=respond.send_response(http::Response::new(()),false)?;
                            h2_bridge(c,socket,send,req.into_body()).await
                        });
                    }
                }
                Some(done)=tasks.join_next(),if !tasks.is_empty()=>if !matches!(done,Ok(Ok(()))){ctx.error()},
            }
        }
    }
}
