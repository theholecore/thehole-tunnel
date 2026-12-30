use crate::{
    config::{Identity, Plan, save},
    state::Ctx,
    supervise,
};
use anyhow::{Context, Result, ensure};
use reqwest::{Client, Url};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    path::PathBuf,
    time::{Duration, Instant},
};
use tokio::task::JoinHandle;
use uuid::Uuid;

#[derive(clap::Args)]
pub struct Args {
    #[arg(long)]
    pub panel: Url,
    #[arg(long)]
    pub key_file: PathBuf,
    #[arg(long, default_value = "identity.json")]
    pub identity: PathBuf,
    #[arg(long, default_value = "127.0.0.1")]
    pub bind: IpAddr,
    #[arg(long, value_delimiter = ',')]
    pub allow_listen: Vec<u16>,
    #[arg(long, value_delimiter = ',')]
    pub allow_target: Vec<u16>,
    #[arg(long, value_delimiter = ',')]
    pub allow_link: Vec<u16>,
    #[arg(long, value_delimiter = ',')]
    pub allow_peer: Vec<IpAddr>,
    #[arg(skip)]
    pub controller: Option<crate::panel::Controller>,
}
impl Args {
    fn approved(&self, p: &Plan) -> bool {
        if let Some(ctrl) = &self.controller
            && let Some(grant) = ctrl.grants.borrow().get(&p.id)
        {
            return grant.allows(p, self);
        }
        p.validate().is_ok()
            && self.allow_link.contains(&p.endpoints[0].port())
            && (p.server()
                || p.endpoints
                    .iter()
                    .all(|e| self.allow_peer.contains(&e.ip())))
            && p.maps.iter().all(|m| {
                if p.ingress {
                    self.allow_listen.contains(&m.listen)
                } else {
                    m.ports().all(|p| self.allow_target.contains(&p))
                }
            })
    }
}
struct Running {
    ctx: Ctx,
    task: JoinHandle<()>,
}
impl Drop for Running {
    fn drop(&mut self) {
        self.task.abort();
    }
}
async fn sync(
    client: &Client,
    args: &Args,
    id: &Identity,
    reports: &[Value],
) -> Result<(Vec<Plan>, u8)> {
    let key = if let Some(ctrl) = &args.controller {
        ctrl.key.clone()
    } else {
        std::fs::read_to_string(&args.key_file)?
    };
    ensure!(
        key.trim().starts_with("dv_live_"),
        "expected a Gozar node key file"
    );
    let mut res = client
        .post(args.panel.clone())
        .header("x-tunnel-version", "3")
        .header("x-tunnel-features", "4")
        .header("x-tunnel-agent", env!("CARGO_PKG_VERSION"))
        .bearer_auth(key.trim())
        .json(&json!({"cert":id.cert,"reports":reports}))
        .send()
        .await?;
    ensure!(res.status().is_success(), "Gozar returned {}", res.status());
    let extended = res
        .headers()
        .get("x-tunnel-version")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u8>().ok())
        .unwrap_or(1);
    let mut buf = Vec::new();
    while let Some(b) = res.chunk().await? {
        ensure!(buf.len() + b.len() <= 1024 * 1024, "oversized plan");
        buf.extend_from_slice(&b);
    }
    let plans: Vec<Plan> = serde_json::from_slice(&buf)?;
    let ids: HashSet<_> = plans.iter().map(|p| p.id).collect();
    ensure!(
        ids.len() == plans.len() && plans.len() <= 64,
        "invalid plan count"
    );
    Ok((plans, extended))
}
pub fn validate_url(url: &Url) -> Result<()> {
    ensure!(
        url.scheme() == "https"
            || (url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))),
        "HTTPS required outside loopback"
    );
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "provide the panel URL without credentials or query"
    );
    Ok(())
}
pub fn client() -> Result<Client> {
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    Ok(client)
}
pub async fn run(mut args: Args, limit: usize, lean: bool) -> Result<()> {
    let url = &mut args.panel;
    validate_url(url)?;
    url.set_path(&format!(
        "{}/api/v1/agent/tunnels",
        url.path().trim_end_matches('/')
    ));
    let client = client()?;
    let id: Identity = if let Some(ctrl) = &args.controller {
        ctrl.identity.clone()
    } else {
        if !args.identity.exists() {
            save(&args.identity, &Identity::generate()?)?
        }

        serde_json::from_slice(&std::fs::read(&args.identity)?).context("invalid node identity")?
    };
    let mut running = HashMap::<Uuid, Running>::new();
    let mut blocked = Vec::new();
    let mut last = Instant::now();
    let mut extended = 1;
    let mut cpu_sample: Option<(Instant, f64)> = None;
    let mut groups = HashMap::<(String, Vec<u16>), std::sync::Weak<crate::group::Group>>::new();
    loop {
        let mut reports: Vec<_> = running
            .values()
            .map(|r| r.ctx.stats.report(&r.ctx, extended))
            .collect();
        if extended >= 3 && !reports.is_empty() {
            let rss = std::fs::read_to_string("/proc/self/status")
                .ok()
                .and_then(|s| {
                    s.lines()
                        .find(|l| l.starts_with("VmRSS:"))
                        .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
                });
            let fd = std::fs::read_dir("/proc/self/fd")
                .ok()
                .map(|dir| dir.count().saturating_sub(1));
            let cpu = rustix::time::clock_gettime(rustix::time::ClockId::ProcessCPUTime);
            let seconds = cpu.tv_sec as f64 + (cpu.tv_nsec as f64 / 1e9);
            let usage = cpu_sample
                .replace((Instant::now(), seconds))
                .map(|(at, previous)| {
                    ((seconds - previous) * 1000.0 / at.elapsed().as_secs_f64().max(0.001)).round()
                        as u64
                });
            for r in &mut reports {
                if extended >= 4 {
                    r["agent_cpu_milli"] = json!(usage);
                }
                r["rss_kib"] = json!(rss);
                r["fds"] = json!(fd);
            }
        }
        reports.extend_from_slice(&blocked);
        let request = sync(&client, &args, &id, &reports);
        let response = if running.is_empty() {
            request.await
        } else {
            tokio::select! {
                result=request=>result,
                _=tokio::time::sleep_until((last+Duration::from_secs(60)).into())=>{
                    running.clear();
                    eprintln!("policy expired; stopped tunnels");
                    continue;
                }
            }
        };
        match response {
            Ok((plans, version2)) => {
                extended = version2;
                last = Instant::now();
                if let Some(ctrl) = &args.controller
                    && let Err(e) = crate::local::update_status(
                        &ctrl.state_dir.join("reports"),
                        &json!(reports),
                    )
                {
                    eprintln!("status update failed: {e}");
                }
                let expired = running
                    .iter()
                    .filter_map(|(key, r)| {
                        let keep = !r.task.is_finished()
                            && plans
                                .iter()
                                .any(|p| p.id == *key && args.approved(p) && r.ctx.reload(p));
                        (!keep).then_some(*key)
                    })
                    .collect::<Vec<_>>();
                for key in expired {
                    if let Some(mut r) = running.remove(&key) {
                        r.task.abort();
                        let _ = (&mut r.task).await;
                    }
                }
                groups.retain(|_, g| g.strong_count() > 0);
                blocked.clear();
                for plan in plans {
                    if running.contains_key(&plan.id) {
                        continue;
                    }
                    if !args.approved(&plan) || crate::link::validate(&id, &plan).is_err() {
                        eprintln!(
                            "{} denied: check local port, peer and certificate policy",
                            plan.id
                        );
                        blocked
                            .push(json!({"id":plan.id,"revision":plan.revision,"status":"denied"}));
                        continue;
                    }
                    let (bind, cap, small) = args
                        .controller
                        .as_ref()
                        .and_then(|ctrl| {
                            ctrl.grants.borrow().get(&plan.id).map(|g| {
                                (g.bind, g.runtime.limit.min(limit), g.runtime.lean || lean)
                            })
                        })
                        .unwrap_or((args.bind, limit, lean));
                    let mut ctx = Ctx::new(plan, bind, cap, small);
                    if ctx.plan.ingress && !ctx.plan.group.is_empty() {
                        let key = (
                            ctx.plan.group.clone(),
                            ctx.plan.maps.iter().map(|m| m.listen).collect(),
                        );
                        let group = groups
                            .get(&key)
                            .and_then(|g| g.upgrade())
                            .unwrap_or_default();
                        groups.insert(key, std::sync::Arc::downgrade(&group));
                        ctx.group = Some(group);
                    }
                    let task = tokio::spawn(supervise(ctx.clone(), id.clone()));
                    running.insert(ctx.plan.id, Running { ctx, task });
                }
            }
            Err(e) => {
                extended = 1;
                eprintln!("panel sync failed: {e}");
                if last.elapsed() >= Duration::from_secs(60) {
                    running.clear()
                }
            }
        }
        let sleep = if running.is_empty() {
            Duration::from_secs(5)
        } else {
            Duration::from_secs(5).min(Duration::from_secs(60).saturating_sub(last.elapsed()))
        };
        tokio::time::sleep(sleep).await;
    }
}
