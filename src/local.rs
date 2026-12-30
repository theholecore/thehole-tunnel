use crate::{
    config::{File, Map, Transport},
    load, prompt,
};
use anyhow::{Context, Result, bail, ensure};
use rustix::{
    process::geteuid,
    termios::{self, LocalModes, OptionalActions, SpecialCodeIndex},
};
use std::{
    fs,
    io::{self, BufRead, IsTerminal, Read, Write},
    net::{IpAddr, SocketAddr},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::Command,
};
use uuid::Uuid;

pub fn name_ok(name: &str) -> Result<()> {
    ensure!(
        (1..=48).contains(&name.len())
            && name.as_bytes()[0].is_ascii_alphanumeric()
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')),
        "نام باید با حرف لاتین یا عدد شروع شود و حداکثر ۴۸ نویسه باشد. خط تیره و زیرخط مجازند."
    );
    Ok(())
}

pub fn read_link() -> Result<String> {
    read_secret("لینک خصوصی را وارد کنید و Enter بزنید (مخفی) › ")
}
pub fn read_secret(label: &str) -> Result<String> {
    const MAX: usize = 98304;
    struct Restore(termios::Termios);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = termios::tcsetattr(io::stdin(), OptionalActions::Now, &self.0);
            eprintln!();
        }
    }
    let input = io::stdin();
    let mut line = String::new();
    if input.is_terminal() {
        let original = termios::tcgetattr(&input)?;
        let mut hidden = original.clone();
        hidden
            .local_modes
            .remove(LocalModes::ECHO | LocalModes::ECHONL | LocalModes::ISIG | LocalModes::ICANON);
        hidden.special_codes[SpecialCodeIndex::VMIN] = 1;
        hidden.special_codes[SpecialCodeIndex::VTIME] = 0;
        termios::tcsetattr(&input, OptionalActions::Now, &hidden)?;
        let _guard = Restore(original);
        eprint!("{label}");
        io::stderr().flush()?;
        // Keep consuming a long paste until Enter without growing the buffer.
        for b in input.lock().bytes() {
            match b? {
                b'\r' | b'\n' => break,
                3 | 4 => bail!("لغو شد."),
                _ if line.len() > MAX => continue,
                8 | 127 => {
                    line.pop();
                }
                21 => line.clear(),
                byte => line.push(char::from(byte)),
            }
        }
    } else {
        input.lock().take((MAX + 1) as u64).read_line(&mut line)?;
    }
    ensure!(
        !line.trim().is_empty() && line.len() <= MAX,
        "لینک وارد نشده یا بیش از حد بلند است"
    );
    Ok(line.trim().to_owned())
}

pub fn yes() -> Result<bool> {
    let s = prompt("ذخیره و راه‌اندازی؟ y/N", "n")?;
    Ok(matches!(
        s.to_ascii_lowercase().as_str(),
        "y" | "yes" | "بله" | "1" | "۱"
    ))
}

pub fn preview(
    name: &str,
    ingress: bool,
    bind: IpAddr,
    transport: Transport,
    addr: SocketAddr,
    maps: &[Map],
) {
    let side = if ingress { "ورودی" } else { "مقصد" };
    eprintln!("\n  {name}  ·  {side}  ·  {transport:?}  ·  {addr}");
    for m in maps {
        let proto = if m.udp { "UDP" } else { "TCP" };
        let list = m
            .ports()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .join(if m.balance { " / " } else { " → " });
        let local = if ingress {
            SocketAddr::new(bind, m.listen).to_string()
        } else {
            m.listen.to_string()
        };
        eprintln!("  {proto}  {local}  →  127.0.0.1:{list}");
    }
    if ingress && !bind.is_loopback() {
        eprintln!(
            "هشدار: پورت ورودی از شبکه قابل دسترسی خواهد بود. دسترسی را در فایروال محدود کنید."
        );
    }
}

pub fn root() -> bool {
    geteuid().is_root()
}

pub fn directory(custom: Option<&Path>) -> Result<PathBuf> {
    if let Some(dir) = custom {
        return Ok(dir.to_owned());
    }
    if root() {
        return Ok(PathBuf::from("/etc/thehole-tunnel/quick"));
    }
    let home = std::env::var_os("HOME").context("HOME is unset")?;
    Ok(PathBuf::from(home).join(".config/thehole-tunnel/quick"))
}

pub fn prepare(dir: &Path, name: &str) -> Result<PathBuf> {
    name_ok(name)?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let meta = fs::symlink_metadata(dir)?;
    ensure!(
        meta.is_dir() && meta.uid() == geteuid().as_raw() && meta.mode() & 0o077 == 0,
        "پوشهٔ تنظیمات باید خصوصی و متعلق به کاربر فعلی باشد. chmod 700 {}",
        dir.display()
    );
    let path = dir.join(format!("{name}.json"));
    ensure!(
        !path.try_exists()?,
        "نام {name} قبلاً ثبت شده. نام دیگری با --name انتخاب کنید."
    );
    Ok(path)
}

