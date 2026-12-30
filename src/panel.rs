use crate::{
    config::{self, Identity, Plan, Runtime},
    local, managed,
    quick::Options,
};
use anyhow::{Context, Result, ensure};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    net::IpAddr,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::watch;
use uuid::Uuid;

const SERVICE: &str = "thehole-controller.service";

#[derive(clap::Args, Default)]
pub struct Setup {
    #[arg(long)]
    url: Option<Url>,
    #[arg(long)]
    key_file: Option<PathBuf>,
    #[arg(long, help = "Reuse a previous Gozar agent identity file")]
    identity: Option<PathBuf>,
    #[arg(long)]
    dir: Option<PathBuf>,
    #[arg(long, conflicts_with = "save_only")]
    foreground: bool,
    #[arg(long)]
    save_only: bool,
    #[command(flatten)]
    extra: Extra,
}
#[derive(clap::Args, Default, Deserialize, Serialize, Clone)]
pub struct Extra {
    #[arg(long, value_delimiter = ',')]
    allow_listen: Vec<u16>,
    #[arg(long, value_delimiter = ',')]
    allow_target: Vec<u16>,
    #[arg(long, value_delimiter = ',')]
    allow_link: Vec<u16>,
    #[arg(long, value_delimiter = ',')]
    allow_peer: Vec<IpAddr>,
}
#[derive(Serialize, Deserialize, Clone)]
struct Settings {
    url: String,
    node: Uuid,
    key: String,
    identity: Identity,
    runtime: Runtime,
    extra: Extra,
}
fn settings(dir: &Path) -> Result<Settings> {
    serde_json::from_slice(&fs::read(dir.join(".gozar"))?)
        .context("تنظیمات گذر پیدا نشد یا نامعتبر است. tht panel را اجرا کنید.")
}
fn service_active() -> bool {
    local::systemctl()
        .args(["is-active", "--quiet", SERVICE])
        .status()
        .is_ok_and(|s| s.success())
}
pub fn enabled(dir: &Path, opts: &Options) -> Result<bool> {
    if opts.standalone || !dir.join(".gozar").try_exists()? {
        return Ok(false);
    }
    settings(dir)?;
    ensure!(
        !opts.foreground && !opts.save_only,
        "برای اجرای مستقیم یا ذخیرهٔ مستقل از --standalone هم استفاده کنید"
    );
    if opts.dir.is_none() && !service_active() {
        eprintln!(
            "عامل گذر در systemd فعال نیست. برای همگام‌سازی tht controller باید در حال اجرا باشد."
        );
    }
    Ok(true)
}
fn endpoint(base: &str) -> Result<Url> {
    let mut url = Url::parse(base)?;
    managed::validate_url(&url)?;
    url.set_path(&format!(
        "{}/api/v1/agent/tunnels/enroll",
        url.path().trim_end_matches('/')
    ));
    Ok(url)
}
#[derive(Deserialize)]
struct Receipt {
    node: Uuid,
    state: String,
}
async fn submit(
    client: &Client,
    url: &Url,
    key: &str,
    cert: &str,
    proposal: Option<&Value>,
) -> Result<Receipt> {
    let mut res = client
        .post(url.clone())
        .bearer_auth(key)
        .json(&json!({"cert":cert,"proposal":proposal}))
        .send()
        .await?;
    ensure!(
        res.status().is_success(),
        "Gozar {} · کلید نود، IP مجاز، هویت قبلی و تداخل پورت‌ها را بررسی کنید.",
        res.status()
    );
    let mut data = Vec::new();
    while let Some(chunk) = res.chunk().await? {
        ensure!(data.len() + chunk.len() <= 4096, "invalid enrollment reply");
        data.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&data).context("گذر را به نسخهٔ دارای ثبت CLI ارتقا دهید")
}
pub async fn configure(s: Setup, runtime: Runtime) -> Result<()> {
    let dir = local::directory(s.dir.as_deref())?;
    local::prepare(&dir, &format!("check-{}", Uuid::new_v4()))?;
    let path = dir.join(".gozar");
    let previous = if path.try_exists()? {
        Some(settings(&dir)?)
    } else {
        None
    };
    let url = match s.url {
        Some(v) => v,
        None => Url::parse(&crate::prompt("آدرس پنل گذر با https", "")?)?,
    };
    let dest = endpoint(url.as_str())?;
    let key = match s.key_file {
        Some(p) => fs::read_to_string(p)?.trim().to_owned(),
        None => local::read_secret("کلید اختصاصی نود گذر (مخفی) › ")?,
    };
    ensure!(
        key.starts_with("dv_live_") && key.len() <= 512,
        "کلید نود گذر معتبر نیست"
    );
    let identity = match (s.identity, previous.as_ref()) {
        (Some(p), _) => serde_json::from_slice(&fs::read(p)?)?,
        (_, Some(cfg)) => cfg.identity.clone(),
        _ => Identity::generate()?,
    };
    let receipt = submit(&managed::client()?, &dest, &key, &identity.cert, None).await?;
    ensure!(
        receipt.state == "ready" && !receipt.node.is_nil(),
        "invalid panel response"
    );
    ensure!(
        previous
            .as_ref()
            .is_none_or(|cfg| cfg.node == receipt.node && cfg.url == url.as_str()),
        "این مسیر برای نود دیگری تنظیم شده است"
    );
    let cfg = Settings {
        node: receipt.node,
        url: url.to_string(),
        key,
        identity,
        runtime,
        extra: s.extra,
    };
    let tmp = dir.join(format!(".gozar-{}", Uuid::new_v4()));
    config::save(&tmp, &cfg)?;
    fs::rename(tmp, &path)?;
    eprintln!(
        "✓  نود {} به گذر وصل شد. تانل‌های جدید با تأیید دو سمت ثبت می‌شوند.",
        receipt.node
    );
    if s.save_only {
        return Ok(());
    }
    if !s.foreground
        && s.dir.is_none()
        && local::systemctl()
            .args(["show", "--property=LoadState", "--value", SERVICE])
            .output()
            .is_ok_and(|o| o.stdout == b"loaded\n")
    {
        ensure!(
            local::systemctl()
                .args(["enable", SERVICE])
                .status()?
                .success()
                && local::systemctl()
                    .args(["restart", SERVICE])
                    .status()?
                    .success(),
            "systemd could not start the controller"
        );
        return Ok(());
    }
    eprintln!("عامل گذر در این ترمینال فعال می‌ماند. برای ساخت تانل یک ترمینال دیگر باز کنید.");
    run(Some(&dir), None).await
}

