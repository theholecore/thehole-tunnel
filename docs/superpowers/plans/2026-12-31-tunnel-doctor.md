# Tunnel Doctor Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a read-only `tht doctor` command that validates a tunnel configuration, probes its endpoints, measures TCP path quality to a target, and emits a stable text or JSON report without exposing secrets.

**Architecture:** A new `src/doctor.rs` module owns report types, validation checks, TCP probes and rendering. `src/main.rs` exposes only the CLI subcommand and exit code. Existing `Plan::validate` and `link::validate` remain the authority for configuration and identity validity; no network protocol or `Plan` schema changes are introduced.

**Tech Stack:** Rust 2024, Tokio (existing), `serde`/`serde_json`, `clap`, existing `link`/`config` modules. No new dependencies.

**Spec:** `docs/superpowers/specs/2026-12-31-tunnel-backpack-parity-design.md`

## Global Constraints

- Rust edition 2024, `rust-version = 1.90`.
- Keep `unsafe_code = "forbid"` and existing Clippy denials (`unwrap_used`, `expect_used`, `panic`).
- No new crates, no changes to wire protocol, `Plan`, `File`, Gozar API, or active tunnel behavior.
- Every probe has a bounded timeout; doctor never writes tunnel state, never opens a tunnel link, and never sends ICMP.
- Reports must not contain private keys, Gozar node keys, or secret values.
- JSON schema keys are exactly `version` (1), `tunnel_id`, `checks`, `path`; check objects have `name`, `status`, `detail`; path objects have `target`, `attempts`, `succeeded`, `failed`, `mean_ms`, `jitter_ms`.
- `--file` and/or `--target`; if neither is supplied the report has a failed `input` check and exits `1`.
- Exit code is `0` when no check has status `fail`, otherwise `1`.
- All commands run on the existing Linux x86_64 CI; doctor must also compile on any existing platform without Unix-only APIs inside the module.

## Review Focus

These are the input/failure cases most likely to bite the first user; each has a test in the task that owns the behavior:

1. Missing/unreadable/invalid configuration file → readable `config` failure, no panic (Task 4).
2. Closed or silent endpoint → bounded timeout/failure, command does not hang (Task 3 and Task 5).
3. IPv6 loopback endpoint/target → parsed and probed correctly (Task 3).
4. Bad target without a valid `host:port` → error reported as a failed `target` check, no panic (Task 3 and Task 5).
5. Secret material (private key/base64 blob) must never appear in text or JSON output (Task 2 and Task 4).
6. Non-TTY/piped invocation must not prompt or emit ANSI output (Task 5).

---

### Task 1: Report model, rendering, and stable JSON

**Files:**
- Create: `src/doctor.rs`
- Modify: `src/main.rs:1-15` (add `mod doctor;`)

**Interfaces:**
- Consumes: `uuid::Uuid`, `serde::{Serialize, Deserialize}`.
- Produces:
  - `pub enum Status { Ok, Warn, Fail, Skipped }` with `#[serde(rename_all = "lowercase")]`
  - `pub struct Check { pub name: String, pub status: Status, pub detail: String }`
  - `pub struct PathReport { pub target: String, pub attempts: u32, pub succeeded: u32, pub failed: u32, pub mean_ms: Option<f64>, pub jitter_ms: Option<f64> }`
  - `pub struct Report { pub version: u32, pub tunnel_id: Option<Uuid>, pub checks: Vec<Check>, pub path: Option<PathReport> }`
  - `impl Report { pub fn new() -> Self; pub fn has_failure(&self) -> bool; }`
  - `impl Check { pub fn ok(name: &str, detail: impl Into<String>) -> Self; pub fn warn(...) -> Self; pub fn fail(...) -> Self; }`
  - `pub fn render_json(report: &Report) -> anyhow::Result<String>`
  - `pub fn render_text(report: &Report) -> String`

