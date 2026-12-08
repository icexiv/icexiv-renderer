"""Canonical navigation for audit rows. A sample locates a declaration, not its exclusive owner."""

import re
from pathlib import PurePosixPath

# Related audit paths share a subsystem. The path remains a level when it distinguishes inputs.
SUBSYSTEMS = {
    "模型与部件": {
        "几何与 LOD": ["模型 / MDL", "lod", "vertex", "模型 / 形态"],
        "子网格与绘制角色": ["武器 / 子网格", "MeshRole", "ModelMeshDrawRole"],
        "角色与装备部件": [
            "part",
            "equip-slot",
            "CharacterPartKind",
            "EarConcealment",
            "CharaModelType",
            "model-root",
        ],
    },
    "材质": {
        "材质选择与回退": ["物品 / IMC", "物品 / MTRL", "ImcKind", "ModelMaterialReferenceFallbackKind"],
        "色表与染色": ["ColorLayout", "DyeOverrideProfile", "StainingTemplateKind", "染色 / STM"],
        "运行时输入": ["PreparedMaterialRuntimeInputRequirements", "PreparedMaterialUnsupportedInputs"],
        "SHPK 程序结构": ["KeyGroup", "Stage", "ResourceKind"],
    },
    "动作": {
        "TMB 轨道与条件": ["TMB / 条件轨", "TMB / 条件表达式", "ResourceKind"],
        "姿势、骨架与混合": [
            "PAP / 动作混合",
            "面部 / 局部骨架",
            "ActionPoseMode",
            "AnimationSourceKind",
            "RecordSelector",
        ],
        "播放控制": ["MotionClockMode", "ControllerPhase"],
    },
    "纹理": {
        "容器与布局": ["Format", "Layout", "PreparedTextureArrayStatus", "模型 / GPU"],
        "绑定与采样": [
            "PreparedTextureBindings",
            "MaterialSamplerLogicalRole",
            "ModelTextureKind",
            "PreparedTextureAddressMode",
            "PreparedTextureColorSpace",
            "PreparedTextureFilter",
            "PreparedUvSource",
        ],
    },
    "绑定与模拟": {
        "绑定器与宿主查询": [
            "type.Bind",
            "DirectionalQuery",
            "BinderSlot",
            "VfxBinderQueryStatus",
            "VfxBinderStep",
            "VfxBinderListener",
        ],
        "碰撞与模型表面": [
            "粒子 / 碰撞",
            "AVFX / 模型表面",
            "VfxDamageCircleGeometry",
            "VfxDamageCircleSource",
            "VfxModelSkinRegistration",
            "VfxModelSkinTargetStatus",
        ],
        "调度与播放": ["AVFX / 固定宿主", "AVFX / 调度", "CreationTarget", "VfxSceneEffectKind"],
        "运行时跟踪": ["VfxTraceAction", "VfxTracePhase", "VfxTraceTarget"],
    },
    "入口": {
        "配方与装配": ["DB / 默认配方", "原生 / 装配步骤", "Native / 资源"],
        "场景与实体协议": [
            "Request",
            "ActorAppearanceSpec",
            "EntityAssetSpec",
            "FurnitureKindSpec",
            "StandaloneSpec",
            "Command",
        ],
    },
    "骨架与蒙皮": {
        "装备形变与蒙皮": [
            "模型 / 姿势",
            "角色 / 装备",
            "DressedBindSpace",
            "PreparedModelRuntimeGeometryRequirements",
        ],
        "骨架资源": ["演员 / 局部骨架", "Version"],
    },
}
PATH_NAMES = {
    "lod": "LOD 级别",
    "vertex": "顶点声明",
    "model-root": "模型资源目录",
    "part": "部件路径",
    "equip-slot": "装备槽位",
    "extension": "资源扩展名",
    "type.Bind": "绑定器类型",
}
NODES = {
    "Ptcl": "粒子",
    "Emit": "发射器",
    "Bind": "绑定器",
    "Efct": "效果器",
    "TmLn": "时间线",
    "Schd": "调度器",
}
NODE_TYPES = {
    "AvfxParticleData": "粒子",
    "ParticleType": "粒子",
    "AvfxEmitterData": "发射器",
    "EmitterType": "发射器",
    "AvfxEffectorData": "效果器",
}


FIELD_FAMILIES = {
    "运动与变换": "Pos Rot Scl Gra GraR ARs ARsR VRX VRXR VRY VRYR VRZ VRZR IAX IAXR IAY IAYR IAZ IAZR CCOT RBDT RoOT ROT Coll",
    "纹理层与 UV": "TC1 TC2 TC3 TC4 TN TR TP TD UVPT UvSN UvSt",
    "光照与色彩": "Col EnvT DirT EvAR DlAR LBAR bATM bAFg",
    "深度、裁剪与混合": "DsDt DsDw DsSp DOTy DpOf DwPr CulT RMT bNea bFar NeSt NeEd FaSt FaEd FaBP",
    "生命周期与生成": "Life LpSt LpEd CrC CrCR CrI CrIR ItEm ItPr EmCn PrCn",
}


