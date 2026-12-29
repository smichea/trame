"""Exercise Trame's Rust workflow on a temporary copy of examples/parcel."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--trame", type=Path, default=ROOT / "target/release/trame")
    exe = parser.parse_args().trame.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="trame-parcel-") as tmp:
        work = Path(tmp) / "parcel"
        shutil.copytree(ROOT / "examples/parcel", work, ignore=shutil.ignore_patterns("target"))

        def daily(mode, expect_success=True):
            proc = subprocess.run([exe, "daily", ".", mode], cwd=work, capture_output=True)
            require(proc.stdout, proc.stderr.decode() or f"{mode} did not return a report")
            report = json.loads(proc.stdout)
            require(report["ok"] == expect_success == (proc.returncode == 0), proc.stdout.decode())
            return report["packages"]

        subprocess.run([exe, "plan", ".", "rates/src/lib.rs"], cwd=work, check=True)
        reference = daily("record")
        count = sum(row["coverage"]["active"] for row in reference.values())
        require(len(reference) == 3 and count == 5, "Expected three packages and five active tests")
        original = (work / "rates/src/lib.rs").read_text()
        require(original.count("grams <= 500") == 1, "The postage example has changed")
        for condition, ok in [("grams < 501", True), ("grams < 500", False)]:
            print(f"\nEdit: {condition}")
            (work / "rates/src/lib.rs").write_text(original.replace("grams <= 500", condition))
            local = daily("local", ok)
            checked = daily("certify", ok)
            require(local["parcel-labels"]["tests"]["unchanged"], "Labels should be unchanged")
            selected = []
            failures = []
            for name, row in local.items():
                tests = row["tests"]
                comparison = checked[name]["tests"]
                require(not comparison["missed"] and not comparison["unstable"], comparison)
                require(tests.get("failures", []) == comparison["failures"], comparison)
                selected.extend(tests.get("selected", []))
                failures.extend(tests.get("failures", []))
            expected = {"lib:parcel_rates::tests::weight_boundary", "lib:parcel_checkout::order_total"}
            require(set(selected) == expected, selected)
            require(set(failures) == (set() if ok else expected), failures)
            total = sum(row["tests"]["reference_run"] for row in checked.values())
            require(total == count, "The reference suite changed")
            print(f"Local selection: {len(selected)}/{count} tests")
            for test in sorted(selected):
                print(" ", test, "FAIL" if test in failures else "PASS")
            print(f"Full comparison: {total} tests, {len(failures)} failures, 0 missed, 0 unstable")
    print("\nDemo passed. The deliberate regression was caught in both packages.")


if __name__ == "__main__":
    main()