- [ ] **Step 1: Write the failing unit test for JSON schema and failure detection**

Add to `src/doctor.rs` at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_json_has_stable_schema() {
        let mut report = Report::new();
        report.tunnel_id = Some(uuid::Uuid::nil());
        report.checks.push(Check::ok("config", "valid"));
        let text = render_json(&report).expect("json");
        let value: serde_json::Value = serde_json::from_str(&text).expect("parse");
        assert_eq!(value["version"].as_u64(), Some(1));
        let nil = uuid::Uuid::nil().to_string();
        assert_eq!(value["tunnel_id"].as_str(), Some(nil.as_str()));
        assert_eq!(value["checks"][0]["name"].as_str(), Some("config"));
        assert_eq!(value["checks"][0]["status"].as_str(), Some("ok"));
        assert!(value["path"].is_null());
        assert!(!report.has_failure());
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
}
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test --locked doctor::tests::report_json_has_stable_schema -v`
Expected: FAIL with `unresolved import`/`Report` not found because the module is not implemented yet.

- [ ] **Step 3: Implement the report types and renderers**

Implement `Status`, `Check`, `PathReport`, `Report`, the `Report`/`Check` constructors, `has_failure`, `render_json`, and `render_text` in `src/doctor.rs`. `Report::new` sets `version: 1`, `tunnel_id: None`, `checks: Vec::new()`, `path: None`. `render_text` formats checks as `OK/WARN/FAIL/SKIP <name>: <detail>` and appends a line for `path` with mean/jitter when present. Do not include any other fields or secret values. Add `mod doctor;` to the module list in `src/main.rs`.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --locked doctor::tests -v`
Expected: all three tests in `doctor::tests` PASS.

- [ ] **Step 5: Commit**

```bash
git add src/doctor.rs src/main.rs
git commit -m "feat(doctor): add diagnostic report model"
```

---

### Task 2: Configuration and identity checks

**Files:**
- Modify: `src/doctor.rs`
- Test: inline tests in `src/doctor.rs`

**Interfaces:**
- Consumes: `crate::config::{File, Identity, Map, Plan, Transport}`, `crate::link::validate`, `uuid::Uuid`.
- Produces: `pub fn check_file(file: &File) -> Vec<Check>`

- [ ] **Step 1: Write the failing tests for valid and invalid configs**

Add this helper and tests to `src/doctor.rs`'s test module:

```rust
fn test_file() -> crate::config::File {
    let me = crate::config::Identity::generate().expect("me");
    let peer = crate::config::Identity::generate().expect("peer");
    crate::config::File {
        identity: me,
        plan: crate::config::Plan {
            id: uuid::Uuid::new_v4(),
            revision: uuid::Uuid::new_v4(),
            ingress: true,
            reverse: true,
            transport: crate::config::Transport::Tcp,
            endpoints: vec!["127.0.0.1:7443".parse().expect("endpoint")],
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
        bind: "127.0.0.1".parse().expect("bind"),
        runtime: None,
        managed: false,
    }
}

#[test]
fn valid_file_has_no_failed_checks() {
    let checks = super::check_file(&test_file());
    assert!(checks.iter().all(|check| check.status != Status::Fail));
}

#[test]
fn invalid_mapping_is_reported_as_plan_failure() {
    let mut file = test_file();
    file.plan.maps[0].target = 0;
    let checks = super::check_file(&file);
    let plan = checks.iter().find(|check| check.name == "plan").expect("plan check");
    assert_eq!(plan.status, Status::Fail);
}

#[test]
fn duplicate_identity_is_reported_as_identity_failure() {
    let mut file = test_file();
    file.plan.peer_cert = file.identity.cert.clone();
    let checks = super::check_file(&file);
    let identity = checks.iter().find(|check| check.name == "identity").expect("identity check");
    assert_eq!(identity.status, Status::Fail);
}

#[test]
fn report_never_contains_identity_private_key() {
    let file = test_file();
    let mut report = Report::new();
    report.checks = super::check_file(&file);
    let json = render_json(&report).expect("json");
    let text = render_text(&report);
    assert!(!json.contains(&file.identity.key));
    assert!(!text.contains(&file.identity.key));
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --locked doctor::tests::valid_file_has_no_failed_checks -v`
Expected: FAIL because `check_file` does not exist.

