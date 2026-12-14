use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::{self, BufRead, Read, Write};

#[derive(Default, Serialize, Deserialize, Debug)]
pub struct Counts {
    pub binaries: u64,
    pub passed: u64,
    pub failed: u64,
    pub ignored: u64,
    pub filtered: u64,
}

#[derive(Default)]
pub struct Observation {
    pub counts: Counts,
    pending: Option<u64>,
    invalid: bool,
    tail: VecDeque<String>,
}

fn count(field: &str, unit: &str) -> Option<u64> {
    field
        .strip_suffix(unit)?
        .trim()
        .parse::<u32>()
        .ok()
        .map(u64::from)
}

impl Observation {
    fn summary(&mut self, line: &str) -> Option<()> {
        let (outcome, detail) = line.strip_prefix("test result: ")?.split_once(". ")?;
        let mut fields = detail.split("; ");
        let passed = count(fields.next()?, " passed")?;
        let failed = count(fields.next()?, " failed")?;
        let ignored = count(fields.next()?, " ignored")?;
        let measured = count(fields.next()?, " measured")?;
        let filtered = count(fields.next()?, " filtered out")?;
        if self.pending.take()? != passed + failed + ignored + measured
            || !matches!((outcome, failed), ("ok", 0) | ("FAILED", 1..))
        {
            return None;
        }
        self.counts.binaries += 1;
        self.counts.passed += passed;
        self.counts.failed += failed;
        self.counts.ignored += ignored;
        self.counts.filtered += filtered;
        Some(())
    }

    pub fn read(mut reader: impl BufRead) -> io::Result<Self> {
        let mut obs = Self::default();
        let mut bytes = Vec::new();
        loop {
            bytes.clear();
            if reader.by_ref().take(65536).read_until(b'\n', &mut bytes)? == 0 {
                break;
            }
            if !bytes.ends_with(b"\n") && bytes.len() == 65536 {
                obs.invalid = true;
                reader.skip_until(b'\n')?;
                continue;
            }
            let text = String::from_utf8_lossy(&bytes);
            let line = text.trim_end();
            if let Some(s) = line.strip_prefix("running ") {
                let n = count(s, " tests").or_else(|| count(s, " test"));
                if obs.pending.is_some() || n.is_none() {
                    obs.invalid = true;
                }
                obs.pending = n;
            } else if line.starts_with("test result:") && obs.summary(line).is_none() {
                obs.invalid = true;
            }
            if !line.is_empty() {
                if obs.tail.len() == 16 {
                    obs.tail.pop_front();
                }
                obs.tail.push_back(line.chars().take(320).collect());
            }
        }
        Ok(obs)
    }

    pub fn outcome(&self, success: bool) -> &'static str {
        if !success || self.counts.failed > 0 {
            "failed"
        } else if self.invalid || self.pending.is_some() || self.counts.binaries == 0 {
            "inconclusive"
        } else if self.counts.passed == 0 {
            "empty"
        } else {
            "passed"
        }
    }

    pub fn diagnostics(&self) -> io::Result<()> {
        let mut err = io::stderr().lock();
        for line in &self.tail {
            writeln!(err, "{line}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASS: &str = "running 1 test\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4 filtered out; finished in 0.00s\n";
    const EMPTY: &str = "running 0 tests\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 2 filtered out; finished in 0.00s\n";

    #[test]
    fn aggregate_binaries() {
        let result = Observation::read(format!("{EMPTY}{PASS}{PASS}").as_bytes()).unwrap();
        assert_eq!(result.outcome(true), "passed");
        assert_eq!(
            (
                result.counts.binaries,
                result.counts.passed,
                result.counts.filtered
            ),
            (3, 2, 10)
        );
        assert_eq!(result.outcome(false), "failed");
    }
    #[test]
    fn reject_unreliable_output() {
        for s in [
            "",
            "not libtest",
            "running 1 test\n",
            &PASS.replace("1 passed", "2 passed"),
            &format!("{PASS}running 3 tests\n"),
            &PASS.replace("running 1 test\n", ""),
        ] {
            assert_eq!(
                Observation::read(s.as_bytes()).unwrap().outcome(true),
                "inconclusive"
            );
        }
    }
    #[test]
    fn empty_or_ignored_is_not_a_pass() {
        for s in [
            EMPTY,
            &PASS.replace(
                "1 passed; 0 failed; 0 ignored",
                "0 passed; 0 failed; 1 ignored",
            ),
        ] {
            assert_eq!(
                Observation::read(s.as_bytes()).unwrap().outcome(true),
                "empty"
            );
        }
    }
}
