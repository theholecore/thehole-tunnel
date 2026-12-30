use crate::{
    config::{Identity, Transport},
    state::{Ctx, WAIT},
};
use anyhow::{Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use quinn::{
    Endpoint,
    crypto::rustls::{QuicClientConfig, QuicServerConfig},
};
use rustls::{
    ClientConfig, RootCertStore, ServerConfig,
    pki_types::{CertificateDer, PrivatePkcs8KeyDer},
    server::WebPkiClientVerifier,
};
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::timeout,
};
use tokio_rustls::{TlsAcceptor, TlsConnector, TlsStream};

pub enum Channel {
    Quic(Endpoint, quinn::Connection),
    H2(Box<TlsStream<TcpStream>>),
}

fn stream_credit(limit: usize) -> usize {
    limit + limit.div_ceil(7)
}

fn tuning(ctx: &Ctx) -> Result<Arc<quinn::TransportConfig>> {
    let mut t = quinn::TransportConfig::default();
    let datagrams = if ctx.plan.maps.iter().any(|m| m.udp) {
        Some(ctx.window as usize / 16)
    } else {
        None
    };
    t.keep_alive_interval(Some(Duration::from_millis(1500)))
        .max_idle_timeout(Some(Duration::from_secs(5).try_into()?))
        .max_concurrent_uni_streams(0u32.into())
        .max_concurrent_bidi_streams(u32::try_from(stream_credit(ctx.limit))?.into())
        .receive_window(ctx.window.into())
        .send_window(u64::from(ctx.window))
        .stream_receive_window((ctx.window / 8).into())
        .datagram_receive_buffer_size(datagrams)
        .datagram_send_buffer_size(datagrams.unwrap_or(0));
    Ok(Arc::new(t))
}
fn alpn(ctx: &Ctx) -> Vec<u8> {
    format!(
        "thehole/{}/{}/{}",
        match ctx.plan.transport {
            Transport::Tcp => "tcp1",
            Transport::Tcpmux => "mux1",
            Transport::Wss if ctx.plan.pooled() => "ws2",
            Transport::Wss => "ws1",
            Transport::H2 if ctx.plan.pooled() => "h2pool1",
            _ => "1",
        },
        ctx.plan.id,
        ctx.routes.borrow().plan.revision
    )
    .into_bytes()
}
pub async fn establish(ctx: &Ctx, id: &Identity, turn: usize, prefer_h2: bool) -> Result<Channel> {
    let dst = ctx.plan.endpoints[turn % ctx.plan.endpoints.len()];
    let local = SocketAddr::new(
        if dst.ip().is_loopback() {
            dst.ip()
        } else if dst.is_ipv4() {
            std::net::Ipv4Addr::UNSPECIFIED.into()
        } else {
            std::net::Ipv6Addr::UNSPECIFIED.into()
        },
        if ctx.plan.server() { dst.port() } else { 0 },
    );
    let mode = ctx.plan.transport;
    if ctx.plan.server() {
        let cfg = server_config(ctx, id)?;
        let quic = if matches!(mode, Transport::Quic | Transport::Auto) {
            let s = quic_config(ctx, cfg.clone())?;
            Some(Endpoint::server(s, local)?)
        } else {
            None
        };
        let tcp = if mode != Transport::Quic {
            Some(TcpListener::bind(local).await?)
        } else {
            None
        };
        let acceptor = TlsAcceptor::from(Arc::new(cfg));
        let mut handshakes = JoinSet::<Result<Channel>>::new();
        loop {
            tokio::select! {
                result=handshakes.join_next(),if !handshakes.is_empty()=>{if let Some(Ok(Ok(channel)))=result{return Ok(channel)}ctx.error();},
                Some(request)=async{match &quic{Some(q)=>q.accept().await,None=>std::future::pending().await}}, if handshakes.len()<16=>{
                    if !request.remote_address_validated(){let _=request.retry();continue}
                    if let Some(q)=quic.clone(){
                        handshakes.spawn(async move{Ok(Channel::Quic(q,timeout(WAIT,request.into_future()).await??))});
                    }
                }
                res=async{match &tcp{Some(t)=>t.accept().await,None=>std::future::pending().await}},if handshakes.len()<16=>{
                    let (sock,_)=res?;
                    let accept=acceptor.clone();
                    handshakes.spawn(async move{
                        sock.set_nodelay(true)?;
                        let tls=timeout(WAIT,accept.accept(sock)).await??;
                        ensure!(tls.get_ref().1.alpn_protocol().is_some(),"missing protocol");
                        Ok(Channel::H2(Box::new(tls.into())))
                    });
                }
            }
        }
    }
    let cfg = client_config(ctx, id)?;
    if mode == Transport::Auto
        && prefer_h2
        && let Ok(tls) = dial_h2(dst, cfg.clone()).await
    {
        return Ok(tls);
    }
    if matches!(mode, Transport::Quic | Transport::Auto) {
        let mut c = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(cfg.clone())?));
        c.transport_config(tuning(ctx)?);
        let mut ep = Endpoint::client(local)?;
        ep.set_default_client_config(c);
        let budget = if mode == Transport::Auto {
            Duration::from_millis(1500)
        } else {
            WAIT
        };
        match timeout(budget, ep.connect(dst, "tunnel.internal")?).await {
            Ok(Ok(link)) => return Ok(Channel::Quic(ep, link)),
            err if mode == Transport::Quic => bail!("QUIC handshake: {err:?}"),
            _ => eprintln!("{} trying TCP/TLS", ctx.plan.id),
        }
    }
    dial_h2(dst, cfg).await
}
pub fn client_config(ctx: &Ctx, id: &Identity) -> Result<ClientConfig> {
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(B64.decode(&ctx.plan.peer_cert)?))?;
    let chain = vec![CertificateDer::from(B64.decode(&id.cert)?)];
    let key = PrivatePkcs8KeyDer::from(B64.decode(&id.key)?).into();
    let mut cfg = ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_root_certificates(roots)
    .with_client_auth_cert(chain, key)?;
    cfg.alpn_protocols = vec![alpn(ctx)];
    Ok(cfg)
}
async fn dial_h2(dst: SocketAddr, cfg: ClientConfig) -> Result<Channel> {
    Ok(Channel::H2(
        dial_tls(dst, TlsConnector::from(Arc::new(cfg))).await?,
    ))
}
pub async fn dial_tls(dst: SocketAddr, connector: TlsConnector) -> Result<crate::pool::Tls> {
    let sock = timeout(WAIT, TcpStream::connect(dst)).await??;
    sock.set_nodelay(true)?;
    let tls = timeout(WAIT, connector.connect("tunnel.internal".try_into()?, sock)).await??;
    ensure!(
        tls.get_ref().1.alpn_protocol().is_some(),
        "missing protocol"
    );
    Ok(Box::new(tls.into()))
}
pub fn validate(id: &Identity, plan: &crate::config::Plan) -> Result<()> {
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(B64.decode(&plan.peer_cert)?))?;
    let key = PrivatePkcs8KeyDer::from(B64.decode(&id.key)?).into();
    ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(vec![CertificateDer::from(B64.decode(&id.cert)?)], key)?;
    ensure!(id.cert != plan.peer_cert, "duplicate identity");
    Ok(())
}