- [ ] **Step 3: Implement `check_file`**

Implement:

```rust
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
```

The `detail` strings for failures come from `anyhow` errors and must not append the file contents or identity fields.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --locked doctor::tests -v`
Expected: all doctor tests PASS.

- [ ] **Step 5: Commit**

```bash
git add src/doctor.rs
git commit -m "feat(doctor): validate configuration and identity"
```

---

### Task 3: Endpoint and TCP path probes

**Files:**
- Modify: `src/doctor.rs`
- Test: inline tests in `src/doctor.rs`

**Interfaces:**
- Consumes: `tokio::net::{TcpStream, lookup_host}`, `tokio::time::timeout`, `std::net::SocketAddr`, `std::time::{Duration, Instant}`.
- Produces:
  - `pub async fn probe_endpoint(addr: SocketAddr, timeout: Duration) -> Check`
  - `pub async fn measure_tcp(target: &str, attempts: u32, timeout: Duration) -> anyhow::Result<PathReport>`
  - A private helper (for example `measure_tcp_with_detail`) that also returns the resolved-address/last-failure detail for `run`; the `PathReport` keys stay unchanged.

- [ ] **Step 1: Write the failing tests**

Add to `src/doctor.rs` tests:

```rust
#[tokio::test]
async fn measures_local_tcp_listener() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        for _ in 0..3 {
            let _ = listener.accept().await;
        }
    });
    let report = super::measure_tcp(&addr.to_string(), 3, std::time::Duration::from_millis(500))
        .await
        .expect("measure");
    assert_eq!(report.attempts, 3);
    assert_eq!(report.succeeded, 3);
    assert_eq!(report.failed, 0);
    assert!(report.mean_ms.is_some_and(|value| value >= 0.0));
    assert!(report.jitter_ms.is_some());
}

#[tokio::test]
async fn closed_port_is_counted_as_failed() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    drop(listener);
    let report = super::measure_tcp(&addr.to_string(), 2, std::time::Duration::from_millis(200))
        .await
        .expect("measure");
    assert_eq!(report.attempts, 2);
    assert_eq!(report.succeeded, 0);
    assert_eq!(report.failed, 2);
}

#[tokio::test]
async fn invalid_target_is_an_error() {
    let result = super::measure_tcp("not-an-address", 1, std::time::Duration::from_millis(100)).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn ipv6_loopback_target_is_supported() {
    let Ok(listener) = tokio::net::TcpListener::bind("[::1]:0").await else {
        return;
    };
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        for _ in 0..2 {
            let _ = listener.accept().await;
        }
    });
    let report = super::measure_tcp(&addr.to_string(), 2, std::time::Duration::from_millis(500))
        .await
        .expect("measure");
    assert_eq!(report.succeeded, 2);
}

#[tokio::test]
async fn endpoint_probe_reports_reachability() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let _ = listener.accept().await;
    });
    let check = super::probe_endpoint(addr, std::time::Duration::from_millis(500)).await;
    assert_eq!(check.status, Status::Ok);
    assert!(check.detail.contains("reachable"));
}
```

Also add a hostname regression test (`hostname_target_tries_all_resolved_addresses`): bind an IPv4-only `127.0.0.1:0` listener, build `localhost:<port>`, resolve it with `lookup_host`, and return early only if it has no IPv4 address; keep the listener alive, probe twice, and assert both attempts succeed and the target check detail names the IPv4 loopback address.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --locked doctor::tests::measures_local_tcp_listener -v`
Expected: FAIL because `measure_tcp` does not exist.

