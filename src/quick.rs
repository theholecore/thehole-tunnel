use crate::{
    Cmd,
    config::{File, Identity, Map, Plan, Runtime, Transport},
    enroll, local, prompt,
};
use anyhow::{Context, Result, bail};
use clap::{Args, ValueEnum};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use tokio::net::{TcpListener, UdpSocket};
use uuid::Uuid;

#[derive(Args, Default)]
pub struct Options {
    #[arg(long, help = "Local profile name. Defaults to the name in the link")]
    pub name: Option<String>,
    #[arg(long, help = "Local ingress service address. Defaults to 127.0.0.1")]
    pub bind: Option<IpAddr>,
    #[arg(long, help = "Stay in this terminal instead of starting systemd")]
    pub foreground: bool,
    #[arg(
        long,
        conflicts_with = "foreground",
        help = "Save the profile without starting the data service"
    )]
    pub save_only: bool,
    #[arg(long, help = "Keep this tunnel outside the configured Gozar panel")]
    pub standalone: bool,
    #[arg(long, help = "Private directory for foreground or save-only use")]
    pub dir: Option<PathBuf>,
}

#[derive(Args, Default)]
pub struct Create {
    #[command(flatten)]
    pub local: Options,
    #[arg(
        long,
        help = "Reachable IP[:PORT] of this first server. Default port 7443"
    )]
    pub endpoint: Option<String>,
    #[arg(
        long = "map",
        value_name = "8080:9000",
        help = "PORT, LISTEN:TARGET, tcp:..., udp:... or rr:..."
    )]
    pub maps: Vec<String>,
    #[arg(long, value_enum)]
    pub transport: Option<Transport>,
    #[arg(long,default_value_t=0,value_parser=clap::value_parser!(u8).range(0..=8),help="Maximum mux lanes or TCP spare sockets (0 = transport default)")]
    pub pool: u8,
    #[arg(long, help = "Create on the exit server instead of the ingress")]
    pub direct: bool,
    #[arg(long,default_value_t=600,value_parser=clap::value_parser!(u64).range(1..=1800))]
    pub ttl: u64,
}

#[derive(Args, Default)]
pub struct Add {
    #[command(flatten)]
    pub local: Options,
    #[arg(help = "thehole:// link. Omit to paste privately or read from stdin")]
    pub link: Option<String>,
    #[arg(
        long,
        help = "Approve the displayed service mappings without prompting"
    )]
    pub yes: bool,
    #[arg(
        long,
        help = "Translate BackPack port mappings into a new native TheHole link on the first server"
    )]
    pub migrate: bool,
    #[arg(
        long,
        conflicts_with = "migrate",
        help = "Preview a BackPack link without saving or starting a tunnel"
    )]
    pub inspect: bool,
    #[arg(long, help = "Override the original BackPack listener when migrating")]
    pub endpoint: Option<String>,
    #[arg(long, value_enum, help = "New TheHole transport for migration")]
    pub transport: Option<Transport>,
    #[arg(long,default_value_t=0,value_parser=clap::value_parser!(u8).range(0..=8),help="Maximum mux lanes or TCP spare sockets (0 = transport default)")]
    pub pool: u8,
}

fn address(text: &str) -> Result<SocketAddr> {
    let s = text.trim();
    if let Ok(ip) = s.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, 7443));
    }
    s.parse()
        .context("یک IP یا IP:PORT معتبر وارد کنید. برای IPv6 از [IP]:PORT استفاده کنید.")
}

fn maps(lines: &[String]) -> Result<Vec<Map>> {
    lines
        .iter()
        .flat_map(|line| line.split_whitespace())
        .map(|s| {
            if let Ok(n) = s.parse::<u16>() {
                format!("tcp:{n}:{n}").parse()
            } else if s.matches(':').count() == 1 {
                format!("tcp:{s}").parse()
            } else {
                s.parse()
            }
        })
        .collect()
}