def material_groups(row, entries):
    path = row["path"]
    key = row["id"].split("/", 1)[1]
    group, _, value = key.partition("/")
    if path in ("MaterialShaderFamily", "SHPK / 材质分派"):
        family = row["title"].split(" → ")[-1]
        return ["着色器族与包分派", family]
    if group.startswith(("shpk-default.", "shpk-node-key.")):
        kind, scope = group.split(".")
        return [
            "SHPK 选择键",
            scope,
            "默认值" if kind == "shpk-default" else "节点取值",
            value.split("=")[0],
        ]
    if group == "mtrl-variant":
        return ["MTRL 显式声明", "键值组合", value.split("=")[0]]
    if group.startswith(("shpk-resource.", "shpk-parameter", "mtrl-")):
        kinds = {
            "mtrl-constant": "常量",
            "mtrl-key": "选择键",
            "mtrl-sampler": "采样器",
            "shpk-parameter": "材质参数",
            "shpk-resource.Constant": "常量缓冲",
            "shpk-resource.Texture": "纹理资源",
            "shpk-resource.Sampler": "采样资源",
        }
        material = group.startswith("mtrl-")
        branch = ["MTRL 显式声明" if material else "SHPK 参数与资源", kinds[group]]
        sample = entries.get(key, {}).get("paths")
        if sample:
            path = PurePosixPath(sample[1])
            branch.append("VFS 样本 · " + ("/".join(path.parts[:2]) if material else path.name))
        else:
            branch.append("仅原包有声明")
        if group in ("mtrl-constant", "shpk-parameter"):
            # The material loader supplies symbolic names where a raw ID has known meaning.
            if len(row["title"].split()) > 1:
                branch.append("具名参数")
            else:
                # Raw hashes have no verified meaning. Index by the top two bits for lookup.
                quartile = int(value[2], 16) // 4
                branch.append(f"参数 ID · 0x{quartile * 4:x}…–0x{quartile * 4 + 3:x}…")
        return branch
    if path.startswith("Material"):
        return ["材质绘制模式", path]
    return None


def groups(row, entries):
    stage, path, title = (row[k] for k in ("stage", "path", "title"))
    parts = row["id"].split("/")
    if stage == "材质" and (branch := material_groups(row, entries)):
        return branch
    if stage == "格式与版本":
        if path in ("header", "layout"):
            return [parts[2][1:].upper(), "VFS 头字段" if path == "header" else "VFS 布局"]
        fmt = "TMLB" if "TMLB" in path else path.split(" / ")[-1].split("-")[0].upper()
        return [fmt, path]
    if stage == "AVFX":
        fields = path.split(".")
        if len(fields) >= 2 and fields[1] in NODES:
            branch = [NODES[fields[1]]]
            if len(fields) >= 3 and fields[2] in ("ItEm", "ItPr"):
                branch.append("子发射项 ItEm" if fields[2] == "ItEm" else "子粒子项 ItPr")
            branch.append({"field": "直接字段", "type": "类型分派", "selector": "选择值"}[fields[0]])
            if fields[0] == "selector":
                branch.append(fields[-1])
            if path in ("field.Emit", "field.Ptcl"):
                domain = next(
                    (label for label, tags in FIELD_FAMILIES.items() if title in tags.split()), "节点配置"
                )
                branch.append(domain)
            return branch
        if path in NODE_TYPES or path.startswith("AvfxTimeline"):
            return [NODE_TYPES.get(path, "时间线"), path]
        if path == "root":
            if title in NODES or title in ("Modl", "Tex") or title.endswith("Cn"):
                return ["文档根字段", "资源节点与计数"]
            if title.startswith(("Rv", "AF")):
                return ["文档根字段", "Rv / AF 通道"]
            return ["文档根字段", "布尔标志" if title.startswith("b") else "根配置"]
        if path == "DataKind":
            family = re.match(r"Binder|Particle|Emitter|Effector", title)
            return ["数据类型声明", family[0] if family else path]
    if path == "静态诊断分支":
        prefix = title.lower()
        for pattern, name in [
            (r"^(particle|ptcl|windmill|line)", "粒子"),
            (r"^emit", "发射器"),
            (r"^bind", "绑定器"),
            (r"staged playback", "分步播放"),
        ]:
            if re.search(pattern, prefix):
                return [path, name]
        return [path, "文档与宿主"]
    if path == "TMB / 动作导入":
        tag = parts[-1]
        if not re.fullmatch(r"C\d{3}", tag):
            return [path, "时间线结构标签"]
        if row["status"] == "部分":
            return [path, "有导入分派的命令"]
        decade = int(tag[1:]) // 10 * 10
        return [path, "待确认预览语义的命令", f"C{decade:03d}–C{decade + 9:03d}"]
    if path.startswith("WESL /"):
        return ["WESL 着色程序", parts[1], path.split(" / ")[1]]
    if path == "Web / Viewport":
        for pattern, name in [
            (r"actor|skeleton|rig", "演员与骨架"),
            (r"action|animation|track|seek|transport|play|pause", "动作与播放"),
            (r"camera|zoom|frame|render|screenshot|msaa", "相机与输出"),
            (r"diagnostic", "诊断"),
        ]:
            if re.search(pattern, title, re.IGNORECASE):
                return [path, name]
        return [path, "场景与实体"]
    label = PATH_NAMES.get(path, path)
    for subsystem, paths in SUBSYSTEMS.get(stage, {}).items():
        if path in paths:
            return [subsystem, label]
    return [label]
