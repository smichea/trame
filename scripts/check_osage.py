"""Reproduce the Osage pilot. Only the disposable copy is mutated."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import statistics

PROJECT = Path(__file__).resolve().parents[1]
PACKAGE = "crates/osage-geometry"
DETAIL = PACKAGE + "/src/detail.rs"
RULES = PACKAGE + "/src/contracts.rs"
CARGO = ["cargo", "test", "--frozen", "--lib", "-p", "osage-geometry"]

# Each timed command edits the private condition to an equivalent form,
# waits for compilation, linking and the full library suite, then exits.
EDIT = """
from pathlib import Path
import subprocess
path = Path({path!r})
before = 'if step.cost.0 > budget.triangles - triangles'
after = 'if budget.triangles - triangles < step.cost.0'
text = path.read_text()
if text.count(before) + text.count(after) != 1:
    raise SystemExit("unrecognised budget comparison")
path.write_text(text.replace(before, after) if before in text else text.replace(after, before))
subprocess.run({cargo!r} + ['--quiet'], check=True)
"""


def check_mutation(cli, snapshot, root, file, old, new, expected):
    path = root / file
    original = path.read_text()
    if original.count(old) != 1:
        raise RuntimeError(f"mutation site changed in {file}")
    try:
        path.write_text(original.replace(old, new))
        result = subprocess.run([cli, "qualify", ".", snapshot], cwd=root,
                                text=True, capture_output=True)
        if not result.stdout:
            raise RuntimeError(result.stderr)
        report = json.loads(result.stdout)
        if (result.returncode == 0 or report["missed"] or report["unstable"]
                or not any(name.endswith(expected) for name in report["failures"])):
            raise RuntimeError(f"mutation missed or failed to build\n{result.stdout}\n{result.stderr}")
        print(json.dumps(report), flush=True)
        return report
    finally:
        path.write_text(original)


def run():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("osage", type=Path)
    parser.add_argument("--trame", type=Path, default=PROJECT/"target/debug/trame")
    parser.add_argument("--out", type=Path, default=PROJECT/".trame")
    parser.add_argument("--samples", type=int, default=7)
    parser.add_argument("--max-regression", type=float, default=30)
    args = parser.parse_args()
    root = args.osage.resolve()
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    cli = args.trame.resolve()

    def trame(*cmd, cwd=root, capture=False):
        result = subprocess.run([cli,*cmd], cwd=cwd, check=True, text=True,
                                stdout=subprocess.PIPE if capture else None)
        return result.stdout

    trame("check", PACKAGE+"/view.trame", RULES)
    original = json.loads(trame("mutate", PACKAGE+"/view.trame", capture=True))
    enriched = out / "view.trame"
    enriched.write_text((root/PACKAGE/"view.trame").read_text()
                        + "\ncase retained_threshold(12, 4) = 3\n")
    checked = json.loads(trame("mutate", enriched, capture=True))
    print("Mutants killed before/after adding a division example",
          original["killed"], checked["killed"], flush=True)
    (out/"mutations.json").write_text(json.dumps({"original":original,"with_case":checked}))
    if checked["survived"]:
        raise RuntimeError("arithmetic mutation survived the added example")
    graph = trame("graph", ".", capture=True)
    (out/"osage.json").write_text(graph)
    print(f"{len(json.loads(graph)['packages'])} workspace packages",flush=True)
    current = trame("plan", ".", DETAIL, capture=True)
    if current != trame("plan", out/"osage.json", DETAIL, capture=True):
        raise RuntimeError("saved graph and live plan disagree")
    print(current, flush=True)
    coverage = trame("cover", ".", "osage-geometry", capture=True)
    (out/"coverage.json").write_text(coverage)
    budget_line = next(i for i,s in enumerate((root/DETAIL).read_text().splitlines(),1)
                       if "PixelTarget::new(budget.target_px)" in s)
    trame("focus", out/"coverage.json", DETAIL, str(budget_line))
    subprocess.run(CARGO, cwd=root, check=True)

    with tempfile.TemporaryDirectory(prefix="trame-osage-") as tmp:
        demo = Path(tmp)
        shutil.copytree(root/PACKAGE, demo/PACKAGE, symlinks=True,
                        ignore=shutil.ignore_patterns("target",".git"))
        if any(p.is_symlink() for p in (demo/PACKAGE).rglob("*")):
            raise RuntimeError("unexpected symlink in the isolated package")
        (demo/"Cargo.toml").write_text(
            '[workspace]\nresolver="3"\nmembers=["crates/osage-geometry"]\n'
            '[workspace.package]\nversion="0.1.0"\nedition="2024"\n'
            'rust-version="1.90"\nrepository="https://github.com/smichea/osage"\n')
        subprocess.run(["cargo","generate-lockfile","--offline"],cwd=demo,check=True)
        trame("test", ".", DETAIL, cwd=demo)
        snapshot = out / "geometry.json"
        trame("record", ".", "osage-geometry", snapshot, cwd=demo)
        budget = check_mutation(cli,snapshot,demo,DETAIL,"if step.cost.0 > budget.triangles - triangles",
                       "if step.cost.0 >= budget.triangles - triangles",
                       "exact_floor_and_overflow_never_return_a_partial_plan")
        pixels = check_mutation(cli,snapshot,demo,RULES,"value.is_finite() && value >= 0.0","value >= 0.0",
                       "infinite_pixel_target_is_invalid_even_for_an_empty_view")
        memory = check_mutation(cli, snapshot, demo, PACKAGE+"/src/indexed.rs",
                                " + size_of_val(self.draws())", "",
                                "charge_shared_payload_once_and_every_placement_in_selection_order")
        (out/"qualification.json").write_text(json.dumps(
            {"budget":budget, "pixels":pixels, "memory":memory}, indent=2))
        (demo/"edit.py").write_text(EDIT.format(path=DETAIL,cargo=CARGO))
        trame("bench",out/"edits.jsonl","geometry-edit-v1",str(args.samples),
              str(args.max_regression),"--",sys.executable,"edit.py",cwd=demo)

        # Compare an already compiled edit against the same full suite.
        # Alternate order to distribute effects of load on a shared machine.
        path = demo/DETAIL
        path.write_text(path.read_text().replace("if step.cost.0 > budget.triangles - triangles",
                                               "if budget.triangles - triangles < step.cost.0"))
        subprocess.run(CARGO, cwd=demo, capture_output=True, check=True)
        proposal = json.loads(trame("affected", ".", snapshot, cwd=demo, capture=True))
        if not proposal["changed"] or proposal["fallback"]:
            raise RuntimeError("expected an indexed body edit")
        costs = {"quick": [], "full": []}
        commands = {"quick": [cli, "quick", ".", snapshot], "full": CARGO}
        for i in range(args.samples):
            for mode in (["quick", "full"] if i%2 else ["full", "quick"]):
                start = time.perf_counter_ns()
                subprocess.run(commands[mode], cwd=demo, capture_output=True, check=True)
                costs[mode].append(time.perf_counter_ns()-start)
        (out/"selection.json").write_text(json.dumps({"proposal":proposal, "ns":costs}))
        print("Warm median ms", {k:statistics.median(v)/1e6 for k,v in costs.items()})
        (out/"report.html").write_text(trame("report",snapshot,out/"edits.jsonl",capture=True))


if __name__ == "__main__":
    run()
