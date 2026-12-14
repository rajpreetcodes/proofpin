use crate::Result;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

pub type Files = BTreeMap<String, String>;

fn check_path(path: &Path) -> Result<fs::Metadata> {
    let info = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if info.file_attributes() & 0x400 != 0 {
            return Err("reparse point in observed scope".into());
        }
    }
    if info.is_symlink() {
        return Err("link in observed scope".into());
    }
    Ok(info)
}

pub fn directory(path: &Path) -> Result<()> {
    if !check_path(path)?.is_dir() {
        return Err("expected a directory".into());
    }
    Ok(())
}

pub fn regular(path: &Path) -> Result<()> {
    if !check_path(path)?.is_file() {
        return Err("expected a regular file".into());
    }
    Ok(())
}

fn add(path: &Path, depth: usize, files: &mut Files, budget: &mut u64) -> Result<()> {
    let name = path.to_str().ok_or("non-UTF-8 filename in scope")?;
    if depth > 32 || name.len() > 1024 || files.len() >= 10_000 {
        return Err("snapshot limits exceeded".into());
    }
    let info = check_path(path)?;
    if info.is_dir() {
        for entry in fs::read_dir(path)? {
            add(&entry?.path(), depth + 1, files, budget)?;
        }
    } else if info.is_file() {
        if info.len() > *budget {
            return Err("snapshot exceeds 256 MiB".into());
        }
        let mut hash = Sha256::new();
        let mut input = File::open(path)?.take(info.len() + 1);
        let mut chunk = [0u8; 16384];
        let mut read = 0;
        loop {
            let n = input.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            hash.update(chunk.get(..n).ok_or("invalid byte count")?);
            read += n as u64;
        }
        if read != info.len() {
            return Err("input resized while hashing".into());
        }
        *budget -= read;
        let mut hex = Vec::with_capacity(64);
        for byte in hash.finalize() {
            write!(hex, "{byte:02x}")?;
        }
        files.insert(name.to_owned(), String::from_utf8(hex)?);
    } else {
        return Err("special file in observed scope".into());
    }
    Ok(())
}

// Observe a fixed single-package scope. Ignore build output and VCS state.
pub fn capture() -> Result<Files> {
    let mut files = Files::new();
    let mut budget = 256 * 1024 * 1024;
    regular(Path::new("Cargo.toml"))?;
    for path in [
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain",
        "rust-toolchain.toml",
        "build.rs",
        "main.rs",
        "lib.rs",
        "src",
        "tests",
        "benches",
        "examples",
        "fixtures",
        ".cargo/config",
        ".cargo/config.toml",
    ] {
        let path = Path::new(path);
        if path.starts_with(".cargo") && Path::new(".cargo").try_exists()? {
            directory(Path::new(".cargo"))?;
        }
        if path.try_exists()? {
            add(path, 0, &mut files, &mut budget)?;
        }
    }
    Ok(files)
}

#[derive(Serialize)]
pub struct Delta<'a> {
    pub count: usize,
    pub paths: Vec<&'a str>,
}

pub fn diff<'a>(old: &'a Files, new: &'a Files) -> Delta<'a> {
    let mut changes = Delta {
        count: 0,
        paths: Vec::new(),
    };
    for path in old
        .keys()
        .filter(|p| old.get(*p) != new.get(*p))
        .chain(new.keys().filter(|p| !old.contains_key(*p)))
    {
        changes.count += 1;
        if changes.paths.len() < 6 {
            changes.paths.push(path);
        }
    }
    changes
}
