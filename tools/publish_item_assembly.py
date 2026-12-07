"""Prepare a compact per-item snapshot for the documentation's assembly explorer."""

import argparse
from base64 import b64encode
import gzip
import json
from pathlib import Path


def failure_stage(failure):
    """Refine loader-level errors where the underlying error names the step."""
    stage, message = failure["stage"], failure["message"]
    if stage == "actor-loader":
        if "matching partial SKLB required" in message:
            return "actor-partial-sklb"
        if "could not load requested actor equipment" in message:
            return "actor-equipment"
        if "actor base SKLB not loaded" in message:
            return "actor-base-sklb"
    if stage in {"actor-loader", "weapon-loader", "object-loader"}:
        if "unknown sklb version" in message:
            return "sklb-parse"
        if "failed to collect housing assets" in message:
            return "sgb-load"
        if "unable to read weapon model" in message:
            return "mdl-load"
        if "missing standalone PAP" in message or "standalone animation needs" in message:
            return "object-pap"
    if stage == "db-metadata" and "VFS 缺少 _actions/" in message:
        return "db-action-missing"
    if stage == "db-metadata" and "时间轴尚未收录" in message:
        return "db-action-mismatch"
    return stage


def evidence(row):
    issues = []
    roots = {}
    stages = []
    for retry in row.get("auditRetry", []):
        issues.append(["audit-retry", retry["stage"], retry["target"], retry["message"]])
    if failure := row.get("failure"):
        issues.append(["blocked", failure_stage(failure), "", failure["message"]])
    for target, path, status, *detail in row.get("metadata", []):
        if status == "vfs-error" or (row.get("failure") and status == "absent"):
            issues.append([status, "db-metadata", target, " · ".join([path, *detail])])

    for entity in row.get("entities", []):
        target = entity["target"]
        if failure := entity["failure"]:
            issues.append(["blocked", failure_stage(failure), target, failure["message"]])
            if failure["stage"] in {"native-panic", "wasm-trap"}:
                loaded = [path for _, path, status, *_ in entity["resources"] if status == "loaded"]
                if loaded:
                    issues.append(["last-read", "vfs", target, loaded[-1]])
        for operation, path, status, *detail in entity["resources"]:
            if status == "vfs-error" or (failure and status == "absent"):
                issues.append([status, "vfs", target, " · ".join([operation, path, *detail])])
        for layer, requested, selected, candidate in entity.get("choices", []):
            if selected is None:
                issues.append(["unresolved", layer, target, requested])
            elif candidate:
                issues.append(["candidate", layer, target, f"{requested} → {selected}（候选第 {candidate + 1} 项）"])
        for step in entity["steps"]:
            stage = step["stage"]
            stages.append([target, stage])
            for note in step.get("diagnostics", []):
                issues.append(["diagnostic", stage, target, note])
            resident = step.get("resident", {})
            for note in resident.get("diagnostics", []):
                issues.append(["diagnostic", "resident-vfx", target, note])
            for path, note in resident.get("effectNotes", []):
                issues.append(["effect-note", "resident-vfx", target, f"{path} · {note}"])
            for path in resident.get("mounts", []):
                roots.setdefault(target, []).append(path)
            if clip := step.get("clip"):
                roots.setdefault(target, []).extend([clip["sklb"], clip["pap"]])
            for model in step.get("models", []):
                roots.setdefault(target, []).extend(
                    path for path in model["paths"] if path.endswith((".mdl", ".sgb", ".sklb", ".pap"))
                )
                for diagnostic in model["diagnostics"]:
                    issues.append(["diagnostic", stage, target, diagnostic["error"]])
                for material in model["materials"]:
                    if fallback := material.get("fallback"):
                        issues.append(["fallback", "mtrl", target,
                                       f'{fallback["requestedName"]} → {fallback["sourcePath"]}（{fallback["kind"]}）'])
                    elif material["path"] is None:
                        name = material.get("name") or f'槽位 {material["slot"]}'
                        issues.append(["unresolved", "mtrl", target, f"{name} · 绘制批次没有 MTRL 路径"])
    return [
        row["id"], row["name"], row["route"], row["status"],
        row.get("graph", []), [[target, list(dict.fromkeys(paths))] for target, paths in roots.items()],
        [list(issue) for issue in dict.fromkeys(map(tuple, issues))],
        stages,
    ]


