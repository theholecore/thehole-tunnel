use std::{
    error::Error,
    fs,
    path::Path,
    process::{Command, Output},
};
type Result<T> = std::result::Result<T, Box<dyn Error>>;
fn execute(path: &Path, args: &[&str]) -> Result<Output> {
    Ok(Command::new(env!("CARGO_BIN_EXE_thehole-tunnel"))
        .current_dir(path)
        .args(args)
        .output()?)
}
#[test]
fn rejects_bad_mappings() -> Result<()> {
    let path = std::env::temp_dir();
    for bad in [
        "tcp:0:1",
        "raw:443:80",
        "udp:1234:0",
        "tcp:7443:9000",
        "rr:1234:9000",
        "tcp:1234:1,1",
        "udp:1234:1,2",
        "tcp:1234:1,2,3,4,5",
    ] {
        assert!(
            !execute(
                &path,
                &["pair", "--endpoint", "127.0.0.1:7443", "--map", bad]
            )?
            .status
            .success()
        );
    }
    Ok(())
}
#[test]
fn pair_is_private_distinct_and_not_overwritten() -> Result<()> {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&root)?;
    let args = [
        "pair",
        "--endpoint",
        "127.0.0.1:7443",
        "--map",
        "tcp:1280:8800",
    ];
    assert!(execute(&root, &args)?.status.success());
    for name in ["ingress.json", "exit.json"] {
        assert!(execute(&root, &["check", name])?.status.success());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(root.join(name))?.permissions().mode() & 0o077,
                0
            );
        }
    }
    let a: serde_json::Value = serde_json::from_slice(&fs::read(root.join("ingress.json"))?)?;
    let b: serde_json::Value = serde_json::from_slice(&fs::read(root.join("exit.json"))?)?;
    assert_ne!(a["identity"]["key"], b["identity"]["key"]);
    assert_eq!(a["plan"]["peer_cert"], b["identity"]["cert"]);
    assert!(!execute(&root, &args)?.status.success());
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn rejects_unsupported_pool_settings() -> Result<()> {
    for (transport, pool, map) in [
        ("tcp", "1", "udp"),
        ("tcpmux", "0", "udp"),
        ("quic", "4", "tcp"),
        ("auto", "3", "tcp"),
        ("wss", "2", "udp"),
        ("h2", "9", "tcp"),
    ] {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&root)?;
        let result = execute(
            &root,
            &[
                "pair",
                "--endpoint",
                "127.0.0.1:7443",
                "--map",
                &format!("{map}:1234:2345"),
                "--transport",
                transport,
                "--pool",
                pool,
            ],
        )?;
        assert!(!result.status.success());
        assert!(!root.join("ingress.json").exists());
        fs::remove_dir(&root)?;
    }
    Ok(())
}