pub async fn check_ports(file: &File) -> Result<()> {
    if file.plan.ingress {
        for m in &file.plan.maps {
            let addr = SocketAddr::new(file.bind, m.listen);
            let why = || format!("آدرس یا پورت ورودی آزاد نیست  {addr}");
            if m.udp {
                UdpSocket::bind(addr).await.with_context(why)?;
            } else {
                TcpListener::bind(addr).await.with_context(why)?;
            }
        }
    }
    if file.plan.server() && matches!(file.plan.transport, Transport::Quic | Transport::Auto) {
        let e = file.plan.endpoints[0];
        let ip = if e.ip().is_loopback() {
            e.ip()
        } else if e.is_ipv4() {
            IpAddr::from([0, 0, 0, 0])
        } else {
            IpAddr::from([0; 16])
        };
        UdpSocket::bind((ip, e.port()))
            .await
            .context("پورت UDP لینک آزاد نیست. در شبکهٔ فقط TCP روش h2 را انتخاب کنید.")?;
    }
    Ok(())
}

pub async fn create(mut options: Create, runtime: Runtime) -> Result<Option<PathBuf>> {
    let interactive = options.endpoint.is_none();
    let direct = if interactive && !options.direct {
        match prompt(
            "۱  معکوس، شروع از ورودی ایران    ۲  مستقیم، شروع از مقصد خارج",
            "1",
        )?
        .as_str()
        {
            "1" | "۱" => false,
            "2" | "۲" => true,
            _ => bail!("گزینه نامعتبر است"),
        }
    } else {
        options.direct
    };
    let label = if direct {
        "IP سرور مقصد (خارج) و پورت لینک"
    } else {
        "IP سرور ورودی (ایران) و پورت لینک"
    };
    let endpoint = address(&match options.endpoint {
        Some(e) => e,
        None => prompt(label, "")?,
    })?;
    if options.maps.is_empty() {
        options.maps.push(prompt(
            "پورت‌ها، نمونه 8080:9000 یا چند نگاشت با فاصله",
            "8080",
        )?);
    }
    let maps = maps(&options.maps)?;
    let transport = match options.transport {
        Some(t) => t,
        None if interactive => Transport::from_str(
            &prompt("روش ارتباط  auto / h2 / quic / wss / tcp / tcpmux", "auto")?,
            true,
        )
        .map_err(anyhow::Error::msg)?,
        None => Transport::Auto,
    };
    let default = format!("link-{}", endpoint.port());
    let name = match &options.local.name {
        Some(n) => n.clone(),
        None if interactive => prompt("نام تانل", &default)?,
        None => default,
    };
    let bind = match options.local.bind {
        Some(ip) => ip,
        None if interactive && !direct => prompt(
            "IP دسترسی به سرویس، برای دسترسی محلی Enter بزنید",
            "127.0.0.1",
        )?
        .parse()?,
        _ => IpAddr::from([127, 0, 0, 1]),
    };
    let dir = local::directory(options.local.dir.as_deref())?;
    let path = local::prepare(&dir, &name)?;
    let managed = crate::panel::enabled(&dir, &options.local)?;
    let plan = Plan {
        id: Uuid::new_v4(),
        revision: Uuid::new_v4(),
        ingress: !direct,
        reverse: !direct,
        endpoints: vec![endpoint],
        transport,
        maps,
        peer_cert: String::new(),
        priority: 0,
        group: String::new(),
        compact: false,
        pool: options.pool,
        probe: 0,
        survey: false,
    };
    plan.validate()?;
    let file = File {
        identity: Identity::generate()?,
        plan,
        bind,
        runtime: Some(runtime),
        managed,
    };
    check_ports(&file).await?;
    local::preview(&name, !direct, bind, transport, endpoint, &file.plan.maps);
    if endpoint.ip().is_loopback() {
        eprintln!("این لینک فقط برای آزمایش دو سمت روی همین دستگاه است.");
    }
    if interactive && !local::yes()? {
        return Ok(None);
    }
    enroll::host(name.clone(), &path, file, options.ttl).await?;
    finish(name, path, &options.local)
}