def publish(input_path, output_path):
    with input_path.open() as reader:
        source = json.loads(next(reader))["source"]
        rows = sorted((evidence(json.loads(line)) for line in reader), key=lambda row: row[0])
    if len(rows) != source["items"] or len({row[0] for row in rows}) != len(rows):
        raise ValueError("Incomplete or duplicate item audit results")
    output_path.parent.mkdir(parents=True, exist_ok=True)
    temporary = output_path.with_suffix(".tmp")
    with temporary.open("wb") as raw:
        with gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0) as compressed:
            data = json.dumps({"source": source, "rows": rows}, ensure_ascii=False, separators=(",", ":"))
            compressed.write(data.encode())
    temporary.replace(output_path)


def merge_retry(original, retry, output):
    with retry.open() as stream:
        retry_source = json.loads(next(stream))["source"]
        retry_rows = {}
        for line in stream:
            row = json.loads(line)
            if row["id"] in retry_rows:
                raise ValueError(f'Duplicate retry item {row["id"]}')
            retry_rows[row["id"]] = row
    temporary = output.with_suffix(".tmp")
    with original.open() as stream, temporary.open("w") as merged:
        source = json.loads(next(stream))["source"]
        for field in (
            "databaseSha256", "routesSha256", "vfsRoot", "nativeSha256", "recipeSha256", "wasmSha256",
            "selection", "boundary",
        ):
            if source.get(field) != retry_source.get(field):
                raise ValueError(f"Retry inputs differ: {field}")
        source.setdefault("nativeRetryPasses" if "nativeSha256" in source else "wasmRetryPasses", []).append(len(retry_rows))
        merged.write(json.dumps({"source": source}, ensure_ascii=False) + "\n")
        for line in stream:
            row = json.loads(line)
            errors = [{"target": entity["target"], **entity["failure"]}
                      for entity in row.get("entities", [])
                      if (entity.get("failure") or {}).get("stage") in {"native-panic", "wasm-trap"}]
            replacement = retry_rows.pop(row["id"], None)
            if not errors and replacement is None:
                merged.write(line)
                continue
            if not errors or replacement is None or replacement["route"] != row["route"]:
                raise ValueError(f'Retry does not match first-pass runtime failure: {row["id"]}')
            replacement["auditRetry"] = row.get("auditRetry", []) + errors
            merged.write(json.dumps(replacement, ensure_ascii=False, separators=(",", ":")) + "\n")
        if retry_rows:
            raise ValueError(f"Unexpected retry IDs: {sorted(retry_rows)}")
    temporary.replace(output)


def write_offline_report(snapshot, output):
    component = Path(__file__).resolve().parents[1] / "docs/_components/assembly-report/view"
    styles = (component / "style.js").read_text().replace("export default", "const styles =", 1)
    view = (component / "index.js").read_text().removeprefix('import styles from "./style.js";\n')
    view = view.replace("export default class AssemblyReport", "class AssemblyReport", 1)
    asset = b64encode(snapshot.read_bytes()).decode("ascii")
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(f"""<!doctype html>
<html lang="zh-CN">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>物品装配审计</title>
<style>
:root {{ color-scheme: light dark; font: 16px/1.6 system-ui, sans-serif; }}
body {{ max-width: 64rem; margin: 2.5rem auto; padding: 0 1rem; }}
h1 {{ line-height: 1.2; }}
</style>
<h1>物品装配审计</h1>
<p>逐件使用 DB 的默认预览，实际读取 VFS 并运行 CPU 装配。GPU 上传与首帧未纳入本次审计。</p>
<assembly-report notist-source="data:application/gzip;base64,{asset}"></assembly-report>
<script type="module">
{styles}
{view}
customElements.define("assembly-report", AssemblyReport);
</script>
</html>""")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path, nargs="?", default=Path("target/item-assembly.jsonl"))
    parser.add_argument("output", type=Path, nargs="?", default=Path("docs/item-assembly.json.gz"))
    parser.add_argument("--html", type=Path, help="Also write a self-contained interactive HTML report")
    parser.add_argument("--retry", type=Path, help="Results of rerunning first-pass runtime failures in fresh processes")
    parser.add_argument("--verified-jsonl", type=Path, help="Write the first pass with its runtime retries applied")
    args = parser.parse_args()
    if bool(args.retry) != bool(args.verified_jsonl):
        parser.error("--retry and --verified-jsonl must be supplied together")
    if args.retry:
        merge_retry(args.input, args.retry, args.verified_jsonl)
    publish(args.verified_jsonl or args.input, args.output)
    if args.html:
        write_offline_report(args.output, args.html)
