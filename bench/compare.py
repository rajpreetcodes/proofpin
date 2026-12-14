"""Compare process output on trusted Cargo packages. No transcripts are saved."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import statistics
import subprocess
import time

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "target/release" / ("proofpin.exe" if os.name == "nt" else "proofpin")


def run(args, cwd):
    start = time.perf_counter_ns()
    result = subprocess.run(args, cwd=cwd, capture_output=True, timeout=180)
    elapsed = time.perf_counter_ns() - start
    return result.stdout, {"exit": result.returncode, "bytes": len(result.stdout) + len(result.stderr), "ns": elapsed}


def compare(project, runs):
    commands = {
        "cargo": ["cargo", "test", "--locked", "--color", "never"],
        "quiet": ["cargo", "test", "--locked", "--quiet", "--color", "never"],
        "proofpin": [BIN, "test"],
    }
    series = {name: [] for name in [*commands, "status"]}
    order = list(commands)
    for i in range(runs + 1):
        counts = {}
        for name in order:
            stdout, sample = run(commands[name], project)
            if name == "proofpin":
                result = json.loads(stdout)
                counts[name] = result["counts"]["passed"]
                if (result["outcome"],sample["exit"]) not in (("passed",0),("empty",3)):
                    raise ValueError(result["outcome"])
                history, read = run([BIN, "status"], project)
                status = json.loads(history)
                if (status["state"] != "inputs_match" or status["reran_tests"]
                        or status["previous_outcome"] != result["outcome"]
                        or read["exit"] != (0 if counts[name] else 4)):
                    raise ValueError("unexpected handoff state")
                if i:
                    series["status"].append(read)
            else:
                totals = re.findall(rb"test result: ok\. (\d+) passed", stdout)
                if sample["exit"] or not totals:
                    raise ValueError("Cargo check failed or provided no summaries")
                counts[name] = sum(map(int, totals))
            if i:
                series[name].append(sample)
        if len(set(counts.values())) != 1:
            raise ValueError(counts)
        order = order[1:] + order[:1]
    medians = {name: {k: statistics.median(v[k] for v in values) for k in ("bytes", "ns")}
               for name, values in series.items()}
    print(project.name, counts["cargo"], medians, flush=True)
    return dict(package=project.name, passed=counts["cargo"], medians=medians, samples=series)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("projects", nargs="+", type=Path)
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    if not 1 <= args.runs <= 20 or args.output.exists():
        parser.error("choose 1 to 20 runs and an unused output file")
    report = dict(binary_sha256=hashlib.sha256(BIN.read_bytes()).hexdigest(),
                  cargo=subprocess.check_output(["cargo", "-V"], text=True).strip(),
                  runs=args.runs, cases=[compare(p.resolve(), args.runs) for p in args.projects])
    with args.output.open("x", encoding="utf8") as stream:
        json.dump(report, stream, indent=2)
        stream.write("\n")
