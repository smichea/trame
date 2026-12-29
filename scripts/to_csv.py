"""Convert measured edit trials to Cadence input, pairing equal source variants."""
import argparse
import csv
import json
from pathlib import Path
import sys


def pairs(result):
    tests = result["fault"]
    if not result["first"]["ok"] or tests["ok"] or not tests["failures"]:
        raise ValueError("unqualified fixture")
    for outcome in (result["first"], tests):
        if outcome["missed"] or outcome["unstable"] or outcome["reference_run"] != outcome["total"]:
            raise ValueError("failed differential control")
    samples = result["samples_ns"]
    before, after = samples["edit_cargo"], samples["edit_quick"]
    if not before or len(before) != len(after) or len(before) % 3:
        raise ValueError("incomplete edit cycle")
    # Cargo runs [2,0,1] and Trame runs [1,2,0], rotated together each cycle.
    for start in range(0, len(before), 3):
        for i, j in enumerate([2, 0, 1]):
            yield result["package"], before[start+j]/1e6, after[start+i]/1e6


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("jsonl", type=Path)
    args = parser.parse_args()
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["cas", "avant_ms", "apres_ms"])
    with args.jsonl.open() as stream:
        for line in stream:
            writer.writerows(pairs(json.loads(line)))