- [ ] **Step 3: Implement the probes**

Implement `probe_endpoint`: start an `Instant`, race `TcpStream::connect(addr)` against `timeout(timeout, ...)`, and return `Check::ok("endpoint", "<addr> reachable in <n> ms")` or `Check::fail("endpoint", "<addr>: <error/timeout>")`. Drop the stream immediately on success.

Implement `measure_tcp`:
- reject `attempts == 0` or `attempts > 60` with an error; reject an empty target;
- resolve all target addresses once with `timeout(timeout, lookup_host(target))`; resolution failure, timeout, or an empty result is an error;
- for each of `attempts` sequential attempts, try every resolved address in order with a per-address `timeout(timeout, TcpStream::connect(addr))`; stop at the first successful connect and record that attempt's RTT in milliseconds, remembering the resolved addresses and the last connect error/timeout for diagnostics;
- set `succeeded`, `failed = attempts - succeeded`, `mean_ms` (average of successful RTTs, or `None`), and `jitter_ms` (mean absolute difference between consecutive successful RTTs, or `None` when fewer than two successes);
- return the `PathReport` with the original target string and unchanged keys; expose the resolved-address/last-failure detail to `run` through a private helper while `measure_tcp` keeps its public signature and delegates.

`probe_endpoint` and `measure_tcp` must not use `unsafe`, prompts, or file writes.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --locked doctor::tests -v`
Expected: all doctor tests PASS, including IPv6 when the host supports it.

- [ ] **Step 5: Commit**

```bash
git add src/doctor.rs
git commit -m "feat(doctor): probe endpoints and TCP path quality"
```

---

### Task 4: Orchestration and error capture

**Files:**
- Modify: `src/doctor.rs`
- Modify: `src/main.rs` (`fn load` → `pub(crate) fn load`)
- Test: inline tests in `src/doctor.rs`

**Interfaces:**
- Consumes: `crate::load(PathBuf) -> anyhow::Result<crate::config::File>`, `check_file`, `probe_endpoint`, `measure_tcp`.
- Produces: `pub async fn run(file: Option<&std::path::Path>, target: Option<&str>, attempts: u32, timeout: Duration) -> Report`

- [ ] **Step 1: Write the failing tests**

Add to `src/doctor.rs` tests:

```rust
#[tokio::test]
async fn run_reads_valid_config_and_checks_endpoints() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let mut file = test_file();
    file.plan.endpoints = vec![addr];
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&dir).expect("dir");
    let path = dir.join("tunnel.json");
    crate::config::save(&path, &file).expect("save");
    let report = super::run(Some(&path), None, 1, std::time::Duration::from_millis(500)).await;
    assert_eq!(report.tunnel_id, Some(file.plan.id));
    assert!(!report.has_failure());
    drop(listener);
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[tokio::test]
async fn run_turns_bad_file_into_failed_check() {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&dir).expect("dir");
    let path = dir.join("broken.json");
    std::fs::write(&path, b"not json").expect("write");
    let report = super::run(Some(&path), None, 1, std::time::Duration::from_millis(100)).await;
    assert!(report.has_failure());
    assert!(report.checks.iter().any(|check| check.name == "config" && check.status == Status::Fail));
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[tokio::test]
async fn run_marks_bad_target_as_failed_check() {
    let report = super::run(None, Some("not-an-address"), 1, std::time::Duration::from_millis(100)).await;
    assert!(report.has_failure());
    assert!(report.checks.iter().any(|check| check.name == "target" && check.status == Status::Fail));
}

#[tokio::test]
async fn run_requires_an_input() {
    let report = super::run(None, None, 1, std::time::Duration::from_millis(100)).await;
    assert!(report.has_failure());
    assert!(report.checks.iter().any(|check| check.name == "input" && check.status == Status::Fail));
}
```

Also add tests for the timeout range (`run_rejects_out_of_range_timeout`: `0` ms and `60001` ms produce a failed `arguments` check before any probe) and for a missing config path (the `config` failure detail contains the file path without asserting OS-specific wording).

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test --locked doctor::tests::run_reads_valid_config_and_checks_endpoints -v`
Expected: FAIL because `run` does not exist.

