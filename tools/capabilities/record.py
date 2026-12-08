"""Shared capability record and observation units."""

from schema import ROOT

PACK = "tools/capabilities/pack.json"
INPUTS = "tools/capabilities/inputs.json"
STUDY = "tools/capabilities/study.json"
PARSER = "crates/avfx/src/parser.rs"
MODEL = "src/assets/model.rs"
UNSEEN = "无逐项观测"


def read(path):
    return (ROOT / path).read_text()


def row(
    ident,
    stage,
    path,
    title,
    source,
    condition,
    *,
    status="未知",
    level=UNSEEN,
    proof="",
    next_step="用该取值的最小输入记录分派、输出与同版本参考结果。",
):
    return {
        "id": ident,
        "stage": stage,
        "path": path,
        "title": title,
        "source": source,
        "condition": condition,
        "status": status,
        "level": level,
        "proof": proof,
        "next": next_step,
    }


def described(obs):
    labels = {"items": "配方物品", "paths": "VFS 路径", "native": "默认 native 涉及物品"}
    return "；".join(f"{labels[k]} {obs[k][0]}，例 {obs[k][1]}" for k in labels if k in obs)
