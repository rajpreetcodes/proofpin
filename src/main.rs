#![forbid(unsafe_code)]

mod harness;
mod snapshot;

use harness::{Counts, Observation};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};
use tempfile::NamedTempFile;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const DIR: &str = "target/proofpin";
const RECORD: &str = "target/proofpin/latest.json";
const LIMIT: u64 = 16 * 1024 * 1024;
const HELP: &str = "proofpin test [--release] [--filter NAME]\nproofpin status [--release] [--filter NAME]\nRun at a trusted Rust package root. Status compares the last observation and never runs Cargo.";

#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
struct Scope {
    release: bool,
    filter: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Receipt {
    version: u8,
    scope: Scope,
    observed_at_unix: u64,
    outcome: String,
    cargo_exit: Option<i32>,
    counts: Counts,
    files: snapshot::Files,
}

fn output(value: serde_json::Value, code: u8) -> Result<u8> {
    writeln!(io::stdout().lock(), "{value}")?;
    Ok(code)
}

fn save(value: &impl Serialize) -> Result<()> {
    let mut tmp = NamedTempFile::new_in(DIR)?;
    serde_json::to_writer(&mut tmp, value)?;
    if tmp.as_file().metadata()?.len() > LIMIT {
        return Err("receipt too large".into());
    }
    tmp.flush()?;
    tmp.persist(RECORD)?;
    Ok(())
}

fn lock() -> Result<File> {
    snapshot::regular(Path::new("Cargo.toml"))?;
    for dir in ["target", DIR] {
        let p = Path::new(dir);
        if !p.try_exists()? {
            fs::create_dir(p)?;
        }
        snapshot::directory(p)?;
    }
    let path = Path::new(DIR).join("run.lock");
    if path.try_exists()? {
        snapshot::regular(&path)?;
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.try_lock().map_err(|_| "cannot acquire test lock")?;
    Ok(file)
}

fn cargo_path() -> Result<PathBuf> {
    let search = env::var_os("PATH").ok_or("PATH unavailable")?;
    let name = if cfg!(windows) { "cargo.exe" } else { "cargo" };
    env::split_paths(&search)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
        .ok_or_else(|| "Cargo missing from PATH".into())
}

fn test(scope: Scope) -> Result<u8> {
    let _lock = lock()?;
    // Supersede the previous result even if this attempt is interrupted.
    save(&Option::<Receipt>::None)?;
    let files = snapshot::capture()?;
    let mut command = Command::new(cargo_path()?);
    command.args(["test", "--locked", "--quiet", "--color", "never"]);
    if scope.release {
        command.arg("--release");
    }
    if let Some(name) = &scope.filter {
        command.arg(name);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().ok_or("Cargo pipe unavailable")?;
    let result = Observation::read(BufReader::new(stdout));
    let exit = child.wait()?;
    let obs = result?;
    let observed = obs.outcome(exit.success());
    if matches!(observed, "failed" | "inconclusive") {
        obs.diagnostics()?;
    }
    let now = snapshot::capture()?;
    let changes = snapshot::diff(&files, &now);
    let outcome = if changes.count > 0 && observed == "passed" {
        "changed_during_run"
    } else {
        observed
    };
    let code = match outcome {
        "passed" => 0,
        "failed" => 1,
        "empty" => 3,
        _ => 4,
    };
    let receipt = Receipt {
        version: 1,
        scope,
        observed_at_unix: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
        outcome: outcome.to_owned(),
        cargo_exit: exit.code(),
        counts: obs.counts,
        files,
    };
    save(&receipt)?;
    output(
        json!({"action":"test","outcome":outcome,"scope":receipt.scope,"counts":receipt.counts,
        "cargo_exit":receipt.cargo_exit,"observed_files":receipt.files.len(),
        "changed_during_run":snapshot::diff(&receipt.files,&now)}),
        code,
    )
}

fn status(scope: Scope) -> Result<u8> {
    for dir in ["target", DIR] {
        let p = Path::new(dir);
        if !p.try_exists()? {
            return output(json!({"action":"status","state":"missing"}), 4);
        }
        snapshot::directory(p)?;
    }
    let path = Path::new(RECORD);
    if !path.try_exists()? {
        return output(json!({"action":"status","state":"missing"}), 4);
    }
    snapshot::regular(path)?;
    let file = File::open(path)?;
    if file.metadata()?.len() > LIMIT {
        return Err("receipt too large".into());
    }
    let saved: Option<Receipt> = serde_json::from_reader(BufReader::new(file.take(LIMIT + 1)))?;
    let Some(r) = saved else {
        return output(json!({"action":"status","state":"incomplete"}), 4);
    };
    if r.version != 1 {
        return Err("unknown receipt format".into());
    }
    let now = snapshot::capture()?;
    let changes = snapshot::diff(&r.files, &now);
    let state = if r.scope != scope {
        "scope_mismatch"
    } else if changes.count > 0 {
        "stale"
    } else {
        "inputs_match"
    };
    let code = if state == "inputs_match"
        && r.outcome == "passed"
        && r.counts.passed > 0
        && r.counts.failed == 0
        && r.cargo_exit == Some(0)
    {
        0
    } else {
        4
    };
    output(
        json!({"action":"status","state":state,"previous_outcome":r.outcome,"scope":r.scope,
        "counts":r.counts,"observed_at_unix":r.observed_at_unix,"changes":changes,"reran_tests":false}),
        code,
    )
}

fn run() -> Result<u8> {
    let mut args = env::args_os().skip(1);
    let action = args.next().ok_or(HELP)?;
    if action == "--help" || action == "-h" {
        writeln!(io::stdout().lock(), "{HELP}")?;
        return Ok(0);
    }
    let mut scope = Scope::default();
    while let Some(arg) = args.next() {
        if arg == "--release" && !scope.release {
            scope.release = true;
        } else if arg == "--filter" && scope.filter.is_none() {
            let value = args.next().and_then(|a| a.into_string().ok()).ok_or(HELP)?;
            if value.is_empty()
                || value.len() > 256
                || value.starts_with('-')
                || value.contains(char::is_control)
            {
                return Err("invalid test filter".into());
            }
            scope.filter = Some(value);
        } else {
            return Err(HELP.into());
        }
    }
    match action.to_str() {
        Some("test") => test(scope),
        Some("status") => status(scope),
        _ => Err(HELP.into()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            let _ = writeln!(io::stderr().lock(), "proofpin: {err}");
            ExitCode::from(2)
        }
    }
}
