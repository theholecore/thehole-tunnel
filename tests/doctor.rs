use std::{error::Error, net::TcpListener, process::Command};
type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn temp_dir() -> Result<std::path::PathBuf> {
    let dir = std::env::temp_dir().join(format!("thehole-doctor-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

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
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(value["path"]["succeeded"].as_u64(), Some(1));
    assert_eq!(value["path"]["attempts"].as_u64(), Some(1));
    Ok(())
}

#[test]
fn doctor_returns_nonzero_for_bad_target() -> Result<()> {
    let output = Command::new(env!("CARGO_BIN_EXE_thehole-tunnel"))
        .args([
            "doctor",
            "--json",
            "--target",
            "not-an-address",
            "--attempts",
            "1",
        ])
        .output()?;
    assert_eq!(output.status.code(), Some(1));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(value["path"], serde_json::Value::Null);
    let checks = value["checks"]
        .as_array()
        .ok_or("checks must be an array")?;
    assert!(checks.iter().any(|check| {
        check["name"].as_str() == Some("target") && check["status"].as_str() == Some("fail")
    }));
    Ok(())
}

#[test]
fn doctor_text_reports_a_reachable_target() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let output = Command::new(env!("CARGO_BIN_EXE_thehole-tunnel"))
        .args([
            "doctor",
            "--target",
            &addr.to_string(),
            "--attempts",
            "1",
            "--timeout-ms",
            "500",
        ])
        .output()?;
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout)?;
    assert!(stdout.contains("OK target:"), "stdout: {stdout}");
    assert!(stdout.contains(&addr.to_string()), "stdout: {stdout}");
    assert!(stdout.contains("PATH "), "stdout: {stdout}");
    drop(listener);
    Ok(())
}

#[test]
fn doctor_file_checks_paired_configuration() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let dir = temp_dir()?;
    let output_dir = dir
        .to_str()
        .ok_or("temporary path must be valid UTF-8")?
        .to_string();
    let pair = Command::new(env!("CARGO_BIN_EXE_thehole-tunnel"))
        .args([
            "pair",
            "--endpoint",
            &addr.to_string(),
            "--map",
            "tcp:8080:9000",
            "--out",
            &output_dir,
        ])
        .output()?;
    assert!(
        pair.status.success(),
        "pair stderr: {}",
        String::from_utf8_lossy(&pair.stderr)
    );
    let config_path = dir.join("ingress.json");
    let config_arg = config_path
        .to_str()
        .ok_or("config path must be valid UTF-8")?;
    let doctor = Command::new(env!("CARGO_BIN_EXE_thehole-tunnel"))
        .args([
            "doctor",
            "--file",
            config_arg,
            "--json",
            "--timeout-ms",
            "500",
        ])
        .output()?;
    assert!(
        doctor.status.success(),
        "doctor stderr: {}",
        String::from_utf8_lossy(&doctor.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&doctor.stdout)?;
    let checks = value["checks"]
        .as_array()
        .ok_or("checks must be an array")?;
    for name in ["plan", "identity", "endpoint"] {
        assert!(
            checks.iter().any(|check| {
                check["name"].as_str() == Some(name) && check["status"].as_str() == Some("ok")
            }),
            "missing {name} check: {value}"
        );
    }
    assert!(value["tunnel_id"].as_str().is_some());
    assert_eq!(value["path"], serde_json::Value::Null);
    let contents = std::fs::read_to_string(&config_path)?;
    let config: serde_json::Value = serde_json::from_str(&contents)?;
    let key = config["identity"]["key"]
        .as_str()
        .ok_or("identity key missing")?;
    assert!(!String::from_utf8_lossy(&doctor.stdout).contains(key));
    drop(listener);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
