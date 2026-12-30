use serde::{Deserialize, Serialize};
use std::fmt::Write;
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use tokio::net::{TcpStream, lookup_host};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Warn,
    Fail,
    Skipped,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::Warn => "WARN",
            Self::Fail => "FAIL",
            Self::Skipped => "SKIP",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    pub status: Status,
    pub detail: String,
}

impl Check {
    fn new(name: &str, status: Status, detail: impl Into<String>) -> Self {
        Self {
            name: name.to_string(),
            status,
            detail: detail.into(),
        }
    }

    pub fn ok(name: &str, detail: impl Into<String>) -> Self {
        Self::new(name, Status::Ok, detail)
    }

    pub fn warn(name: &str, detail: impl Into<String>) -> Self {
        Self::new(name, Status::Warn, detail)
    }

    pub fn fail(name: &str, detail: impl Into<String>) -> Self {
        Self::new(name, Status::Fail, detail)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PathReport {
    pub target: String,
    pub attempts: u32,
    pub succeeded: u32,
    pub failed: u32,
    pub mean_ms: Option<f64>,
    pub jitter_ms: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub version: u32,
    pub tunnel_id: Option<Uuid>,
    pub checks: Vec<Check>,
    pub path: Option<PathReport>,
}

impl Default for Report {
    fn default() -> Self {
        Self::new()
    }
}

impl Report {
    pub fn new() -> Self {
        Self {
            version: 1,
            tunnel_id: None,
            checks: Vec::new(),
            path: None,
        }
    }

    pub fn has_failure(&self) -> bool {
        self.checks.iter().any(|check| check.status == Status::Fail)
    }
}

pub fn render_json(report: &Report) -> anyhow::Result<String> {
    Ok(serde_json::to_string_pretty(report)?)
}

pub fn render_text(report: &Report) -> String {
    let mut lines = Vec::new();
    for check in &report.checks {
        lines.push(format!(
            "{} {}: {}",
            check.status.label(),
            check.name,
            check.detail
        ));
    }
    if let Some(path) = &report.path {
        let mut line = format!(
            "PATH {}: attempts={} succeeded={} failed={}",
            path.target, path.attempts, path.succeeded, path.failed
        );
        if let Some(mean_ms) = path.mean_ms {
            let _ = write!(line, " mean {mean_ms:.1} ms");
        }
        if let Some(jitter_ms) = path.jitter_ms {
            let _ = write!(line, " jitter {jitter_ms:.1} ms");
        }
        lines.push(line);
    }
    lines.join("\n")
}

pub fn check_file(file: &crate::config::File) -> Vec<Check> {
    let mut checks = Vec::new();
    match file.plan.validate() {
        Ok(()) => checks.push(Check::ok("plan", "valid")),
        Err(error) => checks.push(Check::fail("plan", error.to_string())),
    }
    match crate::link::validate(&file.identity, &file.plan) {
        Ok(()) => checks.push(Check::ok("identity", "valid")),
        Err(error) => checks.push(Check::fail("identity", error.to_string())),
    }
    checks
}

pub async fn probe_endpoint(addr: SocketAddr, timeout: Duration) -> Check {
    let started = Instant::now();
    match tokio::time::timeout(timeout, TcpStream::connect(addr)).await {
        Ok(Ok(stream)) => {
            let elapsed = started.elapsed();
            drop(stream);
            Check::ok(
                "endpoint",
                format!("{addr} reachable in {} ms", elapsed.as_millis()),
            )
        }
        Ok(Err(error)) => Check::fail("endpoint", format!("{addr}: {error}")),
        Err(_) => Check::fail(
            "endpoint",
            format!("{addr}: timed out after {} ms", timeout.as_millis()),
        ),
    }
}

async fn measure_tcp_with_detail(
    target: &str,
    attempts: u32,
    timeout: Duration,
) -> anyhow::Result<(PathReport, String)> {
    if target.trim().is_empty() {
        anyhow::bail!("target must not be empty");
    }
    if attempts == 0 || attempts > 60 {
        anyhow::bail!("attempts must be between 1 and 60");
    }
    let resolved: Vec<SocketAddr> = tokio::time::timeout(timeout, lookup_host(target))
        .await
        .map_err(|_| {
            anyhow::anyhow!(
                "{target}: resolution timed out after {} ms",
                timeout.as_millis()
            )
        })?
        .map_err(|error| anyhow::anyhow!("{target}: resolution failed: {error}"))?
        .collect();
    if resolved.is_empty() {
        anyhow::bail!("{target}: resolved to no addresses");
    }
    let mut rtts = Vec::with_capacity(attempts as usize);
    let mut last_error: Option<String> = None;
    for _ in 0..attempts {
        for addr in &resolved {
            let started = Instant::now();
            match tokio::time::timeout(timeout, TcpStream::connect(addr)).await {
                Ok(Ok(stream)) => {
                    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                    drop(stream);
                    rtts.push(elapsed_ms);
                    break;
                }
                Ok(Err(error)) => {
                    last_error = Some(format!("{addr}: {error}"));
                }
                Err(_) => {
                    last_error = Some(format!(
                        "{addr}: timed out after {} ms",
                        timeout.as_millis()
                    ));
                }
            }
        }
    }
    let succeeded = rtts.len() as u32;
    let mean_ms = if rtts.is_empty() {
        None
    } else {
        Some(rtts.iter().sum::<f64>() / rtts.len() as f64)
    };
    let jitter_ms = if rtts.len() < 2 {
        None
    } else {
        let total: f64 = rtts.windows(2).map(|pair| (pair[1] - pair[0]).abs()).sum();
        Some(total / (rtts.len() - 1) as f64)
    };
    let resolved_text = resolved
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let detail = match last_error {
        Some(error) => format!("resolved to {resolved_text}; last error: {error}"),
        None => format!("resolved to {resolved_text}"),
    };
    Ok((
        PathReport {
            target: target.to_string(),
            attempts,
            succeeded,
            failed: attempts - succeeded,
            mean_ms,
            jitter_ms,
        },
        detail,
    ))
}

pub async fn measure_tcp(
    target: &str,
    attempts: u32,
    timeout: Duration,
) -> anyhow::Result<PathReport> {
    Ok(measure_tcp_with_detail(target, attempts, timeout).await?.0)
}

fn config_error_detail(path: &std::path::Path, error: &anyhow::Error) -> String {
    let location = path.display();
    match error.downcast_ref::<serde_json::Error>() {
        Some(parse) => {
            let kind = match parse.classify() {
                serde_json::error::Category::Io => "I/O",
                serde_json::error::Category::Syntax => "syntax",
                serde_json::error::Category::Data => "data",
                serde_json::error::Category::Eof => "unexpected end",
            };
            format!(
                "{location}: invalid configuration file ({kind} error at line {}, column {})",
                parse.line(),
                parse.column()
            )
        }
        None => format!("{location}: {error}"),
    }
}

pub async fn run(
    file: Option<&std::path::Path>,
    target: Option<&str>,
    attempts: u32,
    timeout: Duration,
) -> Report {
    let mut report = Report::new();
    if !(1..=60).contains(&attempts) {
        report.checks.push(Check::fail(
            "arguments",
            format!("attempts must be between 1 and 60 (got {attempts})"),
        ));
        return report;
    }
    if timeout < Duration::from_millis(1) || timeout > Duration::from_millis(60_000) {
        report.checks.push(Check::fail(
            "arguments",
            format!(
                "timeout must be between 1 and 60000 ms (got {} ms)",
                timeout.as_millis()
            ),
        ));
        return report;
    }
    if let Some(path) = file {
        match crate::load(path.to_path_buf()) {
            Ok(file) => {
                report.tunnel_id = Some(file.plan.id);
                let mut checks = check_file(&file);
                for endpoint in &file.plan.endpoints {
                    checks.push(probe_endpoint(*endpoint, timeout).await);
                }
                report.checks.extend(checks);
            }
            Err(error) => report
                .checks
                .push(Check::fail("config", config_error_detail(path, &error))),
        }
    }
    if let Some(target) = target {
        match measure_tcp_with_detail(target, attempts, timeout).await {
            Ok((path, detail)) => {
                let check_detail = format!(
                    "{}: {}/{} attempts succeeded ({detail})",
                    path.target, path.succeeded, path.attempts
                );
                let check = if path.failed == 0 {
                    Check::ok("target", check_detail)
                } else if path.succeeded == 0 {
                    Check::fail("target", check_detail)
                } else {
                    Check::warn("target", check_detail)
                };
                report.checks.push(check);
                report.path = Some(path);
            }
            Err(error) => report.checks.push(Check::fail("target", error.to_string())),
        }
    }
    if file.is_none() && target.is_none() {
        report
            .checks
            .push(Check::fail("input", "provide --file and/or --target"));
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Result;

    #[test]
    fn report_json_has_stable_schema() -> Result<()> {
        let mut report = Report::new();
        report.tunnel_id = Some(uuid::Uuid::nil());
        report.checks.push(Check::ok("config", "valid"));
        let text = render_json(&report)?;
        let value: serde_json::Value = serde_json::from_str(&text)?;
        assert_eq!(value["version"].as_u64(), Some(1));
        let nil = uuid::Uuid::nil().to_string();
        assert_eq!(value["tunnel_id"].as_str(), Some(nil.as_str()));
        assert_eq!(value["checks"][0]["name"].as_str(), Some("config"));
        assert_eq!(value["checks"][0]["status"].as_str(), Some("ok"));
        assert!(value["path"].is_null());
        assert!(!report.has_failure());
        Ok(())
    }

    #[test]
    fn failed_check_sets_has_failure() {
        let mut report = Report::new();
        report.checks.push(Check::fail("config", "bad json"));
        assert!(report.has_failure());
    }

    #[test]
    fn has_failure_only_for_fail_status() {
        for (status, expected) in [
            (Status::Ok, false),
            (Status::Warn, false),
            (Status::Fail, true),
            (Status::Skipped, false),
        ] {
            let mut report = Report::new();
            report.checks.push(Check::new("check", status, "detail"));
            assert_eq!(report.has_failure(), expected, "status {status:?}");
        }
    }

    #[test]
    fn text_renderer_uses_status_labels() {
        let mut report = Report::new();
        report.checks.push(Check::ok("plan", "valid"));
        report.checks.push(Check::fail("config", "bad json"));
        let text = render_text(&report);
        assert!(text.contains("OK"));
        assert!(text.contains("FAIL"));
        assert!(text.contains("plan: valid"));
    }

    #[test]
    fn text_renderer_includes_path_metrics() {
        let mut report = Report::new();
        report.path = Some(PathReport {
            target: "127.0.0.1:7443".to_string(),
            attempts: 3,
            succeeded: 3,
            failed: 0,
            mean_ms: Some(4.5),
            jitter_ms: Some(0.5),
        });
        let text = render_text(&report);
        assert!(text.contains("127.0.0.1:7443"));
        assert!(text.contains("mean 4.5 ms"));
        assert!(text.contains("jitter 0.5 ms"));
    }

    fn test_file() -> Result<crate::config::File> {
        let me = crate::config::Identity::generate()?;
        let peer = crate::config::Identity::generate()?;
        Ok(crate::config::File {
            identity: me,
            plan: crate::config::Plan {
                id: uuid::Uuid::new_v4(),
                revision: uuid::Uuid::new_v4(),
                ingress: true,
                reverse: true,
                transport: crate::config::Transport::Tcp,
                endpoints: vec!["127.0.0.1:7443".parse()?],
                maps: vec![crate::config::Map {
                    listen: 8080,
                    target: 9000,
                    udp: false,
                    backups: Vec::new(),
                    balance: false,
                }],
                peer_cert: peer.cert,
                group: String::new(),
                priority: 0,
                probe: 0,
                survey: false,
                compact: false,
                pool: 0,
            },
            bind: "127.0.0.1".parse()?,
            runtime: None,
            managed: false,
        })
    }

    #[test]
    fn valid_file_has_no_failed_checks() -> Result<()> {
        let checks = super::check_file(&test_file()?);
        assert!(checks.iter().all(|check| check.status != Status::Fail));
        for name in ["plan", "identity"] {
            let check = checks
                .iter()
                .find(|check| check.name == name)
                .ok_or_else(|| anyhow::anyhow!("{name} check missing"))?;
            assert_eq!(check.status, Status::Ok);
        }
        Ok(())
    }

    #[test]
    fn invalid_mapping_is_reported_as_plan_failure() -> Result<()> {
        let mut file = test_file()?;
        file.plan.maps[0].target = 0;
        let checks = super::check_file(&file);
        let plan = checks
            .iter()
            .find(|check| check.name == "plan")
            .ok_or_else(|| anyhow::anyhow!("plan check missing"))?;
        assert_eq!(plan.status, Status::Fail);
        Ok(())
    }

    #[test]
    fn duplicate_identity_is_reported_as_identity_failure() -> Result<()> {
        let mut file = test_file()?;
        file.plan.peer_cert = file.identity.cert.clone();
        let checks = super::check_file(&file);
        let identity = checks
            .iter()
            .find(|check| check.name == "identity")
            .ok_or_else(|| anyhow::anyhow!("identity check missing"))?;
        assert_eq!(identity.status, Status::Fail);
        Ok(())
    }

    #[test]
    fn report_never_contains_identity_private_key() -> Result<()> {
        let file = test_file()?;
        let mut report = Report::new();
        report.checks = super::check_file(&file);
        let json = render_json(&report)?;
        let text = render_text(&report);
        assert!(!json.contains(&file.identity.key));
        assert!(!text.contains(&file.identity.key));
        Ok(())
    }

    #[tokio::test]
    async fn measures_local_tcp_listener() -> Result<()> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let _ = tokio::spawn(async move {
            for _ in 0..3 {
                let _ = listener.accept().await;
            }
        });
        let report =
            super::measure_tcp(&addr.to_string(), 3, std::time::Duration::from_millis(500)).await?;
        assert_eq!(report.attempts, 3);
        assert_eq!(report.succeeded, 3);
        assert_eq!(report.failed, 0);
        assert!(report.mean_ms.is_some_and(|value| value >= 0.0));
        assert!(report.jitter_ms.is_some());
        Ok(())
    }

    #[tokio::test]
    async fn closed_port_is_counted_as_failed() -> Result<()> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        drop(listener);
        let report =
            super::measure_tcp(&addr.to_string(), 2, std::time::Duration::from_millis(200)).await?;
        assert_eq!(report.attempts, 2);
        assert_eq!(report.succeeded, 0);
        assert_eq!(report.failed, 2);
        Ok(())
    }

    #[tokio::test]
    async fn invalid_target_is_an_error() {
        let result =
            super::measure_tcp("not-an-address", 1, std::time::Duration::from_millis(100)).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn ipv6_loopback_target_is_supported() -> Result<()> {
        let Ok(listener) = tokio::net::TcpListener::bind("[::1]:0").await else {
            return Ok(());
        };
        let addr = listener.local_addr()?;
        let _ = tokio::spawn(async move {
            for _ in 0..2 {
                let _ = listener.accept().await;
            }
        });
        let report =
            super::measure_tcp(&addr.to_string(), 2, std::time::Duration::from_millis(500)).await?;
        assert_eq!(report.succeeded, 2);
        Ok(())
    }

    #[tokio::test]
    async fn hostname_target_tries_all_resolved_addresses() -> Result<()> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let target = format!("localhost:{}", addr.port());
        let resolved: Vec<SocketAddr> = tokio::net::lookup_host(&target).await?.collect();
        if !resolved.iter().any(SocketAddr::is_ipv4) {
            return Ok(());
        }
        let _ = tokio::spawn(async move {
            for _ in 0..2 {
                let _ = listener.accept().await;
            }
        });
        let report = super::run(
            None,
            Some(&target),
            2,
            std::time::Duration::from_millis(500),
        )
        .await;
        assert_eq!(report.path.as_ref().map(|path| path.succeeded), Some(2));
        let check = report
            .checks
            .iter()
            .find(|check| check.name == "target")
            .ok_or_else(|| anyhow::anyhow!("target check missing"))?;
        assert_eq!(check.status, Status::Ok);
        assert!(check.detail.contains(&addr.to_string()));
        Ok(())
    }

    #[tokio::test]
    async fn endpoint_probe_reports_reachability() -> Result<()> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let _ = tokio::spawn(async move {
            let _ = listener.accept().await;
        });
        let check = super::probe_endpoint(addr, std::time::Duration::from_millis(500)).await;
        assert_eq!(check.status, Status::Ok);
        assert!(check.detail.contains("reachable"));
        Ok(())
    }