- [ ] **Step 3: Implement `run` and expose `load` to crate modules**

Change `fn load(path: PathBuf) -> Result<File>` in `src/main.rs` to `pub(crate) fn load(...)`. Implement `run`:

1. Build `Report::new()`.
2. If `attempts` is not in `1..=60` or `timeout` is outside `Duration::from_millis(1)..=Duration::from_millis(60_000)`, push a failed `arguments` check and return before probing.
3. If `file` is present, call `crate::load(path.to_path_buf())`; on success set `report.tunnel_id = Some(file.plan.id)`, extend with `check_file(&file)`, and for each endpoint push `probe_endpoint(endpoint, timeout).await`; on error push a failed `config` check whose detail includes the file path. For `serde_json::Error`, keep parser messages redacted to category plus line/column; for other errors, append the error text after the path.
4. If `target` is present, call the detailed helper; on success set `report.path = Some(path_report)`, compute check status (`Ok` when `failed == 0`, `Fail` when `succeeded == 0`, otherwise `Warn`), and push the `target` check using `Check::ok`/`Check::fail`/`Check::warn` (not private `Check::new`). The detail includes the target, `succeeded/attempts`, the resolved addresses, and the last connect failure when present; `PathReport` keys do not change. On error push a failed `target` check.
5. If neither input is present, push a failed `input` check.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --locked doctor::tests -v`
Expected: all doctor tests PASS.

- [ ] **Step 5: Commit**

```bash
git add src/doctor.rs src/main.rs
git commit -m "feat(doctor): orchestrate checks and capture failures"
```

---

### Task 5: CLI integration and exit codes

**Files:**
- Modify: `src/main.rs` (`Cmd` enum and `execute` match)
- Create: `tests/doctor.rs`

**Interfaces:**
- Consumes: `doctor::run`, `doctor::render_json`, `doctor::render_text`, `Report::has_failure`.
- Produces: `thehole-tunnel doctor --file PATH --target HOST:PORT --attempts N --timeout-ms N --json`

- [ ] **Step 1: Write the failing integration test**

Create `tests/doctor.rs`:

```rust
use std::{
    error::Error,
    process::Command,
    net::TcpListener,
};
type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[test]
fn doctor_json_reports_a_reachable_target() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let output = Command::new(env!("CARGO_BIN_EXE_thehole-tunnel"))
        .args([
            "doctor",
            "--json",
            "--target",
            &addr.to_string(),
            "--attempts",
            "1",
            "--timeout-ms",
            "500",
        ])
        .output()?;
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(value["path"]["succeeded"].as_u64(), Some(1));
    assert_eq!(value["path"]["attempts"].as_u64(), Some(1));
    Ok(())
}

#[test]
fn doctor_returns_nonzero_for_bad_target() -> Result<()> {
    let output = Command::new(env!("CARGO_BIN_EXE_thehole-tunnel"))
        .args(["doctor", "--json", "--target", "not-an-address", "--attempts", "1"])
        .output()?;
    assert_eq!(output.status.code(), Some(1));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(value["path"], serde_json::Value::Null);
    assert!(value["checks"]
        .as_array()
        .expect("checks")
        .iter()
        .any(|check| check["name"].as_str() == Some("target") && check["status"].as_str() == Some("fail")));
    Ok(())
}
```

Also add CLI integration coverage for `--file` and text output:

- `doctor_text_reports_a_reachable_target` runs `doctor --target 127.0.0.1:<port> --attempts 1 --timeout-ms 500` without `--json` and asserts success plus `OK target:` and `PATH` text output.
- `doctor_file_checks_paired_configuration` keeps a loopback listener alive, runs `pair --endpoint 127.0.0.1:<port> --map tcp:8080:9000 --out <temp dir>`, then runs `doctor --file <temp>/ingress.json --json --timeout-ms 500`; assert exit 0, `plan`/`identity`/`endpoint` checks are `ok`, `path` is null, and the paired private key is absent from output.

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test --locked --test doctor -v`
Expected: FAIL because the binary has no `doctor` subcommand.

