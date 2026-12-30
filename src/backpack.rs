use crate::{
    config::{Runtime, Transport},
    local,
    quick::{self, Add, Create},
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use num_bigint::BigUint;
use serde::Deserialize;
use std::{io::Read, net::IpAddr, path::PathBuf, process::Command};

const LIMIT: usize = 65536;
const WORDS: &[&str] = &[
    "reverse",
    "direct",
    "iran",
    "kharej",
    "tcp",
    "tcpmux",
    "stealth",
    "pck",
    "ws",
    "wss",
    "wsmux",
    "wssmux",
    "kcp",
    "quic",
    "udp",
    "xdi",
    "sni",
    "spoof",
    "gre",
    "balance",
    "turbo",
    "aggressive",
    "throughput",
    "ip6gre",
    "stealth+",
    "shadow",
    "scrap",
];
const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

#[derive(Default, Deserialize)]
#[serde(default)]
struct Link {
    k: String,
    f: String,
    n: String,
    t: String,
    tr: String,
    p: String,
    h: String,
    ka: String,
    po: String,
    u: bool,
    uo: bool,
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (data, rest) = self.0.split_at_checked(n).context("incomplete field")?;
        self.0 = rest;
        Ok(data)
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn integer(&mut self) -> Result<u64> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let next = self.byte()?;
            ensure!(shift < 63 || next <= 1, "integer overflow");
            value |= u64::from(next & 127) << shift;
            if next < 128 {
                return Ok(value);
            }
        }
        bail!("long integer")
    }
    fn string(&mut self) -> Result<String> {
        match self.byte()? {
            0 => {
                let n = usize::try_from(self.integer()?)?;
                Ok(std::str::from_utf8(self.take(n)?)?.to_owned())
            }
            1 => Ok(WORDS
                .get(usize::from(self.byte()?))
                .context("unknown dictionary word")?
                .to_string()),
            2 => Ok(std::net::Ipv4Addr::from(<[u8; 4]>::try_from(self.take(4)?)?).to_string()),
            3 => Ok(self.integer()?.to_string()),
            4 => {
                let len = self.byte()?;
                ensure!(len != 0, "empty base62");
                let max = BigUint::from(62u8).pow(u32::from(len));
                let width = usize::try_from(max.bits().div_ceil(8))?;
                let num = BigUint::from_bytes_be(self.take(width)?);
                ensure!(num < max, "bad base62");
                let digits = num.to_radix_be(62);
                let mut out = "a".repeat(usize::from(len) - digits.len());
                out.extend(
                    digits
                        .into_iter()
                        .map(|d| char::from(ALPHABET[usize::from(d)])),
                );
                Ok(out)
            }
            _ => bail!("unknown encoding"),
        }
    }
}

