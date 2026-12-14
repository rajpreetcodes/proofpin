<p align="center">
  <img src="assets/proofpin.png" alt="Proofpin" width="760">
</p>

<h3 align="center">Did the tests actually run?</h3>

<p align="center">
  Proofpin catches empty Cargo test runs and tells the next coding agent what changed since the last run.
</p>

<p align="center">
  <a href="https://github.com/rajpreetcodes/proofpin/actions/workflows/ci.yml"><img alt="Rust checks on Linux and Windows" src="https://github.com/rajpreetcodes/proofpin/actions/workflows/ci.yml/badge.svg"></a>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#try-it">Try it</a> ·
  <a href="#agent-handoffs">Agent handoffs</a> ·
  <a href="#benchmarks">Benchmarks</a> ·
  <a href="#exit-codes">Exit codes</a>
</p>

A typo in a test name can leave a coding agent with a successful command and **zero tests run**. Try the same filter on Proofpin's own four tests.

```console
$ cargo test --locked --quiet definitely_no_such_test
# Exit 0    0 passed, 4 filtered out

$ proofpin test --filter definitely_no_such_test
# Exit 3    empty, 0 passed, 4 filtered out

$ proofpin test
# Exit 0    passed, 4 passed across 2 binaries
```

The comments summarize the runs. Proofpin writes one line of JSON per completed check, keeps the latest result locally and needs no model, account or background service.

## Install

With a current stable Rust toolchain and Git installed, run

```sh
cargo install --git https://github.com/rajpreetcodes/proofpin --locked
```

Run Proofpin from a **trusted Rust package root** with a `Cargo.lock` and the standard Rust test harness. The `test` command executes the project's code.

## Try it

Use Proofpin itself as a sample package.

```sh
git clone https://github.com/rajpreetcodes/proofpin.git
cd proofpin
proofpin test --filter aggregate_binaries
proofpin status --filter aggregate_binaries
```

The first command inside the package runs one matching test. Here is its JSON output, formatted for readability.

```json
{
  "action": "test",
  "cargo_exit": 0,
  "changed_during_run": { "count": 0, "paths": [] },
  "counts": { "binaries": 2, "failed": 0, "filtered": 3, "ignored": 0, "passed": 1 },
  "observed_files": 6,
  "outcome": "passed",
  "scope": { "filter": "aggregate_binaries", "release": false }
}
```

Now run `proofpin status` **without the filter**. It returns `scope_mismatch` and exits 4. The one passing test says nothing about the other three. Run `proofpin test` to check the full suite.

## Agent handoffs

A second agent can read the last observation with `proofpin status` before deciding what to run. It compares file hashes and never invokes Cargo. Repeat the original `--release` and `--filter NAME` options to check the same scope.

| What happened | What the next agent sees |
| --- | --- |
| Same inputs and scope | `inputs_match` and the previous outcome, which can still be a failure |
| Someone edited a source file | `stale`, a change count and up to six paths |
| Different filter or build profile | `scope_mismatch` |
| No record or an interrupted run | `missing` or `incomplete` |

**Status is historical.** Run fresh tests whenever the task requires them. Each new attempt replaces the last observation, including when a test fails.

For agents that support skills, copy [`skills/proofpin`](skills/proofpin/SKILL.md) into the project's `.agents/skills/` directory with `proofpin` on PATH. For other agents, add this to your project instructions.

> When reporting Rust tests, include the pass count, profile and filter. Check the Proofpin exit code and JSON. If the run is empty, verify the filter and look for the project's actual test command. Always label results from `proofpin status` as historical.

## Benchmarks

![Rowkeep output in bytes for 14 passing tests. Cargo 1,509, quiet Cargo 353, Proofpin 228.](assets/output.svg)

On [Rowkeep](https://github.com/rajpreetcodes/rowkeep), Proofpin emitted **84.9% fewer bytes than Cargo** and **35.4% fewer than quiet Cargo**. The extra checks cost 76 ms on the median run. Proofpin took longer on all three packages.

| Package | Passed | Cargo bytes | Quiet bytes | Proofpin bytes | Cargo time | Proofpin time | Status only |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Archive Lab | 0 | 308 | 113 | 225 | 148 ms | 164 ms | 12.0 ms |
| Rowkeep | 14 | 1,509 | 353 | 228 | 1,478 ms | 1,554 ms | 11.3 ms |
| Proofpin | 4 | 733 | 229 | 226 | 1,892 ms | 2,041 ms | 9.8 ms |

[Archive Lab](https://github.com/rajpreetcodes/archive-lab) was the interesting exception. Quiet Cargo printed the fewest bytes and exited successfully with zero tests, even without a filter. Proofpin flagged the empty run. Archive Lab uses a separate PowerShell verification script.

[Raw samples and binary hash](bench/windows-2026-12-14.json) · [Benchmark script](bench/compare.py)

Windows, December 14, 2026. Medians of three runs after one warmup per command, with rotating execution order. Bytes include stdout and stderr. Token usage and memory were unmeasured. Status only reads the previous result and checks files.

<details>
<summary>Reproduce the comparison</summary>

From a fresh checkout, with Python 3 available, run

```sh
cargo build --release --locked
python bench/compare.py . --runs 3 --output target/comparison.json
```

To compare all three packages, clone Archive Lab and Rowkeep alongside this repository and replace `.` with `../archive-lab ../rowkeep .`. Review the packages before running their tests. The script checks that the pass counts agree, updates local receipts and requires an unused output filename.

</details>

## Exit codes

| Exit | Meaning | Next step |
| ---: | --- | --- |
| 0 | `test` passed at least one test, or `status` matched a previous pass | Report the scope and whether this was a fresh run. |
| 1 | `failed` | Inspect stderr and `cargo_exit`. |
| 2 | Argument, tool or I/O error | Check stderr. JSON may be unavailable. |
| 3 | `empty`, including ignored-only runs | Check the test name and the project's test procedure. |
| 4 | `inconclusive`, `changed_during_run` or no matching historical pass | Inspect the harness, file changes and scope before rerunning. |

## What Proofpin checks

- **Execution.** Runs `cargo test --locked --quiet --color never` with an optional release profile and one substring filter. It pairs test headers with summaries across binaries. A nonzero Cargo exit takes priority over any apparent passes.
- **Inputs.** Compares SHA-256 hashes before and after testing. It watches the root manifest, lockfile, toolchain files, build script, root main and lib sources, local Cargo config and files under `src`, `tests`, `benches`, `examples` and `fixtures`. Untracked files count. Links and special files are unsupported. Limits are 10,000 files, 256 MiB and 32 directory levels.
- **Local data.** The latest record lives in `target/proofpin/latest.json`. It contains paths, hashes, time, scope, counts and outcome. It omits source contents and raw logs. Cargo stderr and a bounded tail of failed stdout can still appear in the terminal. Keep `target/` out of version control.

Use this for a single package. Workspaces, custom harnesses, environment and compiler changes, external inputs, live services and edits reverted between scans can escape detection. Local records are editable and unsigned. A passing count cannot establish test coverage.

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --locked --release
```

The [integration test](tests/agent.rs) creates a temporary Rust package and checks what a second agent sees after empty, filtered, successful, stale, failed and interrupted runs.

## Related work

[Context Mode](https://github.com/mksglu/context-mode) helps agents search tool output. [Cargo nextest](https://nexte.st/docs/running/) offers a no-tests policy. Proofpin works independently with ordinary Cargo and records enough information to compare two sessions.
