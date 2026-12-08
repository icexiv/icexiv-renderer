"""Join the five-item crystal retest to its existing capability leaves."""

import hashlib
import json

from record import ROOT

REPORT = "docs/verification/model-cube/README.md"
EVIDENCE = (ROOT / REPORT).parent


def apply_model_cube(rows, baseline_source):
    by_id = {r["id"]: r for r in rows}
    native = [json.loads(line) for line in (EVIDENCE / "native-audit.jsonl").read_text().splitlines()]
    source = native[0]["source"]
    for key in ("gameVersion", "vfsRoot", "databaseSha256", "recipeSha256", "selection"):
        if source[key] != baseline_source[key]:
            raise ValueError(f"model Cube retest has different {key}")
    measurements = json.loads((EVIDENCE / "measurements.json").read_text())
    review = by_id["review/unresolved-tex"]
    ids = review["ids"]
    if sorted(int(i) for i in measurements) != ids or sorted(r["id"] for r in native[1:]) != ids:
        raise ValueError("model Cube retest differs from historical cohort")
    browser = json.loads((EVIDENCE / "webgpu.json").read_text())
    for mode in ("default", "16"):
        runs = browser[mode]
        if sorted(run["id"] for run in runs) != ids or any(
            not run["loaded"]
            or not run["worker"]
            or run["error"]
            or run["errors"]
            or run["loss"]
            or run["panics"]
            for run in runs
        ):
            raise ValueError(f"model Cube WebGPU retest incomplete at {mode}")
    pixels = []
    for record in native[1:]:
        item = record["id"]
        m = measurements[str(item)]
        chosen = {choice[2] for entity in record["entities"] for choice in entity["choices"]}
        if not {m["cube"], *m["materials"]} <= chosen or m["audit"] != record["status"]:
            raise ValueError(f"model Cube material selection or assembly mismatch at {item}")
        a, b = m["views"]
        if (
            [a["view"], b["view"]] != ["A", "B"]
            or min(a["changed"], b["changed"], b["fixedLookupChanged"]) <= 0
            or a["fixedLookupChanged"]
            or any(v["fixedLookupControlChanged"] for v in (a, b))
        ):
            raise ValueError(f"model Cube GPU controls at {item}")
        pixels.append(f"#{item} {a['changed']}/{b['changed']}/{b['fixedLookupChanged']}")
    review["proof"] += " 512² RGB 差异像素（A / B / B 锁定观察点）：" + "，".join(pixels) + "。"

    def measured(keys, evidence):
        for key in keys:
            row = by_id[key]
            row.update(status="部分", level="CPU + GPU", condition=review["condition"], next=review["next"])
            row["proof"] = (row["proof"] + " " if row["proof"] else "") + "83dd4fd 定向复测：" + evidence
            row["source"] += " · " + REPORT

    measured(
        [
            "data/src/tex/mod.rs/Layout/Cube",
            "pack/tex-layout/0x02000000",
            "assets/layout/.tex/0x02000000",
        ],
        "五件 crystal 模型的六面 Cube 已逐 mip 解码并上传，双机位验证了 LOD 0 的反射采样。其他材质与 AVFX 路径单列。",
    )
    for fmt, raw in (("Bc1", "0x00003420"), ("Bc7", "0x00006432")):
        cases = [i for i, m in measurements.items() if m["format"] == fmt.upper()]
        measured(
            [
                f"data/src/tex/mod.rs/Format/{fmt}",
                f"pack/tex-format/{raw}",
                f"assets/header/.tex/{raw}",
            ],
            f"crystal 环境 Cube 的 {fmt.upper()} 六面采样已验证，物品 ID 为 {'、'.join(cases)}。其他布局和精度另验。",
        )
    measured(
        [
            "rust/src/assets/model.rs/MaterialShaderFamily/Crystal",
            "assets/shader/crystal.shpk",
            "rust/src/assets/model.rs/ModelTextureKind/Environment",
            "rust/src/assets/model.rs/PreparedTextureBindings/environment",
            "rust/src/assets/loaders/material_diagnostics.rs/MaterialSamplerLogicalRole/Environment",
            "assets/mtrl-sampler/0xf8d7957a",
            "pack/shpk-resource.Sampler/0xf8d7957a g_SamplerEnvMap",
            "pack/shpk-resource.Texture/0xf8d7957a g_SamplerEnvMap",
        ],
        "五件的六个 crystal MTRL 使用 g_SamplerEnvMap；预览按反射方向采 LOD 0，其他 pass、实例参数与场景光照待对照。",
    )
    measured(
        [
            "assets/mtrl-constant/0xeef5665f",
            "pack/shpk-parameter/0xeef5665f",
        ],
        "六个 crystal MTRL 的 0xEEF5665F 控制底色与环境采样的混合，两机位置零对照均有像素差。其他包另验。",
    )
    flag = by_id["rust/src/assets/model.rs/PreparedMaterialUnsupportedInputs/environment_mapping"]
    flag["condition"] = "crystal 批次绑定有效 Cube 时清除此标记；已有批次插桩计数来自历史样本。"
    flag["source"] += " · " + REPORT
    for key in ("native/unresolved/tex", "native/unresolved/tex-decode"):
        row = by_id[key]
        row["condition"] = "此行计数取自 57274f4 的 51,228 件 CPU 快照。"
        row["proof"] += " 83dd4fd 仅复测这五件，均选中环境 TEX；四件另有 PCB 提示。"
        row["source"] += " · " + REPORT
    return {
        "revision": "83dd4fd084c10e44222a9bbaf2625143e6d93569",
        "source": source,
        "filesSha256": {
            name: hashlib.sha256((EVIDENCE / name).read_bytes()).hexdigest()
            for name in (
                "README.md",
                "measurements.json",
                "native-audit.jsonl",
                "webgpu.json",
                "camera-a.png",
                "camera-b.png",
            )
        },
    }
