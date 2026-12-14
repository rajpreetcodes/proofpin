use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn invoke(dir: &Path, args: &[&str], code: i32) -> Value {
    let result = Command::new(env!("CARGO_BIN_EXE_proofpin"))
        .args(args)
        .current_dir(dir)
        .env_remove("CARGO_TARGET_DIR")
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(code), "{args:?}: {result:?}");
    serde_json::from_slice(&result.stdout).unwrap()
}

#[test]
fn a_fresh_agent_checks_the_last_observation() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    fs::create_dir(d.join("src")).unwrap();
    fs::write(
        d.join("Cargo.toml"),
        "[package]\nname='sample'\nversion='0.1.0'\nedition='2024'\n",
    )
    .unwrap();
    fs::write(
        d.join("Cargo.lock"),
        "version = 4\n[[package]]\nname = \"sample\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    let file = d.join("src/main.rs");
    let initial =
        "fn main(){} #[test] fn green(){println!(\"PRIVATE_LOG\");} #[test] #[ignore] fn later(){}";
    fs::write(&file, initial).unwrap();
    assert_eq!(invoke(d, &["status"], 4)["state"], "missing");
    let empty = invoke(d, &["test", "--filter", "typo"], 3);
    assert_eq!(empty["outcome"], "empty");
    assert_eq!(empty["cargo_exit"], 0);
    assert_eq!(
        invoke(d, &["test", "--filter", "green"], 0)["counts"]["passed"],
        1
    );
    assert_eq!(invoke(d, &["status"], 4)["state"], "scope_mismatch");
    let full = invoke(d, &["test"], 0);
    assert_eq!(full["counts"]["ignored"], 1);
    assert_eq!(invoke(d, &["status"], 0)["state"], "inputs_match");
    assert_eq!(
        invoke(d, &["status", "--release"], 4)["state"],
        "scope_mismatch"
    );
    let receipt = d.join("target/proofpin/latest.json");
    assert!(
        !fs::read_to_string(&receipt)
            .unwrap()
            .contains("PRIVATE_LOG")
    );
    fs::write(d.join("src/new.rs"), "// new input").unwrap();
    assert_eq!(invoke(d, &["status"], 4)["changes"]["count"], 1);
    fs::remove_file(d.join("src/new.rs")).unwrap();
    fs::write(&file, format!("{initial}\n// edited")).unwrap();
    assert_eq!(invoke(d, &["status"], 4)["state"], "stale");
    fs::write(
        &file,
        "fn main(){} #[test] fn red(){panic!(\"PRIVATE_LOG\");}",
    )
    .unwrap();
    assert_eq!(invoke(d, &["test"], 1)["outcome"], "failed");
    assert!(
        !fs::read_to_string(&receipt)
            .unwrap()
            .contains("PRIVATE_LOG")
    );
    assert_eq!(invoke(d, &["status"], 4)["previous_outcome"], "failed");
    fs::write(&file,r#"fn main(){} #[test] fn mutation(){std::fs::write("src/generated.rs","// made in test").unwrap();}"#).unwrap();
    assert_eq!(invoke(d, &["test"], 4)["outcome"], "changed_during_run");
    fs::write(receipt, "null").unwrap();
    assert_eq!(invoke(d, &["status"], 4)["state"], "incomplete");
}