- [ ] **Step 3: Add the CLI variant and handler**

Add to `Cmd` in `src/main.rs`:

```rust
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
```

In `execute` handle it before returning `Ok(())`:

```rust
Cmd::Doctor { file, target, attempts, timeout_ms, json } => {
    let report = doctor::run(
        file.as_deref(),
        target.as_deref(),
        attempts,
        std::time::Duration::from_millis(timeout_ms),
    ).await;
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
```

Use plain text only; no prompts or terminal control sequences.

`doctor::run` validates `--attempts` `1..=60` and `--timeout-ms` `1..=60000`; out-of-range values produce a failed `arguments` check and exit code `1`.

- [ ] **Step 4: Run the integration tests**

Run: `cargo test --locked --test doctor -v`
Expected: both integration tests PASS.

- [ ] **Step 5: Run the full test suite**

Run: `cargo test --locked`
Expected: all tests PASS (currently 5 unit + 3 CLI + new doctor tests).

- [ ] **Step 6: Commit**

```bash
git add src/main.rs tests/doctor.rs
git commit -m "feat(doctor): add CLI command and exit codes"
```

---

### Task 6: Documentation and verification

**Files:**
- Modify: `README.md` (add `tht doctor` usage)
- Modify: `QUICKSTART.md` (add a troubleshooting entry)
- Test: `grep -n "tht doctor" README.md QUICKSTART.md`

**Interfaces:**
- Consumes: CLI syntax from Task 5.
- Produces: Persian documentation for:
  - `tht doctor --file ingress.json`
  - `tht doctor --target 203.0.113.10:7443 --attempts 15 --json`
  - exit code `1` on failures and that it is read-only/local-only.

- [ ] **Step 1: Add a short section to `README.md` and `QUICKSTART.md`**

Explain three facts: with `--file` doctor validates `Plan`/identity and probes plan endpoints, while `--target` runs the TCP path probe (both may be combined); it never changes the active tunnel or prints private keys. The README must not imply config/identity checks run without `--file`. Include the two command examples and document `--attempts` `1..=60` and `--timeout-ms` `1..=60000` (default `1000`) wherever the flags are documented. Do not document unimplemented ICMP, tunnel-link probes, or automatic rollback.

- [ ] **Step 2: Verify the docs mention the command**

Run: `grep -n "tht doctor" README.md QUICKSTART.md`
Expected: output includes both files.

- [ ] **Step 3: Run the full verification**

Run: `cargo test --locked && cargo build --release --locked && bash -n install.sh && bash -n install-kit.sh`
Expected: all tests pass and both builds succeed. In the current local checkout `install-kit.sh` may not exist (remote layout); if absent, run `bash -n install.sh` only and note the local copy is behind `main`.

- [ ] **Step 4: Commit**

```bash
git add README.md QUICKSTART.md
git commit -m "docs: document tht doctor"
```

---

## Self-review notes

- Spec coverage for the first slice (`P0-A`): report model (Task 1), config/identity (Task 2), endpoint/path probes (Task 3), error capture (Task 4), CLI/exit codes (Task 5), docs (Task 6).
- No task changes `Plan`, wire protocol, Gozar API, active tunnel state, or release/update behavior; those remain for P0-B/P0-C/P1 plans.
- `tht doctor` only measures TCP reachability and TCP connect RTT/jitter; it is not a substitute for Connection Test's real tunnel handshake or an ICMP path test. This limitation is documented in the design doc and README task.
