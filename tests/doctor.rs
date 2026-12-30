use std::{error::Error, net::TcpListener, process::Command};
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
