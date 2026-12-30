mod backend;
mod backpack;
mod config;
pub mod doctor;
mod enroll;
mod group;
mod link;
mod local;
mod managed;
mod panel;
mod pool;
mod quick;
mod state;
mod stream;
mod udp;
mod ws;
use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};
use config::{File, Identity, Map, Plan, Transport, save};
use state::Ctx;
use std::{
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::atomic::Ordering::Relaxed,
    time::Duration,
};
use uuid::Uuid;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[arg(long, default_value_t = 256, global = true)]
    limit: usize,
    #[arg(
        long,
        global = true,
        help = "Use one Tokio worker and smaller per-link flow control windows"
    )]
    lean: bool,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}
#[derive(Subcommand)]
enum Cmd {
    #[command(about = "Open the Persian setup and management menu")]
    Menu,
    #[command(about = "Connect this node to Gozar and enable automatic CLI enrollment")]
    Panel(panel::Setup),
    #[command(about = "Hand an existing local quick profile over to Gozar on both nodes")]
    Adopt {
        name: String,
        #[arg(long)]
        dir: Option<PathBuf>,
        #[arg(long)]
        yes: bool,
    },
    #[command(about = "Run the shared Gozar controller for CLI tunnels")]
    Controller {
        #[arg(long)]
        dir: Option<PathBuf>,
        #[arg(long)]
        state_dir: Option<PathBuf>,
    },
    #[command(about = "Create a tunnel on this server and print a one-time link")]
    Create(quick::Create),
    Rollout {
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    #[command(
        visible_alias = "join",
        about = "Apply a private setup link from the other server"
    )]
    Addtunnel(quick::Add),
    #[command(
        visible_alias = "list",
        about = "List standalone quick tunnels and systemd state"
    )]
    Status {
        name: Option<String>,
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    #[command(about = "Enable and start a saved quick tunnel")]
    Start { name: String },
    #[command(about = "Stop and disable a saved quick tunnel")]
    Stop { name: String },
    #[command(about = "Restart a saved quick tunnel")]
    Restart { name: String },
    #[command(about = "Show recent service logs")]
    Logs { name: String },
    #[command(about = "Disable a quick tunnel and retain a private backup")]
    Archive { name: String },
    #[command(about = "Interactive setup for a pair of nodes")]
    Wizard,
    #[command(about = "Create two private configuration files for a standalone tunnel")]
    Pair {
        #[arg(long, required = true)]
        endpoint: Vec<SocketAddr>,
        #[arg(long = "map", required = true, value_name = "tcp:LISTEN:TARGET")]
        maps: Vec<Map>,
        #[arg(long, value_enum, default_value = "auto")]
        transport: Transport,
        #[arg(long,default_value_t=0,value_parser=clap::value_parser!(u8).range(0..=8),help="Maximum mux lanes or TCP spare sockets (0 = transport default)")]
        pool: u8,
        #[arg(long)]
        direct: bool,
        #[arg(long, default_value = "127.0.0.1")]
        bind: IpAddr,
        #[arg(long, default_value = ".")]
        out: PathBuf,
    },
    #[command(about = "Run one standalone node")]
    Run {
        file: PathBuf,
        #[arg(long, hide = true)]
        status_file: Option<PathBuf>,
    },
    #[command(about = "Validate a standalone configuration")]
    Check { file: PathBuf },
    #[command(about = "Diagnose configuration, endpoints and TCP path health")]
    Doctor {
        #[arg(long)]
        file: Option<PathBuf>,
        #[arg(long)]
        target: Option<String>,
        #[arg(long, default_value_t = 15)]
        attempts: u32,
        #[arg(long, default_value_t = 1000)]
        timeout_ms: u64,
        #[arg(long)]
        json: bool,
    },
    #[command(about = "Synchronize tunnels with Gozar")]
    Agent(managed::Args),
}

