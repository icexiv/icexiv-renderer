"""Join package declarations and bytes requested by the native item audit."""

import re
from collections import Counter

from record import INPUTS, MODEL, PACK, UNSEEN, described, read, row
from schema import members

VERTEX_REPORT = "docs/verification/mdl-extra-uv/README.md"
VERTEX_CASES = {
    "4.2/type-13": (
        "河流白浪坐标 TEXCOORD2",
        "river.shpk 以独立 half2 坐标采白浪图蓝通道；占用 mask 槽的材质保留原绑定。",
        (
            "#40675 庭院小溪 LOD0 mesh1 的首顶点为 (0.572265625, −3.24609375)。"
            "坐标清零在 RTX / llvmpipe 改变 9,782 / 9,819 个像素；蓝通道固定或解绑时均为 0。"
        ),
        "对照客户端水体时钟、法线、深度衰减与最终反射折射。",
    ),
    "4.5/type-8": (
        "地形板块边缘权重 TEXCOORD5",
        "四个 UNORM8 权重配合宿主提供的 X/Z 行向量和法线偏移，在顶点阶段移动板块边缘；默认系数为零。",
        (
            "原包 0186.mdl 的 mesh9/16 分别在 LOD1/2 声明该输入。RTX 上 LOD0/1/2 的边缘开关差为 "
            "0/3,451/3,678 像素；llvmpipe 为 0/3,451/3,681。隔离 mesh9 的 GPU 与 CPU 求值画面两端均零差。"
        ),
        "采集客户端板块邻接、运行时选程和每帧边缘系数。",
    ),
}


