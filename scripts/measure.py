"""Measure standalone builds and resident updates, including protocol overhead."""

import argparse
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
from time import perf_counter_ns

ROOT = Path(__file__).resolve().parents[1]


def summary(samples):
    return {"median_ms": statistics.median(samples)/1e6,
            "p95_ms": sorted(samples)[math.ceil(.95*len(samples))-1]/1e6,
            "samples_ns": samples}


def resident(cli, samples, first, second):
    timings = []
    with subprocess.Popen([cli, "serve"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          text=True) as server:
        try:
            for i in range(samples+1):
                req = json.dumps({"id":i, "op":"update", "source": first if i%2 == 0 else second})
                start = perf_counter_ns()
                server.stdin.write(req+"\n")
                server.stdin.flush()
                answer = json.loads(server.stdout.readline())
                duration = perf_counter_ns()-start
                if answer.get("id") != i or "error" in answer:
                    raise RuntimeError(answer)
                stats = answer["result"]
                if i > 0:
                    if stats["changed_interfaces"] or len(stats["checked"]) != 1:
                        raise RuntimeError(f"expected a single body change, got {stats}")
                    timings.append(duration)
        finally:
            server.stdin.close()
    if server.returncode:
        raise RuntimeError("resident service failed")
    return dict(summary(timings), reused=stats["reused"], checked=stats["checked"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--trame", type=Path, default=ROOT/"target/release/trame")
    parser.add_argument("--source", type=Path, default=ROOT/"examples/geometry.trame")
    parser.add_argument("--samples", type=int, default=21)
    args = parser.parse_args()
    if args.samples < 3:
        parser.error("at least three samples")
    cli = args.trame.resolve()
    text = args.source.read_text()
    if " = target / factor" in text:
        modified = text.replace(" = target / factor", " = target", 1)
    elif " = distance / factor" in text:
        modified = text.replace(" = distance / factor", " = distance", 1)
    else:
        parser.error("use examples/geometry.trame or the Osage view contract")
    results = {}
    cold, warm = [], []
    with tempfile.TemporaryDirectory() as tmp:
        env = dict(os.environ, XDG_CACHE_HOME=str(Path(tmp)/"cache"))
        for i in range(args.samples):
            src = Path(tmp)/f"case{i}.trame"
            src.write_text(text)
            for phase in (cold, warm):
                start = perf_counter_ns()
                row = subprocess.check_output([cli, "build", src], env=env)
                phase.append(perf_counter_ns()-start)
                result = json.loads(row)
                if (phase is cold) != result["written"]:
                    raise RuntimeError("unexpected build output rewrite")
                if phase is warm and result["stats"]["checked"]:
                    raise RuntimeError("missing persistent cache reuse")
        results["cold_process"] = summary(cold)
        results["warm_process"] = summary(warm)

    large = "type V = finite(0, 7)\n"+"".join(
        f"fn pick_{i}(x: V, y: V) -> _ = x\n" for i in range(1000))
    results["resident_edit"] = resident(cli, args.samples, text, modified)
    results["resident_1000"] = resident(cli, args.samples, large, large.replace(
        "pick_500(x: V, y: V) -> _ = x", "pick_500(x: V, y: V) -> _ = y"))
    print(json.dumps(results,indent=2))


if __name__ == "__main__":
    main()
