"""Measure resident and one-shot test selection on disposable Osage packages."""
import argparse
import json
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile
import time

CASES = {
    "osage-geometry": ("indexed.rs", " + size_of_val(self.draws())",
                       " + (size_of_val(self.draws()))", ""),
    "osage-sound-analysis": ("wav.rs", 'out.extend_from_slice(b"RIFF");',
                             'out.extend_from_slice(&[82, 73, 70, 70]);',
                             'out.extend_from_slice(b"FAIL");'),
}


def compare(cli, root, package, snapshot, count, local=False, rounds=1):
    name, before, valid, broken = CASES[package]
    path = root / "crates" / package / "src" / name
    original = path.read_text()
    if original.count(before) != 1:
        raise RuntimeError(f"unrecognised fixture {name}")
    samples = {"quick": [], "full": [], "cargo": [], "edit_quick": [], "edit_cargo": []}
    cargo = ["cargo", "test", "--lib", "--frozen", "-p", package, "--", "--test-threads=1"]
    with subprocess.Popen([cli, "test-server", root, snapshot], text=True,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as runner:
        def request(mode):
            if local:
                mode = {"quick":"local", "qualify":"certify"}.get(mode, mode)
            start = time.perf_counter_ns()
            runner.stdin.write(json.dumps({"op":mode})+"\n")
            runner.stdin.flush()
            row = json.loads(runner.stdout.readline())
            row["wall_ns"] = time.perf_counter_ns()-start
            if local and mode in ("local","certify") and row.get("profile")!="local":
                raise RuntimeError(row)
            if row.get("error") or row.get("missed") or row.get("unstable"):
                raise RuntimeError(row)
            return row
        try:
            path.write_text(original.replace(before, valid))
            first = request("qualify")
            if not (first["ok"] and 0 < first["selected_run"] < first["total"]):
                raise RuntimeError(first)
            # A local generation and a regular one use separate harnesses.
            # Benchmark a local rerun only against a plain Cargo suite.
            for i in range(count):
                order = ["quick","cargo"] if local else ["quick","full","cargo"]
                for mode in order[i%len(order):]+order[:i%len(order)]:
                    if mode == "cargo":
                        start = time.perf_counter_ns()
                        subprocess.run(cargo, cwd=root, capture_output=True, check=True)
                        samples[mode].append(time.perf_counter_ns()-start)
                    else:
                        row = request(mode)
                        if not row["ok"] or not row["reused"]:
                            raise RuntimeError(row)
                        samples[mode].append(row["wall_ns"])
            # Each strategy receives each equivalent implementation once.
            # Every transition changes the body, even from the server's view.
            variants = [valid]
            if package == "osage-geometry":
                variants.extend([" + size_of_val(self.draws()).wrapping_add(0)",
                                 " + std::mem::size_of_val(self.draws())"])
            else:
                variants.extend(['out.extend(b"RIFF".iter().copied());',
                                 'out.extend([82u8, 73, 70, 70]);'])
            sequence = [("quick", 1), ("cargo", 2), ("cargo", 0),
                        ("quick", 2), ("quick", 0), ("cargo", 1)]
            for step in range(rounds * len(sequence)):
                mode, index = sequence[step % len(sequence)]
                i = (index + step // len(sequence)) % len(variants)
                path.write_text(original.replace(before, variants[i]))
                start = time.perf_counter_ns()
                if mode == "quick":
                    row = request("quick")
                    if not row["ok"] or row["reused"] or not row["selected_run"]:
                        raise RuntimeError(row)
                else:
                    subprocess.run(cargo, cwd=root, capture_output=True, check=True)
                samples["edit_"+mode].append(time.perf_counter_ns()-start)
            path.write_text(original.replace(before, broken))
            fault = request("qualify")
            if fault["ok"] or not fault["failures"] or fault["reused"]:
                raise RuntimeError(fault)
        finally:
            runner.stdin.close()
            path.write_text(original)
    if runner.returncode:
        raise RuntimeError("test server failed")
    samples = {k:v for k,v in samples.items() if v}
    return {"local":local,"package":package, "first":first, "fault":fault, "samples_ns":samples,
            "median_ms":{k: statistics.median(v)/1e6 for k,v in samples.items()}}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("osage", type=Path)
    parser.add_argument("--trame", type=Path, default=Path("target/release/trame"))
    parser.add_argument("--samples", type=int, default=5)
    parser.add_argument("--package", choices=CASES)
    parser.add_argument("--local",action="store_true",help="measure the local profile and qualify against Cargo")
    parser.add_argument("--rounds", type=int, default=1, help="cycles of three equivalent body edits per strategy")
    parser.add_argument("--osage-profiles", action="store_true",
                        help="copy the package optimisation levels from Osage instead of the 1.0 benchmark settings")
    args = parser.parse_args()
    levels = {}
    if args.osage_profiles:
        import tomllib
        with (args.osage / "Cargo.toml").open("rb") as f:
            profiles = tomllib.load(f).get("profile", {})
        # These fixtures have no external dependencies. Cargo's "*" override
        # only applies to dependencies outside the workspace.
        for package in CASES:
            level = 0
            for profile in ("dev", "test"):
                options = profiles.get(profile, {})
                level = options.get("package", {}).get(package, {}).get(
                    "opt-level", options.get("opt-level", level))
            if level not in (0, 1, 2, 3, "s", "z"):
                parser.error(f"unexpected optimisation level for {package}")
            levels[package] = level
    if args.rounds < 1:
        parser.error("need at least one edit cycle")
    if args.samples < 1:
        parser.error("need at least one sample")
    for package in ([args.package] if args.package else CASES):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            member = Path("crates")/package
            shutil.copytree(args.osage/member, root/member, symlinks=True,
                            ignore=shutil.ignore_patterns("target",".git",".trame"))
            if any(p.is_symlink() for p in (root/member).rglob("*")):
                raise RuntimeError("unexpected symlink")
            level = levels.get(package, 2)
            (root/"Cargo.toml").write_text(
                '[workspace]\nresolver="3"\nmembers=["crates/*"]\n[workspace.package]\n'
                'version="0.1.0"\nedition="2024"\nrust-version="1.90"\n'
                'repository="https://github.com/smichea/osage"\n[profile.test]\n'
                f'opt-level={json.dumps(level)}\n')
            subprocess.run(["cargo","generate-lockfile","--offline"],cwd=root,check=True)
            snapshot = root/"record.json"
            cli = args.trame.resolve()
            subprocess.run([cli,"record",root,package,snapshot],check=True)
            result = compare(cli,root,package,snapshot,args.samples,args.local,args.rounds)
            result["cargo_opt_level"] = level
            print(json.dumps(result), flush=True)


if __name__ == "__main__":
    main()