pub struct Staged {
    tmp: PathBuf,
    target: PathBuf,
}
impl Staged {
    pub fn new(target: &Path, file: &File) -> Result<Self> {
        let staged = Self {
            tmp: target.with_extension(format!("{}.pending", Uuid::new_v4())),
            target: target.to_owned(),
        };
        crate::config::save(&staged.tmp, file)?;
        Ok(staged)
    }
    pub fn commit(self) -> Result<()> {
        fs::hard_link(&self.tmp, &self.target)
            .context("save without overwriting existing tunnel")?;
        fs::File::open(self.target.parent().context("missing directory")?)?.sync_all()?;
        Ok(())
    }
}
impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.tmp);
    }
}

pub fn systemctl() -> Command {
    let mut c = Command::new("systemctl");
    if !root() {
        c.arg("--user");
    }
    c.arg("--no-pager");
    c
}
fn unit(name: &str) -> String {
    format!("thehole-quick@{name}.service")
}

pub fn available() -> bool {
    systemctl()
        .args(["show", "--property=LoadState", "--value", &unit("sample")])
        .output()
        .is_ok_and(|o| o.status.success() && o.stdout == b"loaded\n")
}

pub fn control(name: &str, action: &str) -> Result<()> {
    name_ok(name)?;
    let path = directory(None)?.join(format!("{name}.json"));
    ensure!(path.is_file(), "تانلی با نام {name} پیدا نشد");
    let managed = load(path.clone())?.managed;
    ensure!(
        !managed || action == "logs",
        "این تانل را از پنل گذر مدیریت کنید."
    );
    let unit = if managed {
        "thehole-controller.service".to_owned()
    } else {
        unit(name)
    };
    if action == "logs" {
        let mut command = Command::new("journalctl");
        if !root() {
            command.arg("--user");
        }
        return Err(command
            .args(["--no-pager", "-n", "35", "-u", &unit])
            .exec()
            .into());
    }
    let mut cmd = systemctl();
    match action {
        "start" => {
            cmd.args(["enable", "--now"]);
        }
        "stop" | "archive" => {
            cmd.args(["disable", "--now"]);
        }
        "restart" => {
            cmd.arg("restart");
        }
        _ => bail!("unknown service operation"),
    }
    ensure!(
        cmd.arg(unit).status()?.success(),
        "systemd نتوانست سرویس را تغییر دهد. برای بررسی از tht logs {name} استفاده کنید."
    );
    if action == "archive" {
        let backup = path.with_extension(format!("{}.bak", Uuid::new_v4()));
        fs::rename(&path, &backup)?;
        println!("نسخهٔ خصوصی بایگانی شد  {}", backup.display());
    } else {
        eprintln!("✓  {name}  ·  {action}");
    }
    Ok(())
}

fn state(name: &str) -> String {
    let mut base = if root() {
        PathBuf::from("/run")
    } else if let Some(r) = std::env::var_os("XDG_RUNTIME_DIR") {
        PathBuf::from(r)
    } else {
        return String::new();
    };
    base.push(format!("thehole-quick-{name}/live.json"));
    let Ok(data) = fs::read(base) else {
        return String::new();
    };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&data) else {
        return String::new();
    };
    format!(
        " · {} · {} sessions · RTT {:.1} ms",
        v["status"].as_str().unwrap_or("?"),
        v["active"].as_u64().unwrap_or(0),
        v["rtt_us"].as_u64().unwrap_or(0) as f64 / 1000.
    )
}

pub fn list(filter: Option<&str>, custom: Option<&Path>) -> Result<()> {
    if let Some(n) = filter {
        name_ok(n)?;
    }
    let dir = directory(custom)?;
    let mut count = 0;
    if dir.is_dir() {
        let mut names: Vec<_> = fs::read_dir(&dir)?
            .flatten()
            .filter_map(|f| {
                f.file_name()
                    .to_str()?
                    .strip_suffix(".json")
                    .map(str::to_string)
            })
            .filter(|n| name_ok(n).is_ok() && filter.is_none_or(|f| f == n))
            .collect();
        names.sort();
        for n in names {
            let path = dir.join(format!("{n}.json"));
            count += 1;
            let file = match load(path) {
                Ok(f) => f,
                Err(_) => {
                    eprintln!("{n}  ·  تنظیمات نامعتبر");
                    continue;
                }
            };
            if file.managed {
                let info = crate::panel::status(&dir, custom.is_some(), file.plan.id);
                println!("{n}  ·  Gozar  ·  {info}");
                continue;
            }
            let status = if custom.is_some() {
                "file".to_string()
            } else {
                systemctl()
                    .args(["is-active", &unit(&n)])
                    .output()
                    .ok()
                    .and_then(|o| String::from_utf8(o.stdout).ok())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "unknown".into())
            };
            let details = if status == "active" {
                state(&n)
            } else {
                String::new()
            };
            println!("{n}  ·  {status}{details}");
            preview(
                &n,
                file.plan.ingress,
                file.bind,
                file.plan.transport,
                file.plan.endpoints[0],
                &file.plan.maps,
            );
        }
    }
    if count == 0 {
        ensure!(filter.is_none(), "تانل پیدا نشد");
        println!("تانل مستقلی ثبت نشده. برای شروع tht create را اجرا کنید.");
    }
    Ok(())
}

pub fn update_status(path: &Path, value: &serde_json::Value) -> Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    let result = file
        .write_all(&serde_json::to_vec(value)?)
        .and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    Ok(result?)
}
