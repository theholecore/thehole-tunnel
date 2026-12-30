use crate::{
    config::{File, Identity, Plan},
    local::{self, Staged},
};
use anyhow::{Context, Result, bail, ensure};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as URL},
};
use rustls::{
    ClientConfig, RootCertStore, ServerConfig,
    pki_types::{CertificateDer, PrivatePkcs8KeyDer},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::Write,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::timeout,
};
use tokio_rustls::{TlsAcceptor, TlsConnector};

const PREFIX: &str = "thehole://v1/";
const MAGIC: &[u8] = b"TH-PAIR-1\n";
const STEP: Duration = Duration::from_secs(10);
const REVIEW: Duration = Duration::from_secs(180);
const LIMIT: usize = 32 * 1024;
const ALPN: &[u8] = b"thehole-pair/1";

fn now() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}

#[derive(Clone)]
struct Invite {
    endpoint: SocketAddr,
    pin: [u8; 32],
    token: [u8; 32],
    until: u64,
}

impl Invite {
    fn new(endpoint: SocketAddr, der: &[u8], ttl: u64) -> Result<Self> {
        let mut token = [0; 32];
        getrandom::fill(&mut token)
            .map_err(|_| anyhow::anyhow!("could not generate invitation"))?;
        Ok(Self {
            endpoint,
            pin: Sha256::digest(der).into(),
            token,
            until: now()?.checked_add(ttl).context("invalid expiry")?,
        })
    }
    fn encode(&self) -> String {
        let mut data = [0u8; 72];
        data[..32].copy_from_slice(&self.pin);
        data[32..64].copy_from_slice(&self.token);
        data[64..].copy_from_slice(&self.until.to_be_bytes());
        format!("{PREFIX}{}/{}", self.endpoint, URL.encode(data))
    }
    fn decode(text: &str) -> Result<Self> {
        let bad = || anyhow::anyhow!("لینک TheHole معتبر نیست. رشتهٔ کامل thehole:// را وارد کنید.");
        let (addr, payload) = text
            .trim()
            .strip_prefix(PREFIX)
            .and_then(|s| s.split_once('/'))
            .ok_or_else(bad)?;
        let endpoint: SocketAddr = addr.parse().map_err(|_| bad())?;
        ensure!(
            endpoint.port() > 0
                && !endpoint.ip().is_unspecified()
                && !endpoint.ip().is_multicast()
                && payload.len() == 96,
            "آدرس یا اندازهٔ لینک نامعتبر است"
        );
        let bytes = URL.decode(payload).map_err(|_| bad())?;
        ensure!(bytes.len() == 72, "invalid invitation");
        let inv = Self {
            endpoint,
            pin: bytes[..32].try_into()?,
            token: bytes[32..64].try_into()?,
            until: u64::from_be_bytes(bytes[64..].try_into()?),
        };
        ensure!(
            inv.until > now()?,
            "لینک منقضی شده است. ساعت دو سرور را بررسی و لینک جدید بسازید."
        );
        Ok(inv)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Offer {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    managed: bool,
    name: String,
    plan: Plan,
}

async fn send<S: AsyncWrite + Unpin>(s: &mut S, data: &[u8]) -> Result<()> {
    ensure!(
        !data.is_empty() && data.len() <= LIMIT,
        "invalid setup message"
    );
    s.write_u16(u16::try_from(data.len())?).await?;
    s.write_all(data).await?;
    s.flush().await?;
    Ok(())
}
async fn receive<S: AsyncRead + Unpin>(s: &mut S, max: usize) -> Result<Vec<u8>> {
    let n = usize::from(s.read_u16().await?);
    ensure!((1..=max).contains(&n), "invalid setup message length");
    let mut buf = vec![0; n];
    s.read_exact(&mut buf).await?;
    Ok(buf)
}

type Session = tokio_rustls::server::TlsStream<TcpStream>;

async fn candidate(
    mut sock: TcpStream,
    accept: TlsAcceptor,
    der: Arc<Vec<u8>>,
    token: [u8; 32],
    offer: Arc<Vec<u8>>,
) -> Result<(Session, String)> {
    let mut tls = timeout(STEP, async {
        sock.set_nodelay(true)?;
        let mut magic = [0; MAGIC.len()];
        sock.read_exact(&mut magic).await?;
        ensure!(magic == MAGIC, "unknown setup protocol");
        send(&mut sock, &der).await?;
        let mut tls = accept.accept(sock).await?;
        ensure!(
            tls.get_ref().1.alpn_protocol() == Some(ALPN),
            "incompatible setup protocol"
        );
        let mut supplied = [0; 32];
        tls.read_exact(&mut supplied).await?;
        ensure!(bool::from(token.ct_eq(&supplied)), "invalid invitation");
        send(&mut tls, &offer).await?;
        Ok::<_, anyhow::Error>(tls)
    })
    .await??;
    let cert = timeout(REVIEW, receive(&mut tls, 2048)).await??;
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(cert.clone()))?;
    ensure!(&cert != der.as_ref(), "duplicate identity");
    Ok((tls, B64.encode(cert)))
}

pub async fn host(name: String, path: &Path, mut file: File, ttl: u64) -> Result<()> {
    let endpoint = file.plan.endpoints[0];
    let local = if endpoint.ip().is_loopback() {
        endpoint
    } else if endpoint.is_ipv4() {
        SocketAddr::from(([0, 0, 0, 0], endpoint.port()))
    } else {
        SocketAddr::from(([0; 16], endpoint.port()))
    };
    let listener = TcpListener::bind(local)
        .await
        .with_context(|| format!("پورت راه‌اندازی TCP {local} در دسترس نیست"))?;
    let der = Arc::new(B64.decode(&file.identity.cert)?);
    let inv = Invite::new(endpoint, &der, ttl)?;
    let mut server = ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_no_client_auth()
    .with_single_cert(
        vec![CertificateDer::from(der.as_ref().clone())],
        PrivatePkcs8KeyDer::from(B64.decode(&file.identity.key)?).into(),
    )?;
    server.alpn_protocols = vec![ALPN.to_vec()];
    let acceptor = TlsAcceptor::from(Arc::new(server));
    let mut plan = file.plan.clone();
    plan.ingress = !plan.ingress;
    plan.peer_cert = file.identity.cert.clone();
    let offer = Arc::new(serde_json::to_vec(&Offer {
        name,
        plan,
        managed: file.managed,
    })?);
    ensure!(offer.len() <= LIMIT, "configuration too large");
    eprintln!("\nروی سرور دوم tht addtunnel را اجرا کنید و فقط خط زیر را وارد کنید.");
    eprintln!("لینک یک‌بارمصرف است. این پنجره تا اتصال باز بماند. مهلت {ttl} ثانیه.");
    println!("{}", inv.encode());
    std::io::stdout().flush()?;
    let mut pending = JoinSet::new();
    let expiry = tokio::time::sleep(Duration::from_secs(ttl));
    tokio::pin!(expiry);
    let (mut session, peer) = loop {
        tokio::select! {
            biased;
            _=&mut expiry=>bail!("مهلت لینک تمام شد. برای لینک جدید tht create را دوباره اجرا کنید."),
            Some(done)=pending.join_next(), if !pending.is_empty()=>{
                if let Ok(Ok(peer))=done {break peer;}
            }
            result=listener.accept(),if pending.len()<12=>{
                let (sock,_)=result?;
                pending.spawn(candidate(sock,acceptor.clone(),der.clone(),inv.token,offer.clone()));
            }
        }
    };
    drop(pending);
    drop(listener);
    file.plan.peer_cert = peer;
    crate::link::validate(&file.identity, &file.plan)?;
    Staged::new(path, &file)?.commit()?;
    let ack = timeout(STEP, async {
        session.write_all(b"OK").await?;
        session.flush().await
    })
    .await;
    if !matches!(ack, Ok(Ok(()))) {
        eprintln!("تنظیمات ذخیره شد اما تأیید به سمت دوم نرسید. وضعیت هر دو سمت را بررسی کنید.");
    }
    Ok(())
}

pub struct Join {
    pub managed: bool,
    pub name: Option<String>,
    pub bind: IpAddr,
    pub yes: bool,
    pub dir: PathBuf,
    pub runtime: crate::config::Runtime,
}
pub async fn apply(raw: &str, opts: Join) -> Result<(String, PathBuf)> {
    let inv = Invite::decode(raw)?;
    eprintln!("در حال اتصال برای راه‌اندازی  {}", inv.endpoint);
    let (mut tls, offer) = timeout(STEP, async {
        let mut sock = TcpStream::connect(inv.endpoint)
            .await
            .context("سرور اول در دسترس نیست. پورت TCP و اعتبار لینک را بررسی کنید")?;
        sock.set_nodelay(true)?;
        sock.write_all(MAGIC).await?;
        let der = receive(&mut sock, 2048).await?;
        ensure!(
            Sha256::digest(&der)[..] == inv.pin,
            "گواهی سرور با لینک همخوانی ندارد"
        );
        let cert = B64.encode(&der);
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from(der))?;
        let mut config = ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_root_certificates(roots)
        .with_no_client_auth();
        config.alpn_protocols = vec![ALPN.to_vec()];
        let mut tls = TlsConnector::from(Arc::new(config))
            .connect("tunnel.internal".try_into()?, sock)
            .await?;
        ensure!(
            tls.get_ref().1.alpn_protocol() == Some(ALPN),
            "invalid setup protocol"
        );
        tls.write_all(&inv.token).await?;
        tls.flush().await?;
        let msg = receive(&mut tls, LIMIT)
            .await
            .context("لینک تأیید نشد یا قبلاً استفاده شده است")?;
        let offer: Offer = serde_json::from_slice(&msg)
            .map_err(|_| anyhow::anyhow!("پیام راه‌اندازی نامعتبر است"))?;
        let plan = &offer.plan;
        plan.validate()?;
        ensure!(
            plan.peer_cert == cert
                && plan.endpoints == [inv.endpoint]
                && !plan.server()
                && plan.group.is_empty()
                && plan.probe == 0
                && !plan.id.is_nil()
                && !plan.revision.is_nil(),
            "تنظیمات لینک قابل قبول نیست"
        );
        Ok::<_, anyhow::Error>((tls, offer))
    })
    .await
    .context("زمان اتصال تمام شد. لینک فعال و پورت TCP را بررسی کنید.")??;
    ensure!(
        opts.managed == offer.managed,
        "برای اتصال به گذر ابتدا روی هر دو سمت tht panel را اجرا کنید. برای اجرای مستقل در هر دو سمت --standalone بدهید."
    );
    let name = opts.name.unwrap_or(offer.name);
    let path = local::prepare(&opts.dir, &name)?;
    let file = File {
        identity: Identity::generate()?,
        plan: offer.plan,
        bind: opts.bind,
        runtime: Some(opts.runtime),
        managed: opts.managed,
    };
    crate::link::validate(&file.identity, &file.plan)?;
    crate::quick::check_ports(&file).await?;
    local::preview(
        &name,
        file.plan.ingress,
        file.bind,
        file.plan.transport,
        inv.endpoint,
        &file.plan.maps,
    );
    if !opts.yes {
        ensure!(local::yes()?, "لغو شد. چیزی ذخیره نشد.");
    }
    ensure!(now()? < inv.until, "مهلت لینک تمام شد");
    let staged = Staged::new(&path, &file)?;
    timeout(STEP, async {
        send(&mut tls, &B64.decode(&file.identity.cert)?).await?;
        let mut response = [0; 2];
        tls.read_exact(&mut response).await?;
        ensure!(response == *b"OK", "setup was not confirmed");
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("مهلت تأیید تمام شد")??;
    staged.commit()?;
    Ok((name, path))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_invites() -> Result<()> {
        for addr in ["127.0.0.1:7443", "[::1]:7443"] {
            let mut inv = Invite::new(addr.parse()?, b"public", 600)?;
            let raw = inv.encode();
            assert!(raw.len() < 170);
            let d = Invite::decode(&raw)?;
            assert_eq!(d.endpoint, inv.endpoint);
            assert!(d.pin == inv.pin && d.token == inv.token);
            assert!(Invite::decode(&format!("{raw}x")).is_err());
            inv.until = 1;
            assert!(Invite::decode(&inv.encode()).is_err());
        }
        Ok(())
    }
}
