use serde::{Deserialize, Serialize};
use std::fmt::Write;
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

    pub fn skipped(name: &str, detail: impl Into<String>) -> Self {
        Self::new(name, Status::Skipped, detail)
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
}
