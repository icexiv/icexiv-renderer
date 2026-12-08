"""Public entry points, GPU programs and diagnostics."""

import hashlib
import re
from collections import Counter, defaultdict
from pathlib import Path

from record import PARSER, ROOT, UNSEEN, read, row


def implementation_rows():
    # Each surface has a separate contract; for example, screenshot is a Web method.
    for path, pattern, stage, family in [
        ("src/assets/load.rs", r"^pub (?:async )?fn (\w+)", "入口", "Native / 资源"),
        ("src/render/api.rs", r"^    pub fn (\w+)", "GPU 与输出", "Native / Renderer"),
        ("web/icexiv-viewport.d.ts", r"^  (\w+)\(", "入口", "Web / Viewport"),
    ]:
        source = read(path)
        if path.endswith(".ts"):
            source = source.split("export class IcexivViewport extends HTMLElement {", 1)[1].split(
                "\n}", 1
            )[0]
        for name in re.findall(pattern, source.split("\n#[cfg(test)]\nmod tests", 1)[0], re.MULTILINE):
            yield row(
                f"api/{family.split(' / ')[1]}/{name}",
                stage,
                family,
                name,
                path,
                "公开调用入口；需要满足该签名的宿主资源、场景或设备。",
                next_step=f"从 {name} 驱动最小场景，记录返回值或拒绝条件及后端。",
            )
    for file in sorted((ROOT / "shaders").glob("*.wesl")):
        source = file.read_text()
        tags = re.findall(r"@(vertex|fragment|compute)\b", source)
        stages = re.findall(r"@(vertex|fragment|compute)\s+fn (\w+)", source)
        if len(tags) != len(stages):
            raise ValueError(f"unparsed shader entry {file.name}")
        for kind, entry in stages:
            yield row(
                f"wesl/{file.stem}/{entry}",
                "GPU 与输出",
                f"WESL / {kind}",
                entry,
                str(file.relative_to(ROOT)),
                "GPU 程序入口；物品装配截止于 CPU。按目标格式、采样数及设备另行触发。",
                next_step="在该 pass 记录 pipeline、attachment、绑定资源、draw 次数和颜色或深度回读。",
            )
    # String literals in production parser and staged player are discovery signals.
    # Collapse shared messages, retain the first source location. Never infer missing semantics here.
    for path in [PARSER, "crates/avfx/src/sim/playback.rs"]:
        text = read(path).split("\n#[cfg(test)]\nmod tests {", 1)[0]
        seen = set()
        for m in re.finditer(
            r'"([^"\n]*(?:unsupported|not implemented|incomplete|approximation|fallback|is skipped)[^"\n]*)"',
            text,
        ):
            literal = m[1]
            if literal in seen or len(literal) < 16:
                continue
            seen.add(literal)
            ident = hashlib.sha256(literal.encode()).hexdigest()[:16]
            line = text.count("\n", 0, m.start()) + 1
            yield row(
                f"diagnostic/{Path(path).stem}/{ident}",
                "绑定与模拟",
                "静态诊断分支",
                literal,
                f"{path}:{line}",
                "生产源码中的诊断模板，宿主可能另有处理或过滤。",
                next_step="构造实际触发配置，比较连续和分步播放器，再核对宿主是否接管。",
            )


def native_issues(items):
    source = "tools/publish_item_assembly.py"
    function = read(source).split("def evidence(row):", 1)[1].split("\ndef ", 1)[0]
    kinds = set(re.findall(r'issues\.append\(\["([^"]+)"', function))
    for guard in re.findall(r"^\s*if ([^\n]+):\n\s*issues\.append\(\[status,", function, re.MULTILINE):
        kinds.update(re.findall(r'status == "([^"]+)"', guard))
    groups = defaultdict(set)
    observations = Counter()
    samples = {}
    for item, record in items.items():
        for kind, layer, target, message in record[6]:
            groups[kind, layer].add(item)
            observations[kind, layer] += 1
            samples.setdefault((kind, layer), f"#{item} {record[1]} · {target} · {message}")
    for k in kinds - {k for k, _ in groups}:
        groups[k, "*"] = set()
    for (kind, layer), ids in groups.items():
        n = observations[kind, layer]
        yield row(
            f"native/{kind}/{layer}",
            "依赖",
            "原生 / 发布诊断",
            f"{kind} · {layer}",
            source + " · docs/item-assembly.json.gz",
            "按原生逐件输出的类别和层归组；同一物品可以触发多个记录。",
            level="CPU" if ids else UNSEEN,
            proof=f"{len(ids)} 件 / {n} 条。" + samples.get((kind, layer), "本次快照没有此类。"),
            next_step="到物品装配报告查逐件上下文，区分候选、回退、原包缺失和宿主过滤。",
        ) | {"routes": dict(Counter(items[i][2] for i in ids))}