fn compact(data: &[u8]) -> Result<Link> {
    ensure!(data.len() > 3, "short payload");
    let (body, check) = data.split_at(data.len() - 3);
    ensure!(
        crc32fast::hash(body).to_be_bytes()[1..] == *check,
        "wrong checksum"
    );
    let mut r = Reader(body);
    let mut seen = [false; 67];
    let mut link = Link::default();
    while !r.0.is_empty() {
        let id = r.byte()?;
        let flag = seen.get_mut(usize::from(id)).context("newer format")?;
        ensure!(!*flag, "duplicate field");
        *flag = true;
        match id {
            0 => link.k = r.string()?,
            1 => link.f = r.string()?,
            2 => link.n = r.string()?,
            3 => link.t = r.string()?,
            4 => link.tr = r.string()?,
            7 => link.p = r.string()?,
            8 => link.h = r.string()?,
            10 => link.po = r.string()?,
            11 => link.u = true,
            54 => link.uo = true,
            66 => link.ka = r.string()?,
            12 | 13 | 16..=20 | 29 | 31 | 32 | 34 | 46 | 48..=50 | 60 => {
                r.integer()?;
            }
            21 => ensure!(r.byte()? <= 1, "invalid boolean"),
            26..=28 | 53 | 56 | 61 => {}
            30 | 33 => {
                let count = r.integer()?;
                ensure!(count <= 64, "long list");
                for _ in 0..count {
                    r.string()?;
                }
            }
            _ => {
                r.string()?;
            }
        }
    }
    Ok(link)
}
fn parse(raw: &str) -> Result<Link> {
    ensure!(raw.len() <= 98304, "oversized link");
    let (version, text) = raw
        .strip_prefix("backpack://")
        .and_then(|s| s.split_once('.'))
        .context("not a setup link")?;
    let data = URL_SAFE_NO_PAD.decode(text)?;
    ensure!(data.len() <= LIMIT, "oversized input");
    let l: Link = match version {
        "1" => {
            let mut plain = Vec::new();
            flate2::read::MultiGzDecoder::new(data.as_slice())
                .take((LIMIT + 1) as u64)
                .read_to_end(&mut plain)?;
            ensure!(plain.len() <= LIMIT, "oversized configuration");
            serde_json::from_slice(&plain)?
        }
        "2" => compact(&data)?,
        _ => bail!("unsupported version"),
    };
    ensure!(
        matches!(l.k.as_str(), "reverse" | "direct" | "awg" | "kernel") && !l.tr.is_empty(),
        "not a tunnel"
    );
    if l.k == "reverse" {
        ensure!(!l.t.is_empty(), "missing token");
    }
    for v in [&l.tr, &l.h, &l.p, &l.po, &l.f, &l.ka] {
        ensure!(
            v.len() <= 2048 && v.bytes().all(|c| c.is_ascii_graphic() || c == b' '),
            "unsafe fields"
        );
    }
    Ok(l)
}
fn range(s: &str) -> Result<std::ops::RangeInclusive<u16>> {
    let (a, b) = s.split_once('-').unwrap_or((s, s));
    let lo = a.parse::<u16>()?;
    let hi = b.parse::<u16>()?;
    ensure!(
        lo != 0 && hi >= lo && hi - lo < 32,
        "محدودهٔ پورت نامعتبر است یا از ظرفیت تانل بیشتر است"
    );
    Ok(lo..=hi)
}
fn mappings(l: &Link) -> Result<Vec<String>> {
    let mut maps = Vec::new();
    for spec in l.po.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let (a, b) = spec.split_once('=').unwrap_or((spec, spec));
        let b = b.trim().strip_prefix("127.0.0.1:").unwrap_or(b.trim());
        let src = range(a.trim())?;
        let dst = range(b)?;
        ensure!(
            src.len() == dst.len() || dst.len() == 1,
            "ناهماهنگی محدودهٔ پورت"
        );
        for (port, target) in src.zip(dst.cycle()) {
            if !l.uo {
                maps.push(format!("tcp:{port}:{target}"));
            }
            if l.u || l.uo {
                maps.push(format!("udp:{port}:{target}"));
            }
            ensure!(maps.len() <= 32, "حداکثر ۳۲ نگاشت در هر تانل");
        }
    }
    ensure!(!maps.is_empty(), "این لینک نگاشت پورت قابل انتقال ندارد");
    Ok(maps)
}
pub async fn import(raw: &str, mut options: Add, runtime: Runtime) -> Result<Option<PathBuf>> {
    let l = parse(raw).map_err(|_| {
        anyhow::anyhow!(
            "لینک راه‌اندازی BackPack نامعتبر، ناقص یا پشتیبانی‌نشده است. لینک تست پذیرفته نمی‌شود."
        )
    })?;
    eprintln!(
        "BackPack · {} · {} · {} · {}:{}\n{}",
        l.k, l.f, l.tr, l.h, l.p, l.po
    );
    if options.inspect {
        return Ok(None);
    }
    if options.migrate {
        ensure!(
            matches!(l.k.as_str(), "reverse" | "direct"),
            "این نوع رابط شبکه به نگاشت پورت تبدیل نمی‌شود"
        );
        let maps = mappings(&l)?;
        let direct = l.k == "direct";
        let host = if (l.f == "iran" && !direct) || (l.f == "kharej" && direct) {
            &l.h
        } else if direct {
            &l.ka
        } else {
            ""
        };
        let endpoint = match options.endpoint {
            Some(s) => s,
            None => {
                let ip = host
                    .parse::<IpAddr>()
                    .context("آدرس IP شنوندهٔ جدید را با --endpoint IP:PORT مشخص کنید")?;
                std::net::SocketAddr::new(ip, l.p.parse()?).to_string()
            }
        };
        if options.local.name.is_none() && local::name_ok(&l.n).is_ok() {
            options.local.name = Some(l.n);
        }
        eprintln!(
            "انتقال پورت‌ها به TheHole · {endpoint} · {:?} · {}\nکلید جدید ساخته می‌شود. در سمت دوم لینک تازه را وارد کنید.",
            options.transport.unwrap_or(Transport::Auto),
            maps.join(" ")
        );
        if !options.yes && !local::yes()? {
            return Ok(None);
        }
        return quick::create(
            Create {
                local: options.local,
                endpoint: Some(endpoint),
                maps,
                transport: options.transport,
                pool: options.pool,
                direct,
                ttl: 600,
            },
            runtime,
        )
        .await;
    }
    ensure!(
        options.endpoint.is_none()
            && options.transport.is_none()
            && options.pool == 0
            && !options.local.save_only
            && !options.local.foreground
            && options.local.dir.is_none()
            && options.local.bind.is_none(),
        "برای تبدیل به TheHole از --migrate استفاده کنید"
    );
    let mut cmd = Command::new("backpack");
    cmd.arg("addtunnel");
    if let Some(name) = options.local.name {
        local::name_ok(&name)?;
        cmd.args(["--name", &name]);
    }
    eprintln!(
        "موتور BackPack روی همین دستگاه سرویس را ایجاد یا به‌روز می‌کند. لینک موقتاً در آرگومان فرایند BackPack قرار می‌گیرد. برای مدیریت در گذر، --migrate را روی سمت سازنده اجرا کنید."
    );
    if !options.yes && !local::yes()? {
        return Ok(None);
    }
    let result=cmd.arg(raw).status().context("برای اتصال به همتای BackPack، برنامهٔ backpack باید نصب باشد. گزینهٔ --with-backpack نصاب یا --migrate برای انتقال هر دو سمت در دسترس است.")?;
    ensure!(result.success(), "BackPack نتوانست لینک را اعمال کند");
    Ok(None)
}