pub struct Grant {
    pub bind: IpAddr,
    pub runtime: Runtime,
    pub plan: Plan,
    proposal: Value,
}
impl Grant {
    pub fn allows(&self, p: &Plan, args: &managed::Args) -> bool {
        let g = &self.plan;
        p.validate().is_ok()
            && p.ingress == g.ingress
            && (p.endpoints[0].port() == g.endpoints[0].port()
                || args.allow_link.contains(&p.endpoints[0].port()))
            && (p.server()
                || p.endpoints.iter().all(|ip| {
                    g.endpoints.iter().any(|e| ip.ip() == e.ip())
                        || args.allow_peer.contains(&ip.ip())
                }))
            && p.maps.iter().all(|m| {
                if p.ingress {
                    g.maps
                        .iter()
                        .any(|a| a.listen == m.listen && a.udp == m.udp)
                        || args.allow_listen.contains(&m.listen)
                } else {
                    m.ports().all(|port| {
                        g.maps
                            .iter()
                            .any(|a| a.udp == m.udp && a.ports().any(|n| n == port))
                            || args.allow_target.contains(&port)
                    })
                }
            })
    }
}
type Grants = HashMap<Uuid, Grant>;
pub struct Controller {
    pub identity: Identity,
    pub key: String,
    pub grants: watch::Receiver<Grants>,
    pub state_dir: PathBuf,
}
fn read_grants(dir: &Path) -> Result<Grants> {
    let mut grants = Grants::new();
    for file in fs::read_dir(dir)? {
        let file = file?;
        let path = file.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") || !file.file_type()?.is_file()
        {
            continue;
        }
        let Some(name) = path.file_stem().and_then(|n| n.to_str()) else {
            continue;
        };
        if local::name_ok(name).is_err() {
            continue;
        }
        let Ok(profile) = crate::load(path.clone()) else {
            continue;
        };
        if !profile.managed {
            continue;
        }
        let Some(runtime) = profile.runtime else {
            continue;
        };
        ensure!((1..=4096).contains(&runtime.limit), "invalid profile limit");
        let p = profile.plan;
        let mut hash = Sha256::new();
        hash.update(p.revision.as_bytes());
        let cert = &profile.identity.cert;
        for side in if p.ingress {
            [cert, &p.peer_cert]
        } else {
            [&p.peer_cert, cert]
        } {
            hash.update(side.as_bytes());
        }
        let proof = format!("{:x}", hash.finalize());
        let mut proposal = json!({"name":name,"ingress":p.ingress,"settings":{"id":p.id,"proof":proof,"endpoints":p.endpoints,"reverse":p.reverse,"maps":p.maps,"transport":p.transport}});
        if p.pool != 0 {
            proposal["settings"]["pool"] = json!(p.pool);
        }
        grants.insert(
            p.id,
            Grant {
                bind: profile.bind,
                runtime,
                plan: p,
                proposal,
            },
        );
    }
    Ok(grants)
}
async fn register(
    dir: PathBuf,
    cfg: Settings,
    tx: watch::Sender<Grants>,
    client: Client,
    url: Url,
) {
    let mut done = HashSet::new();
    let mut last = None;
    loop {
        let modified = fs::metadata(&dir).and_then(|m| m.modified()).ok();
        if last.is_none() || modified != last {
            match read_grants(&dir) {
                Ok(grants) => {
                    last = modified;
                    tx.send_replace(grants);
                }
                Err(e) => {
                    eprintln!("profile read failed: {e}");
                    tx.send_replace(HashMap::new());
                }
            }
        }
        let pending: Vec<_> = tx
            .borrow()
            .iter()
            .filter(|(id, _)| !done.contains(*id))
            .map(|(&id, g)| (id, g.proposal.clone()))
            .collect();
        for (id, proposal) in pending {
            match submit(&client, &url, &cfg.key, &cfg.identity.cert, Some(&proposal)).await {
                Ok(r) if r.node == cfg.node && (r.state == "accepted" || r.state == "deleted") => {
                    eprintln!("Gozar {id} {}", r.state);
                    done.insert(id);
                }
                Ok(r) if r.node == cfg.node && r.state == "pending" => {}
                Ok(_) => eprintln!("unexpected Gozar node or receipt"),
                Err(e) => eprintln!("Gozar registration {id}: {e}"),
            }
        }
        if tx.is_closed() {
            return;
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}
pub async fn run(custom: Option<&Path>, state_dir: Option<PathBuf>) -> Result<()> {
    let dir = local::directory(custom)?;
    let cfg = settings(&dir)?;
    let url = endpoint(&cfg.url)?;
    let (tx, grants) = watch::channel(read_grants(&dir)?);
    let state_dir = state_dir.unwrap_or_else(|| dir.join(".live"));
    fs::create_dir_all(&state_dir)?;
    let controller = Controller {
        identity: cfg.identity.clone(),
        key: cfg.key.clone(),
        grants,
        state_dir,
    };
    let extra = cfg.extra.clone();
    let args = managed::Args {
        panel: Url::parse(&cfg.url)?,
        identity: PathBuf::new(),
        key_file: PathBuf::new(),
        bind: IpAddr::from([127, 0, 0, 1]),
        allow_peer: extra.allow_peer,
        allow_target: extra.allow_target,
        allow_listen: extra.allow_listen,
        allow_link: extra.allow_link,
        controller: Some(controller),
    };
    let runtime = cfg.runtime;
    let task = tokio::spawn(register(dir, cfg, tx, managed::client()?, url));
    let res = managed::run(args, runtime.limit, runtime.lean).await;
    task.abort();
    res
}
pub fn status(dir: &Path, custom: bool, id: Uuid) -> String {
    let mut path = dir.join(".live");
    if !custom && service_active() {
        let base = if local::root() {
            PathBuf::from("/run")
        } else {
            std::env::var_os("XDG_RUNTIME_DIR")
                .map(PathBuf::from)
                .unwrap_or_default()
        };
        path = base.join("thehole-controller");
    }
    let file = path.join("reports");
    let state = fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|m| m.elapsed().ok());
    if !state.is_some_and(|s| s.as_secs() < 20) {
        return "گزارش تازه‌ای از عامل نیست".into();
    }
    let data: Vec<Value> = fs::read(file)
        .ok()
        .and_then(|v| serde_json::from_slice(&v).ok())
        .unwrap_or_default();
    if let Some(item) = data.iter().find(|r| r["id"] == id.to_string()) {
        return format!(
            "{} · {} sessions · RTT {:.1} ms",
            item["status"].as_str().unwrap_or("?"),
            item["active"].as_u64().unwrap_or(0),
            item["rtt_us"].as_u64().unwrap_or(0) as f64 / 1000.
        );
    }
    "در انتظار تأیید دو سمت یا غیرفعال در گذر".into()
}

pub fn lean(custom: Option<&Path>) -> Result<bool> {
    Ok(settings(&local::directory(custom)?)?.runtime.lean)
}

pub fn adopt(name: &str, custom: Option<&Path>, yes: bool) -> Result<()> {
    local::name_ok(name)?;
    let dir = local::directory(custom)?;
    settings(&dir)?;
    let path = dir.join(format!("{name}.json"));
    let mut file = crate::load(path.clone())?;
    ensure!(!file.managed, "این تانل قبلاً به گذر سپرده شده است.");
    ensure!(
        file.runtime.is_some(),
        "فقط پروفایل‌های ساخته‌شده با create و addtunnel پشتیبانی می‌شوند"
    );
    local::preview(
        name,
        file.plan.ingress,
        file.bind,
        file.plan.transport,
        file.plan.endpoints[0],
        &file.plan.maps,
    );
    eprintln!("انتقال به گذر اجرای مستقل را متوقف می‌کند. این دستور را روی هر دو سمت بزنید.");
    if !yes && !local::yes()? {
        return Ok(());
    }
    if custom.is_none() && local::available() {
        ensure!(service_active(), "ابتدا عامل گذر را راه‌اندازی کنید.");
        local::control(name, "stop")?;
    }
    let backup = dir.join(format!("{name}.{}.bak", Uuid::new_v4()));
    fs::hard_link(&path, &backup)?;
    file.managed = true;
    let tmp = dir.join(format!("{}.pending", Uuid::new_v4()));
    config::save(&tmp, &file)?;
    fs::rename(tmp, &path)?;
    eprintln!("✓  {name} · Gozar · پشتیبان خصوصی  {}", backup.display());
    Ok(())
}

#[derive(Deserialize)]
struct Change {
    target: Option<String>,
    request: Option<Uuid>,
}
fn release(path: &Path) -> Result<String> {
    ensure!(
        path.symlink_metadata()?.file_type().is_file(),
        "invalid staged file"
    );
    let out = std::process::Command::new(path).arg("--version").output()?;
    ensure!(out.status.success(), "version check failed");
    let version = std::str::from_utf8(&out.stdout)?
        .trim()
        .strip_prefix("thehole-tunnel ")
        .context("invalid release")?;
    ensure!(matches!(version, "0.6.0" | "0.7.0"), "incompatible release");
    Ok(version.to_owned())
}
fn activate(store: &Path, file: &Path) -> Result<()> {
    let next = store.join(format!(".switch-{}", Uuid::new_v4()));
    fs::hard_link(file, &next)?;
    if let Err(e) = fs::rename(&next, store.join("tht")) {
        let _ = fs::remove_file(next);
        return Err(e.into());
    }
    Ok(())
}
async fn restart_controller() -> bool {
    if !local::systemctl()
        .args(["restart", SERVICE])
        .status()
        .is_ok_and(|s| s.success())
    {
        return false;
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    service_active()
}
pub async fn rollout(dir: Option<&Path>) -> Result<()> {
    let settings = settings(&local::directory(dir)?)?;
    let exe = std::env::current_exe()?;
    let store = exe.parent().context("missing install directory")?;
    let lock = fs::File::create(store.join(".switch.lock"))?;
    lock.try_lock()?;
    let current = store.join("tht");
    let latest = store.join("tht.release");
    let older = store.join("tht.previous");
    let active = release(&current)?;
    let newest = release(&latest)?;
    let previous = if older.try_exists()? {
        Some(release(&older)?)
    } else {
        None
    };
    ensure!(
        active == newest || previous.as_ref() == Some(&active),
        "unknown running slot"
    );
    let mut url = Url::parse(&settings.url)?;
    managed::validate_url(&url)?;
    url.set_path(&format!(
        "{}/api/v1/agent/tunnels/releases",
        url.path().trim_end_matches('/')
    ));
    let client = managed::client()?;
    let send = |tag: &str, request: Option<Uuid>, result: &str| {
        client.post(url.clone()).bearer_auth(&settings.key)
         .json(&json!({"cert":settings.identity.cert,"current":tag,"latest":newest,"previous":previous,"request":request,"result":result})).send()
    };
    let res = send(&active, None, "").await?.error_for_status()?;
    ensure!(
        res.content_length().is_some_and(|n| n < 1024),
        "invalid release response"
    );
    let change: Change = serde_json::from_slice(&res.bytes().await?)?;
    let (Some(target), Some(request)) = (change.target, change.request) else {
        return Ok(());
    };
    let (slot, restore) = if target == newest && previous.as_ref() == Some(&active) {
        (&latest, &older)
    } else if previous.as_ref() == Some(&target) && active == newest {
        (&older, &latest)
    } else {
        return Ok(());
    };
    ensure!(
        release(slot)? == target && release(restore)? == active,
        "staged versions changed"
    );
    activate(store, slot)?;
    let (tag, result) = if restart_controller().await {
        (target, "applied")
    } else {
        activate(store, restore)?;
        let ok = restart_controller().await;
        (active, if ok { "restored" } else { "failed" })
    };
    send(&tag, Some(request), result)
        .await?
        .error_for_status()?;
    Ok(())
}