pub fn server_config(ctx: &Ctx, id: &Identity) -> Result<ServerConfig> {
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(B64.decode(&ctx.plan.peer_cert)?))?;
    let chain = vec![CertificateDer::from(B64.decode(&id.cert)?)];
    let key = PrivatePkcs8KeyDer::from(B64.decode(&id.key)?).into();
    let verifier = WebPkiClientVerifier::builder_with_provider(
        Arc::new(roots),
        Arc::new(rustls::crypto::aws_lc_rs::default_provider()),
    )
    .build()?;
    let mut cfg = ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_client_cert_verifier(verifier)
    .with_single_cert(chain, key)?;
    cfg.alpn_protocols = vec![alpn(ctx)];
    Ok(cfg)
}

fn quic_config(ctx: &Ctx, cfg: ServerConfig) -> Result<quinn::ServerConfig> {
    let mut server = quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(cfg)?));
    server.transport_config(tuning(ctx)?);
    Ok(server)
}
pub async fn run_quic(
    ctx: Ctx,
    endpoint: Endpoint,
    mut active: quinn::Connection,
    id: &Identity,
) -> Result<()> {
    if !ctx.plan.server() {
        return crate::stream::quic(ctx, active).await;
    }
    let mut pending = JoinSet::new();
    let mut updates = ctx.routes.subscribe();
    loop {
        let session = crate::stream::quic(ctx.clone(), active.clone());
        tokio::pin!(session);
        loop {
            tokio::select! {
                result=&mut session=>return result,
                _=updates.changed()=>{
                    endpoint.set_server_config(Some(quic_config(&ctx,server_config(&ctx,id)?)?));
                    pending=JoinSet::new();
                }
                Some(req)=endpoint.accept(), if pending.len()<8=>{
                    if !req.remote_address_validated(){let _=req.retry();continue}
                    pending.spawn(async move{timeout(WAIT,req.into_future()).await});
                }
                Some(result)=pending.join_next(),if !pending.is_empty()=>{
                    if let Ok(Ok(Ok(next)))=result {
                        if next.close_reason().is_some(){continue;}
                        active.close(0u32.into(),b"peer restarted");
                        active=next;
                        ctx.stats.drops.fetch_add(1,std::sync::atomic::Ordering::Relaxed);
                        pending=JoinSet::new();
                        break;
                    }
                    ctx.error();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn enough_stream_credit_between_quinn_updates() {
        for n in 1..=4096 {
            let credit = super::stream_credit(n);
            assert!(credit - credit / 8 >= n);
        }
    }
}