    #[tokio::test]
    async fn endpoint_probe_reports_failure_for_closed_port() -> Result<()> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        drop(listener);
        let check = super::probe_endpoint(addr, std::time::Duration::from_millis(500)).await;
        assert_eq!(check.status, Status::Fail);
        assert!(check.detail.contains(&addr.to_string()));
        Ok(())
    }

    #[tokio::test]
    async fn measure_tcp_rejects_out_of_range_attempts_and_empty_target() {
        let timeout = std::time::Duration::from_millis(100);
        assert!(super::measure_tcp("127.0.0.1:1", 0, timeout).await.is_err());
        assert!(
            super::measure_tcp("127.0.0.1:1", 61, timeout)
                .await
                .is_err()
        );
        assert!(super::measure_tcp("", 1, timeout).await.is_err());
    }

    #[tokio::test]
    async fn unsuccessful_path_has_no_metrics() -> Result<()> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        drop(listener);
        let report =
            super::measure_tcp(&addr.to_string(), 1, std::time::Duration::from_millis(200)).await?;
        assert_eq!(report.mean_ms, None);
        assert_eq!(report.jitter_ms, None);
        Ok(())
    }

    #[tokio::test]
    async fn run_reads_valid_config_and_checks_endpoints() -> Result<()> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let mut file = test_file()?;
        file.plan.endpoints = vec![addr];
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&dir)?;
        let path = dir.join("tunnel.json");
        crate::config::save(&path, &file)?;
        let report = super::run(Some(&path), None, 1, std::time::Duration::from_millis(500)).await;
        assert_eq!(report.tunnel_id, Some(file.plan.id));
        assert!(!report.has_failure());
        assert!(
            report
                .checks
                .iter()
                .any(|check| check.name == "endpoint" && check.status == Status::Ok)
        );
        drop(listener);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn run_turns_bad_file_into_failed_check() -> Result<()> {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&dir)?;
        let path = dir.join("broken.json");
        std::fs::write(&path, b"not json")?;
        let report = super::run(Some(&path), None, 1, std::time::Duration::from_millis(100)).await;
        assert!(report.has_failure());
        let check = report
            .checks
            .iter()
            .find(|check| check.name == "config" && check.status == Status::Fail)
            .ok_or_else(|| anyhow::anyhow!("config check missing"))?;
        assert!(check.detail.contains(&path.display().to_string()));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn run_does_not_leak_malformed_config_contents() -> Result<()> {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&dir)?;
        let path = dir.join("leaky.json");
        std::fs::write(&path, br#"{"identity":"SENTINEL_KEY"}"#)?;
        let report = super::run(Some(&path), None, 1, std::time::Duration::from_millis(100)).await;
        assert!(report.has_failure());
        let check = report
            .checks
            .iter()
            .find(|check| check.name == "config" && check.status == Status::Fail)
            .ok_or_else(|| anyhow::anyhow!("config check missing"))?;
        assert!(check.detail.contains(&path.display().to_string()));
        let json = render_json(&report)?;
        let text = render_text(&report);
        assert!(!json.contains("SENTINEL_KEY"));
        assert!(!text.contains("SENTINEL_KEY"));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn run_reports_missing_config_path() -> Result<()> {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&dir)?;
        let path = dir.join("missing.json");
        let report = super::run(Some(&path), None, 1, std::time::Duration::from_millis(100)).await;
        assert!(report.has_failure());
        let check = report
            .checks
            .iter()
            .find(|check| check.name == "config" && check.status == Status::Fail)
            .ok_or_else(|| anyhow::anyhow!("config check missing"))?;
        assert!(check.detail.contains(&path.display().to_string()));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn run_marks_bad_target_as_failed_check() {
        let report = super::run(
            None,
            Some("not-an-address"),
            1,
            std::time::Duration::from_millis(100),
        )
        .await;
        assert!(report.has_failure());
        assert!(
            report
                .checks
                .iter()
                .any(|check| check.name == "target" && check.status == Status::Fail)
        );
    }

    #[tokio::test]
    async fn run_requires_an_input() {
        let report = super::run(None, None, 1, std::time::Duration::from_millis(100)).await;
        assert!(report.has_failure());
        assert!(
            report
                .checks
                .iter()
                .any(|check| check.name == "input" && check.status == Status::Fail)
        );
    }

    #[tokio::test]
    async fn run_rejects_out_of_range_attempts() {
        let timeout = std::time::Duration::from_millis(100);
        for attempts in [0, 61] {
            let report = super::run(None, Some("127.0.0.1:1"), attempts, timeout).await;
            assert!(report.has_failure());
            assert!(
                report
                    .checks
                    .iter()
                    .any(|check| check.name == "arguments" && check.status == Status::Fail)
            );
            assert!(report.checks.iter().all(|check| check.name != "target"));
        }
    }

    #[tokio::test]
    async fn run_rejects_out_of_range_timeout() {
        for timeout in [
            std::time::Duration::ZERO,
            std::time::Duration::from_millis(60_001),
        ] {
            let report = super::run(None, Some("127.0.0.1:1"), 1, timeout).await;
            assert!(report.has_failure());
            assert!(
                report
                    .checks
                    .iter()
                    .any(|check| check.name == "arguments" && check.status == Status::Fail)
            );
            assert!(report.checks.iter().all(|check| check.name != "target"));
        }
    }

    #[tokio::test]
    async fn run_measures_reachable_target() -> Result<()> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let report = super::run(
            None,
            Some(&addr.to_string()),
            1,
            std::time::Duration::from_millis(500),
        )
        .await;
        assert!(!report.has_failure());
        assert!(report.path.is_some());
        assert!(
            report
                .checks
                .iter()
                .any(|check| check.name == "target" && check.status == Status::Ok)
        );
        drop(listener);
        Ok(())
    }

    #[tokio::test]
    async fn run_marks_unreachable_target_as_failed_check() -> Result<()> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        drop(listener);
        let report = super::run(
            None,
            Some(&addr.to_string()),
            1,
            std::time::Duration::from_millis(200),
        )
        .await;
        assert!(report.has_failure());
        assert!(report.path.is_some());
        let target = report
            .checks
            .iter()
            .find(|check| check.name == "target")
            .ok_or_else(|| anyhow::anyhow!("target check missing"))?;
        assert_eq!(target.status, Status::Fail);
        assert!(target.detail.contains(&addr.to_string()));
        let reason = target
            .detail
            .split_once("last error: ")
            .map(|(_, reason)| reason.trim())
            .ok_or_else(|| anyhow::anyhow!("missing connect failure detail: {}", target.detail))?;
        assert!(!reason.is_empty());
        Ok(())
    }
}
