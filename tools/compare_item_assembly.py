"""Compare a historical JSONL run to a native audit on the same selected DB inputs."""

import argparse
from collections import Counter
import json
from pathlib import Path

from publish_item_assembly import evidence


def load(path):
    with path.open() as stream:
        source = json.loads(next(stream))["source"]
        rows = {}
        for line in stream:
            row = json.loads(line)
            if row["id"] in rows:
                raise ValueError(f"Duplicate ID {row['id']} in {path}")
            rows[row["id"]] = row
    if len(rows) != source["items"]:
        raise ValueError(f"Incomplete run in {path}")
    return source, rows


def compare(baseline, candidate):
    before, old = load(baseline)
    after, new = load(candidate)
    for field in ("vfsRoot", "gameVersion", "databaseSha256", "routesSha256",
                  "csvCommit", "resolverSha256", "selection", "boundary"):
        if before[field] != after[field]:
            raise ValueError(f"Input mismatch: {field}")
    if old.keys() != new.keys():
        raise ValueError("Selected ID sets differ")

    counts = Counter()
    reordered, differences = [], []
    for item_id, original in old.items():
        row = new[item_id]
        counts[(original["status"], row["status"])] += 1
        # The current DB contract additionally records the chosen actor and action.
        if "selection" not in original:
            row.pop("selection", None)
        old_evidence, new_evidence = evidence(original), evidence(row)
        if original != row:
            # Independent skeleton probes may run in hash-map iteration order.
            # Only discount order of resource events; retain every path/result,
            # ordered loader choice, stage, failure, batch and sampled clip.
            for record in (original, row):
                for entity in record.get("entities", []):
                    entity["resources"].sort()
            fields = sorted(k for k in original.keys() | row.keys() if k not in original or k not in row or original[k] != row[k])
            if fields or old_evidence != new_evidence:
                differences.append({"id": item_id, "fields": fields, "evidenceChanged": old_evidence != new_evidence})
            else:
                reordered.append(item_id)
    print(json.dumps({
        "items": len(old),
        "transitions": [[a, b, n] for (a, b), n in sorted(counts.items())],
        "resourceOrderOnly": sorted(reordered), "differences": differences,
    }, ensure_ascii=False))
    return not differences


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    args = parser.parse_args()
    raise SystemExit(0 if compare(args.baseline, args.candidate) else 1)
