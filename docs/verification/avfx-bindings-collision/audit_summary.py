"""Compare first-input shards from audit_avfx and its ordinary 31-tick records."""
import argparse
from collections import Counter
import json
from pathlib import Path


def first_inputs(paths):
    outcomes = {}
    for path in paths:
        with path.open() as stream:
            for line in stream:
                key, fallback, error = json.loads(line)
                if key in outcomes or error:
                    raise ValueError(f"{path}: repeated key or audit error at {key:016x}: {error}")
                outcomes[key] = fallback
    return outcomes


def representative(path):
    with path.open() as stream:
        rows = [json.loads(line) for line in stream]
    return {
        "files": len(rows),
        "fallbacks": sum(r["first_fallback"] is not None for r in rows),
        "errors": sum(bool(r["parse_error"] or r["audit_error"]) for r in rows),
        "warnings": sum(len(r["warnings"]) for r in rows),
        "obsolete_motion_warnings": sum(
            "full binder motion" in w or "limited local matrix preview" in w
            or "Camera binder needs compatible distance curves" in w
            for r in rows for w in r["warnings"]
        ),
        "nonfinite_packets": sum(r["nonfinite_packets"] for r in rows),
        "quads": sum(r["quads"] for r in rows),
        "meshes": sum(r["meshes"] for r in rows),
    }


def compare(args):
    groups = {}
    for line in args.cohorts.read_text().splitlines():
        key, labels = line.split("\t")
        groups[int(key)] = ["all", *filter(None, labels.split(","))]
    before = first_inputs(args.before)
    after = first_inputs(args.after)
    if before.keys() != groups.keys() or after.keys() != groups.keys():
        raise ValueError("first-input audit coverage differs from the survey")
    strata = {}
    for key, labels in groups.items():
        for label in labels:
            row = strata.setdefault(label, Counter(files=0, before=0, after=0))
            row.update(files=1, before=int(bool(before[key])), after=int(bool(after[key])))
    reasons = {
        phase: Counter(reason.split(": ")[-1].split(" at instance")[0]
                       for reason in records.values() if reason)
        for phase, records in (("before", before), ("after", after))
    }
    return {
        "first_input": strata, "reasons": reasons,
        "changed_reasons": sum(before[k] != after[k] for k in groups),
        "sample_31_ticks": {"before": representative(args.before_sample),
                            "after": representative(args.after_sample)},
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cohorts", type=Path, required=True)
    for phase in ("before", "after"):
        parser.add_argument(f"--{phase}", type=Path, nargs="+", required=True)
        parser.add_argument(f"--{phase}-sample", type=Path, required=True)
    print(json.dumps(compare(parser.parse_args()), indent=2, ensure_ascii=False, sort_keys=True))