pub async fn add(mut options: Add, runtime: Runtime) -> Result<Option<PathBuf>> {
    let raw = match options.link.take() {
        Some(s) => s,
        None => local::read_link()?,
    };
    if raw.starts_with("backpack://") {
        return crate::backpack::import(&raw, options, runtime).await;
    }
    anyhow::ensure!(
        !options.inspect
            && !options.migrate
            && options.endpoint.is_none()
            && options.transport.is_none()
            && options.pool == 0,
        "گزینه‌های مهاجرت برای لینک BackPack هستند"
    );
    let dir = local::directory(options.local.dir.as_deref())?;
    let opts = enroll::Join {
        managed: crate::panel::enabled(&dir, &options.local)?,
        name: options.local.name.clone(),
        dir,
        bind: options
            .local
            .bind
            .unwrap_or_else(|| IpAddr::from([127, 0, 0, 1])),
        yes: options.yes,
        runtime,
    };
    let (name, path) = enroll::apply(&raw, opts).await?;
    finish(name, path, &options.local)
}

fn finish(name: String, path: PathBuf, opts: &Options) -> Result<Option<PathBuf>> {
    eprintln!("✓  تنظیمات {name} ذخیره شد  {}", path.display());
    if crate::load(path.clone())?.managed {
        eprintln!(
            "✓  ثبت خودکار در گذر فعال است. پس از تأیید هر دو نود، بخش تانل‌ها را بررسی کنید."
        );
        return Ok(None);
    }
    if opts.save_only {
        return Ok(None);
    }
    if !opts.foreground && opts.dir.is_none() && local::available() {
        local::control(&name, "start")?;
        eprintln!("وضعیت اتصال  →  tht status {name}");
        return Ok(None);
    }
    eprintln!("اجرای مستقیم در این ترمینال. توقف با Ctrl+C");
    Ok(Some(path))
}

pub fn menu() -> Result<Option<Cmd>> {
    loop {
        eprintln!(
            "\n  TheHole Tunnel  {}\n  ─────────────────────────────────────\n  1   ساخت تانل و لینک اتصال\n  2   وارد کردن لینک TheHole یا BackPack\n  3   فهرست و وضعیت تانل‌ها\n  4   شروع سرویس\n  5   توقف سرویس\n  6   راه‌اندازی مجدد\n  7   گزارش‌های اخیر\n  8   توقف و بایگانی\n  9   ساخت دستی دو فایل\n  10  اتصال این نود به گذر\n  11  انتقال پورت‌های BackPack به TheHole\n  12  انتقال تانل مستقل به گذر\n  0   خروج",
            env!("CARGO_PKG_VERSION")
        );
        let action = match prompt("انتخاب", "0")?.as_str() {
            "1" | "۱" => {
                return Ok(Some(Cmd::Create(Create {
                    ttl: 600,
                    ..Create::default()
                })));
            }
            "2" | "۲" => return Ok(Some(Cmd::Addtunnel(Add::default()))),
            "3" | "۳" => {
                local::list(None, None)?;
                continue;
            }
            "4" | "۴" => "start",
            "5" | "۵" => "stop",
            "6" | "۶" => "restart",
            "7" | "۷" => "logs",
            "8" | "۸" => "archive",
            "12" | "۱۲" => {
                return Ok(Some(Cmd::Adopt {
                    name: prompt("نام تانل", "")?,
                    dir: None,
                    yes: false,
                }));
            }
            "10" | "۱۰" => return Ok(Some(Cmd::Panel(crate::panel::Setup::default()))),
            "11" | "۱۱" => {
                return Ok(Some(Cmd::Addtunnel(Add {
                    migrate: true,
                    ..Default::default()
                })));
            }
            "9" | "۹" => return Ok(Some(Cmd::Wizard)),
            "0" | "۰" => return Ok(None),
            _ => {
                eprintln!("گزینهٔ نامعتبر");
                continue;
            }
        };
        let name = prompt("نام تانل", "")?;
        if action != "archive"
            || prompt("برای تأیید بایگانی نام تانل را دوباره بنویسید", "")? == name
        {
            local::control(&name, action)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quick_mappings_and_names() -> Result<()> {
        for bad in ["", "../test", "-u", "a/b", "a b", "a@b", ".."] {
            assert!(local::name_ok(bad).is_err());
        }
        let m = maps(&["8080 8081:90 udp:5000:6000 rr:8000:99,100".into()])?;
        assert_eq!(m.len(), 4);
        assert!(m[2].udp && m[3].balance);
        assert_eq!(address("127.0.0.1")?.port(), 7443);
        assert_eq!(address("[::1]:4500")?.port(), 4500);
        Ok(())
    }
}