def asset_rows(inputs, items, pack, include_study):
    entries = inputs["entries"]
    known_entities = {v.lower() for v in members(read("src/scene/protocol.rs"), "EntityAssetSpec")}
    material = read("src/assets/loaders/material.rs")
    names = {
        int(v.replace("_", ""), 16): n
        for n, v in re.findall(r"const (\w+): u32 = 0x([\dA-Fa-f_]+);", material)
    }
    keys = set(entries) | {"route/" + r for r in inputs["declaredRoutes"]}
    family_fn = read(MODEL).split("pub fn material_shader_family(", 1)[1].split("\n}", 1)[0]
    packages = {}
    for arm, family in re.findall(
        r'((?:"[^"]+\.shpk"\s*(?:\|\s*)?)+)=>\s*\{?\s*MaterialShaderFamily::(\w+)', family_fn
    ):
        for name in re.findall(r'"([^"]+)"', arm):
            if name in packages:
                raise ValueError("duplicate shader package: " + name)
            packages[name] = family
    if set(re.findall(r'"([^"]+\.shpk)"', family_fn)) != packages.keys() or not packages:
        raise ValueError("incomplete shader dispatch extraction")
    keys |= {k for k in pack["declarations"] if k.startswith(("mtrl-", "lod/", "vertex/"))}
    keys |= {"shader/" + p for p in packages}
    keys |= {"shader/" + k.split("/", 1)[1] for k in keys if k.startswith("mtrl-package/")}
    slot_fn = read(MODEL).split("pub fn equipment_slot_info(", 1)[1].split("\n}", 1)[0]
    slots = dict(re.findall(r'(\d+) => \("(\w+)", (?:true|false)\)', slot_fn))
    keys |= {"equip-slot/" + k for k in slots}
    for k in sorted(keys):
        group, val = k.split("/", 1)
        if (
            group.startswith("shpk-")
            or group == "mtrl-package"
            or (group == "entity" and val in known_entities)
        ):
            continue
        obs = entries.get(k, {})
        r = row(
            "assets/" + k,
            "依赖",
            group,
            val,
            INPUTS,
            "默认配方和 VFS 的观测范围；读取字节不保证成功消费。",
            proof=described(obs),
            level="CPU（输入）" if obs.get("native") else UNSEEN,
        )
        r["routes"] = obs.get("routes", {})
        if group == "route":
            counts = Counter(v[3] for v in items.values() if v[2] == val)
            r.update(
                stage="入口",
                path="DB / 默认配方",
                status="部分" if val in inputs["declaredRoutes"] else "未知",
                level="CPU" if counts["prepared"] + counts["prepared-with-notes"] else UNSEEN,
                routes={val: sum(counts.values())},
                source=INPUTS + " · DB preview-scene-builder.js · src/bin/item-audit/recipe.js",
                condition="；".join(f"{key} {count}" for key, count in sorted(counts.items()))
                or "此快照没有该路由",
                next="分别检查默认目标外的演员、模式、部件、形态或染剂。",
            )
            if val == "none":
                r["condition"] += "；无默认配方，排除在 CPU 装配分母外。"
        elif group in ("header", "layout"):
            r.update(stage="格式与版本", condition="VFS 头字段原值；native 计数关联读取过对应文件的物品。")
        elif group in ("vertex", "lod"):
            r.update(
                stage="模型与部件",
                source=INPUTS + " · src/assets/formats/mdl/geometry.rs",
                condition="按 MDL 顶点声明或可用 LOD 计数；读取文件不代表绘制了该级别或通道。",
            )
            if group == "vertex":
                names_by_usage = [
                    "位置",
                    "混合权重",
                    "骨索引",
                    "法线",
                    "UV",
                    "切线 / flow",
                    "副切线",
                    "顶点色",
                ]
                fields, encoding = val.split("/")
                usage, index = map(int, fields.split("."))
                kind = int(encoding.removeprefix("type-"))
                label = names_by_usage[usage] if usage < len(names_by_usage) else "未知用途"
                r["title"] = f"{label} · usage {fields} / type {kind}"
                if val in VERTEX_CASES:
                    title, condition, proof, next_step = VERTEX_CASES[val]
                    r.update(
                        title=f"{title} · usage {fields} / type {kind}",
                        status="部分",
                        condition=condition,
                        next=next_step,
                    )
                    if include_study and pack["version"] == "2026.11.25.0000.0000":
                        r["level"] = "CPU + GPU + 客户端程序"
                        r["proof"] = " ".join(filter(None, (r["proof"], "7369330 与整合 a219cc9 定向复测：" + proof)))
                        r["source"] += " · " + VERTEX_REPORT
                elif usage >= 8:
                    r.update(condition="未知顶点用途；预览语义和实现要求待确认。")
                elif usage >= 3 and index > 1:
                    r.update(status="缺失", condition="当前适配器忽略此用途或用途索引。")
                elif kind in (0, 1, 2, 3, 5, 8, 13, 14, 17):
                    supported = (usage != 1 or kind in (5, 8, 17)) and (usage != 2 or kind in (5, 17))
                    r.update(
                        status="部分" if supported else "缺失",
                        condition="原包声明已与 LOD0 顶点转换分派对齐；逐顶点误差待测。"
                        if supported
                        else "混合权重或骨索引适配器拒绝此类型。",
                    )
            if group == "lod":
                r.update(status="部分", condition="普通 MDL 有该档几何时，以该档网格、骨表、材质和索引绘制。")
                if include_study and pack["version"] == "2026.11.25.0000.0000" and val in ("0", "1", "2"):
                    counts = {"0": "54,279", "1": "32,985", "2": "17,988"}
                    r.update(status="完整", level="CPU + GPU", next="客户端自动切换、权重与驻留另见 review/lod。")
                    r["proof"] += f" a219cc9 上 #24624 强制 LOD{val} 实绘三批共 {counts[val]} 个索引；同机位自动选中该档的像素与强制档一致。"
                    r["source"] += " · docs/verification/model-lod/README.md"
        elif group in ("model-root", "part", "equip-slot"):
            r.update(stage="模型与部件")
            if group == "equip-slot":
                r.update(
                    source=INPUTS + " · " + MODEL,
                    title=val + " " + slots.get(val, ""),
                    status="部分" if val in slots else "未知",
                    condition="装备槽位查表命中。"
                    if val in slots
                    else "独立装备查表无该编号；武器、组合装备等须另查 DB 配方。",
                )
        elif group.startswith("mtrl-"):
            raw_id = int(val.split("=")[0], 16)
            r.update(
                stage="材质",
                title=val + " " + names.get(raw_id, ""),
                source=INPUTS + " · src/assets/loaders/material.rs",
                condition="各 MTRL 的显式记录去重；native 为读过含该声明的材质的物品，未测 shader 分支是否激活。",
            )
        elif group == "shader":
            authored = entries.get("mtrl-package/" + val, {})
            family = packages.get(val)
            r.update(
                stage="材质",
                path="SHPK / 材质分派",
                status="部分" if family else "未知",
                title=val + " → " + (family or "Unknown"),
                source=INPUTS + " · " + MODEL,
                condition="包名归一化后按族准备预览材质，逐 shader key 与像素语义需对照。",
                proof=(r["proof"] or "VFS 包路径及有效批次未观测")
                + (
                    f"；{authored['paths'][0]} 条 MTRL 引用"
                    if authored.get("paths")
                    else "；无 VFS MTRL 声明"
                ),
            )
        elif group == "step":
            r.update(
                stage="入口",
                path="原生 / 装配步骤",
                status="部分",
                level="CPU",
                source=INPUTS + " · src/scene/assembly_audit.rs",
            )
        game_key = ("mtrl-package/" + val) if group == "shader" else k
        if game_key.startswith(("mtrl-", "lod/", "vertex/")):
            count, sample = pack["declarations"].get(game_key, [0, "无"])
            r["source"] += " · " + PACK
            r["proof"] = (
                r["proof"] + "；" if r["proof"] else ""
            ) + f"原包声明 {count} 个物理文件，例 {sample}。"
        yield r
