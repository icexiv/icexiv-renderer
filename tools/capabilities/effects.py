"""Match original effect and action declarations to parser and backend dispatch."""

import re

from record import INPUTS, PACK, PARSER, described, read, row
from schema import members


def discriminants(name):
    text = read(PARSER)
    enum = members(text, name)
    block = text.split("impl " + name + " {", 1)[1].split("\n}", 1)[0]
    pairs = re.findall(r"^\s*(\d+) => Self::(\w+),", block, re.MULTILINE)
    table = dict(pairs)
    if (
        len(table) != len(pairs)
        or set(table.values()) != set(enum) - {"Unknown"}
        or len(table) != len(enum) - 1
    ):
        raise ValueError(f"unmapped or repeated {name} discriminant")
    return table


def pack_rows(pack, schema, inputs):
    types = {"type.Emit": discriminants("EmitterType"), "type.Ptcl": discriminants("ParticleType")}
    for family, field in [("Binder", "type.Bind"), ("Effector", "type.Efct")]:
        types[field] = {k: kind.removeprefix(family) for k, kind in schema["avfx"][family].items()}
    keys = set(pack["declarations"]) | {g + "/" + v for g, pairs in types.items() for v in pairs}
    keys.update(k for k in inputs["entries"] if k.startswith("shpk-"))
    for _, source, name, values in schema["groups"]:
        if source == "src/shpk.rs" and name == "Stage":
            keys.update("shpk-stage/" + stage for stage in values)
    vfx = "src/render/model/vfx.rs"
    modes = {n: int(v) for n, v in re.findall(r"pub const (DRAW_MODE_\w+): i32 = (\d+);", read(PARSER))}
    dispatch = read(vfx).split("fn from_draw_mode(", 1)[1].split("\n    }", 1)[0]
    blends = {}
    for arm, name in re.findall(r"^\s*([A-Z_0-9 |]+) => Self::(\w+),", dispatch, re.MULTILINE):
        for key in arm.split("|"):
            key = key.strip()
            if key == "_":
                continue
            value = int(key) if key.isdigit() else modes[key]
            if value in blends:
                raise ValueError(f"duplicate RMT {value}")
            blends[value] = name
    if not modes or set(modes.values()) - blends.keys():
        raise ValueError("RMT dispatch")
    keys.update(f"selector.Ptcl.RMT/{v}" for v in blends)
    opcode = {
        "C002": "嵌套时间线",
        "C009": "动画引用",
        "C010": "PAP 轨",
        "C012": "效果发生项",
        "C043": "type 8 手持道具",
        "C063": "声音引用（仅提取路径）",
        "C198": "道具与 ATCH",
    }
    importer = read("tools/action/import_action.rs").split("fn walk_timeline(", 1)[1].split("\n}", 1)[0]
    tags = set(re.findall(r'b"(C\d{3})"', importer)) | schema["tmb"].keys()
    if opcode.keys() != tags:
        raise ValueError(f"review changed TMB command dispatch: {tags ^ opcode.keys()}")
    keys.update("opcode/" + k for k in opcode)
    parser = read(PARSER)
    consumers = {}
    for group, function in {
        "field.Ptcl": "parse_particle",
        "field.Emit": "parse_emitter",
        "field.Bind": "parse_binder",
        "field.TmLn": "parse_timeline",
        "field.Schd": "parse_scheduler",
        "field.Efct": "parse_effector",
        "field.Emit.ItPr": "parse_emitter_items",
        "field.Emit.ItEm": "parse_emitter_items",
    }.items():
        start = parser.index("fn " + function + "(")
        end = parser.index("\n}", start)
        for match in re.finditer(
            r'(?:scalar(?:_i32)?|boolean|i32|f32|child|children_named)\("([^"]+)"', parser[start:end]
        ):
            consumers[group, match[1]] = (function, parser.count("\n", 0, start + match.start()) + 1)
    for key in sorted(keys):
        group, value = key.split("/", 1)
        count, witness = pack["declarations"].get(key, [0, "本次扫描未出现"])
        r = row(
            "pack/" + key,
            "AVFX",
            group,
            value,
            PACK,
            "原包显式声明；字段可重复或被父级条件屏蔽。",
            proof=f"{count} 个物理文件 · {witness}",
            next_step="按 index/hash/dat/offset 取样，记录定义到实际执行节点和目标的关联。",
        )
        if group in ("lod", "vertex"):
            continue  # shared with VFS
        if group in ("mdl-version", "tex-format", "tex-layout"):
            r.update(
                stage="格式与版本",
                path="原包 / " + group,
                condition="SqPack type-3 / type-4 资源头；文件版本或布局独立于逐帧执行。",
            )
        if (group, value) in consumers:
            function, line = consumers[group, value]
            r.update(
                status="部分",
                source=PACK + f" · {PARSER}:{line}",
                condition=f"{function} 读取这个直接字段；该配置后续的节点执行、宿主条件和像素尚待验证。",
            )
        if group.startswith("mtrl-"):
            continue  # Joined with VFS and native material observations below.
        if group.startswith("shpk-"):
            obs = inputs["entries"].get(key, {})
            r["proof"] += "；" + (described(obs) or "默认 VFS 声明 0 条")
            r["routes"] = obs.get("routes", {})
            if obs.get("native"):
                r["level"] = "CPU（输入）"
        if group == "shpk-version":
            r.update(
                stage="格式与版本",
                path="原包 / SHPK",
                condition="原包程序头中的版本与平台，未执行该包的 shader。",
                source=PACK + " · " + INPUTS,
            )
        elif group.startswith("shpk-"):
            r.update(
                stage="GPU 与输出" if group in ("shpk-pass", "shpk-stage") else "材质",
                path="原包 / " + group,
                source=PACK
                + " · "
                + INPUTS
                + " · icexiv-data/src/shpk.rs · src/assets/loaders/material.rs",
                condition="原包程序元数据。逐包记录显式默认值、节点取值、pass 或资源，预览着色器的等效行为待测。",
                next="取样本包的节点与 pass，记录同一材质的有效 key、资源绑定和客户端输出。",
            )
            if group == "shpk-stage":
                k = "shpk.program." + value
                r["proof"] += (
                    f"；该阶段原包 {pack['stats'].get(k, 0)} 个程序记录，默认 VFS {inputs['vfsShpkTotals'].get(k, 0)} 个。"
                )
        if group in types:
            name = types[group].get(value)
            r.update(
                title=f"{value} · {name or '未知原值'}",
                status="部分" if name else "未知",
                source=PACK + " · " + PARSER + " · crates/avfx/src/sim/playback.rs",
                condition="解析与仿真分派按类型和宿主条件执行；一秒探针未记录该节点的逐次调用。",
            )
            if group == "type.Bind":
                r["stage"] = "绑定与模拟"
                r["condition"] = {
                    "Point": "需要有效端点与父矩阵。",
                    "Linear": "局部矩阵可求；外部目标及完整曲线受限。",
                    "Spline": "需兼容的轴连接、曲线与起终点。",
                    "Camera": "依赖相机、距离和随机输入。",
                    "LinearAdjust": "调整型局部矩阵；外部目标仍有限。",
                }.get(name, "需识别原始整数。")
            if group in ("type.Bind", "type.Efct"):
                r["source"] += " · icexiv-data/src/avfx/assets.rs"
            if name in ("ModelSkin", "Dissolve"):
                r["condition"] += " 需要演员或道具的表面；见 review/skin-surface。"
            if name == "Polygon":
                r["proof"] += " 锁定格式库未给 Polygon 定义 DataKind；renderer 有独立 Polygon 分派。"
            if name == "Reserve0":
                r.update(status="未知", condition="解析器识别保留值并跳过；尚无原包定义可建立渲染语义。")
        elif group == "opcode":
            r.update(
                stage="动作",
                path="TMB / 动作导入",
                title=(value + " " + opcode.get(value, "")).rstrip(),
                source=PACK + " · tools/action/import_action.rs · icexiv-data/src/tmb.rs",
            )
            if value in opcode:
                r.update(
                    status="部分", condition="独立 TMB 的可达命令，按 actor/track/chain 及资源种类提取。"
                )
            elif re.fullmatch(r"C\d{3}", value):
                r.update(
                    status="未知",
                    condition="独立动作导入器没有该命令的输出；尚缺此命令需要预览实现的语义证据。",
                    next="在样本的 TMTR 链定位实际引用，给出该命令对预览的影响或证明无需处理。",
                )
            else:
                r["condition"] = "TMLB 结构记录，需与命令及轨道的结构角色区分。"
        elif group.startswith("unparsed"):
            r.update(stage="格式与版本", condition="在该封装的头部或表边界解析失败；该文件不贡献内部标签。")
        elif group == "selector.Ptcl.RMT" and int(value) in blends:
            r.update(
                stage="GPU 与输出",
                title=f"RMT {value} → {blends[int(value)]}",
                status="部分",
                condition="前向 VFX 混合状态映射，其他 pass 和目标格式另验。",
                source=PACK + " · " + vfx,
            )
        yield r