async fn supervise(ctx: Ctx, id: Identity) {
    if ctx.plan.pooled() {
        loop {
            if let Err(e) = pool::run(ctx.clone(), id.clone()).await {
                ctx.error();
                eprintln!("{} pool unavailable: {e}", ctx.plan.id);
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
    let mut turn = 0usize;
    let mut delay = 1u64;
    let mut updates = ctx.routes.subscribe();
    let mut last_h2 = None;
    let mut failed = 0usize;
    loop {
        let index = if ctx.plan.server() {
            0
        } else {
            turn % ctx.plan.endpoints.len()
        };
        let prefer_h2 = last_h2 == Some(index);
        let channel = tokio::select! {
            _=updates.changed()=>continue,
            result=link::establish(&ctx,&id,index,prefer_h2)=>result
        };
        let result = match channel {
            Ok(channel) => {
                failed = 0;
                last_h2 = matches!(&channel, link::Channel::H2(_)).then_some(index);
                let start = std::time::Instant::now();
                let result = match channel {
                    link::Channel::H2(tls) if ctx.plan.transport == Transport::Wss => {
                        ws::serve(ctx.clone(), tls, None).await
                    }
                    link::Channel::H2(tls) => stream::h2(ctx.clone(), *tls, None).await,
                    link::Channel::Quic(endpoint, q) => {
                        link::run_quic(ctx.clone(), endpoint, q, &id).await
                    }
                };
                if start.elapsed().as_secs() > 4 {
                    delay = 1
                }
                result
            }
            Err(e) => {
                failed += 1;
                last_h2 = None;
                Err(e)
            }
        };
        if ctx.stats.link.swap(0, Relaxed) != 0 {
            ctx.stats.drops.fetch_add(1, Relaxed);
        }
        ctx.stats.lanes.store(0, Relaxed);
        ctx.stats.rtt.store(0, Relaxed);
        ctx.stats.smooth.store(0, Relaxed);
        ctx.stats.selected.store(false, Relaxed);
        let next = (failed == 0 && (ctx.plan.server() || delay == 1))
            || (!ctx.plan.server() && failed > 0 && failed < ctx.plan.endpoints.len());
        if let Err(e) = result {
            ctx.error();
            eprintln!(
                "{} {e}; retry in {}s",
                ctx.plan.id,
                if next { 0 } else { delay }
            )
        }
        turn = turn.wrapping_add(1);
        if next {
            if failed == 0 {
                if !ctx.plan.server() {
                    delay = 2;
                }
                tokio::time::sleep(Duration::from_millis(if ctx.plan.server() {
                    35
                } else {
                    150
                }))
                .await;
            }
            continue;
        }
        failed = 0;
        tokio::select! {_=tokio::time::sleep(Duration::from_secs(delay))=>{},_=updates.changed()=>{delay=1;continue}}
        delay = (delay * 2).min(15);
    }
}
pub(crate) fn load(path: PathBuf) -> Result<File> {
    let f: File = serde_json::from_slice(&std::fs::read(path)?)?;
    f.plan.validate()?;
    link::validate(&f.identity, &f.plan)?;
    Ok(f)
}
#[cfg(unix)]
async fn follow_file(ctx: &Ctx, id: &Identity, path: PathBuf) -> Result<()> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut changes = signal(SignalKind::hangup())?;
    while changes.recv().await.is_some() {
        match load(path.clone()) {
            Ok(file)
                if file.identity == *id
                    && file.bind == ctx.bind
                    && file.plan.revision == ctx.plan.revision
                    && ctx.reload(&file.plan) => {}
            Ok(_) => eprintln!("reload rejected: restart required for structural changes"),
            Err(e) => eprintln!("reload rejected: {e}"),
        }
    }
    Ok(())
}
#[cfg(not(unix))]
async fn follow_file(_: &Ctx, _: &Identity, _: PathBuf) -> Result<()> {
    std::future::pending().await
}
fn prompt(label: &str, initial: &str) -> Result<String> {
    use std::io::Write;
    eprint!("{label} [{initial}] › ");
    std::io::stderr().flush()?;
    let mut line = String::new();
    ensure!(std::io::stdin().read_line(&mut line)? > 0, "input closed");
    Ok(if line.trim().is_empty() {
        initial.to_owned()
    } else {
        line.trim().to_owned()
    })
}
fn wizard() -> Result<Cmd> {
    use clap::ValueEnum;
    let direction = prompt(
        "Which node dials? reverse (exit) or direct (ingress)",
        "reverse",
    )?;
    ensure!(
        matches!(direction.as_str(), "reverse" | "direct"),
        "expected reverse or direct"
    );
    let direct = direction == "direct";
    let address = prompt(
        if direct {
            "Exit link IP:port"
        } else {
            "Ingress link IP:port"
        },
        "127.0.0.1:7443",
    )?;
    let maps: Vec<Map> = prompt(
        "Mappings, space separated. tcp:port:a,b or rr:port:a,b or udp:port:a",
        "tcp:8080:8080",
    )?
    .replace(",tcp:", " tcp:")
    .replace(",udp:", " udp:")
    .replace(",rr:", " rr:")
    .split_whitespace()
    .map(|s| s.trim().parse())
    .collect::<Result<_>>()?;
    let transport = Transport::from_str(
        &prompt(
            "Transport: quic, h2, wss, tcp, tcpmux, auto",
            if maps.iter().any(|m| m.udp) {
                "quic"
            } else {
                "auto"
            },
        )?,
        true,
    )
    .map_err(anyhow::Error::msg)?;
    let bind = prompt("Ingress service bind IP", "127.0.0.1")?.parse()?;
    let out = PathBuf::from(prompt("Private output directory", "./pair")?);
    Ok(Cmd::Pair {
        endpoint: vec![address.parse()?],
        maps,
        transport,
        pool: 0,
        bind,
        direct,
        out,
    })
}
async fn execute(cli: Cli) -> Result<()> {
    ensure!((1..=4096).contains(&cli.limit), "limit must be 1..4096");
    let runtime = config::Runtime {
        lean: cli.lean,
        limit: cli.limit,
    };
    let cmd = match cli.cmd {
        None | Some(Cmd::Menu) => {
            let Some(cmd) = quick::menu()? else {
                return Ok(());
            };
            cmd
        }
        Some(cmd) => cmd,
    };
    let cmd = match cmd {
        Cmd::Wizard => wizard()?,
        Cmd::Create(opts) => match quick::create(opts, runtime).await? {
            Some(file) => Cmd::Run {
                file,
                status_file: None,
            },
            None => return Ok(()),
        },
        Cmd::Addtunnel(opts) => match quick::add(opts, runtime).await? {
            Some(file) => Cmd::Run {
                file,
                status_file: None,
            },
            None => return Ok(()),
        },
        other => other,
    };
    match cmd {
        Cmd::Menu | Cmd::Create(_) | Cmd::Addtunnel(_) | Cmd::Wizard => {
            anyhow::bail!("setup incomplete")
        }
        Cmd::Status { name, dir } => local::list(name.as_deref(), dir.as_deref())?,
        Cmd::Start { name } => local::control(&name, "start")?,
        Cmd::Stop { name } => local::control(&name, "stop")?,
        Cmd::Restart { name } => local::control(&name, "restart")?,
        Cmd::Logs { name } => local::control(&name, "logs")?,
        Cmd::Archive { name } => local::control(&name, "archive")?,
        Cmd::Pair {
            endpoint,
            maps,
            transport,
            pool,
            direct,
            bind,
            out,
        } => {
            let a = Identity::generate()?;
            let b = Identity::generate()?;
            let mut plan = Plan {
                id: Uuid::new_v4(),
                revision: Uuid::new_v4(),
                ingress: true,
                reverse: !direct,
                transport,
                endpoints: endpoint,
                maps,
                peer_cert: b.cert.clone(),
                group: String::new(),
                priority: 0,
                probe: 0,
                survey: false,
                compact: false,
                pool,
            };
            plan.validate()?;
            std::fs::create_dir_all(&out)?;
            ensure!(
                !out.join("exit.json").exists() && !out.join("ingress.json").exists(),
                "output files already exist"
            );
            let cert = a.cert.clone();
            save(
                &out.join("ingress.json"),
                &File {
                    identity: a,
                    runtime: None,
                    managed: false,
                    plan: plan.clone(),
                    bind,
                },
            )?;
            plan.ingress = false;
            plan.peer_cert = cert;
            save(
                &out.join("exit.json"),
                &File {
                    identity: b,
                    runtime: None,
                    managed: false,
                    plan,
                    bind,
                },
            )?;
            println!("Created ingress.json and exit.json. Keep each file private.");
        }
        Cmd::Check { file } => println!("{} valid", load(file)?.plan.id),
        Cmd::Doctor {
            file,
            target,
            attempts,
            timeout_ms,
            json,
        } => {
            let report = doctor::run(
                file.as_deref(),
                target.as_deref(),
                attempts,
                std::time::Duration::from_millis(timeout_ms),
            )
            .await;
            let text = if json {
                doctor::render_json(&report)?
            } else {
                doctor::render_text(&report)
            };
            println!("{text}");
            if report.has_failure() {
                std::process::exit(1);
            }
        }
        Cmd::Run { file, status_file } => {
            let path = file;
            let file = load(path.clone())?;
            ensure!(
                !file.managed,
                "این تانل تحت مدیریت گذر است. tht controller را اجرا کنید."
            );
            let ctx = Ctx::new(file.plan, file.bind, cli.limit, cli.lean);
            let report = async {
                loop {
                    let stats = ctx.stats.report(&ctx, 4);
                    if let Some(path) = &status_file {
                        if let Err(e) = local::update_status(path, &stats) {
                            eprintln!("status update failed: {e}");
                        }
                    } else {
                        println!("{}", stats);
                    }
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
            };
            tokio::select! {_=supervise(ctx.clone(),file.identity.clone())=>{},_=report=>{},res=follow_file(&ctx,&file.identity,path)=>res?}
        }
        Cmd::Adopt { name, dir, yes } => panel::adopt(&name, dir.as_deref(), yes)?,
        Cmd::Panel(setup) => panel::configure(setup, runtime).await?,
        Cmd::Rollout { dir } => panel::rollout(dir.as_deref()).await?,
        Cmd::Controller { dir, state_dir } => panel::run(dir.as_deref(), state_dir).await?,
        Cmd::Agent(args) => managed::run(args, cli.limit, cli.lean).await?,
    }
    Ok(())
}
fn main() -> Result<()> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let mut cli = Cli::parse();
    if let Some(Cmd::Run { file, .. }) = &cli.cmd
        && let Some(runtime) = load(file.clone())?.runtime
    {
        cli.lean |= runtime.lean;
        if cli.limit == 256 {
            cli.limit = runtime.limit;
        }
    }
    if let Some(Cmd::Controller { dir, .. }) = &cli.cmd {
        cli.lean |= panel::lean(dir.as_deref())?;
    }
    let mut builder = if cli.lean {
        tokio::runtime::Builder::new_current_thread()
    } else {
        let mut builder = tokio::runtime::Builder::new_multi_thread();
        builder.worker_threads(2);
        builder
    };
    builder.enable_all().build()?.block_on(async {
        tokio::select! {result=execute(cli)=>result,_=tokio::signal::ctrl_c()=>Ok(())}
    })
}
