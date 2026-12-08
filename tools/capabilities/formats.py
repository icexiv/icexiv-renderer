"""Join pinned format variants and renderer declarations to runtime evidence."""

import re

from record import UNSEEN, described, read, row
from schema import LOCAL, members


def schemas(schema, entries, study):
    groups = [(s, p, n, members(read(p), n), False) for s, p, names in LOCAL for n in names.split()]
    groups.extend((*g, True) for g in schema["groups"])
    for stage, path, name, variants, external in groups:
        for member, (line, decl) in variants.items():
            if name in ("ParticleType", "EmitterType") and member != "Unknown":
                continue  # joined to original discriminants in pack_rows
            ident = f"{'data' if external else 'rust'}/{path}/{name}/{member}"
            origin = f"icexiv-data@{schema['revision'][:7]}/" if external else ""
            r = row(
                ident,
                stage,
                name,
                member,
                f"{origin}{path}:{line}",
                "锁定版数据读取器声明此值，消费和输出需分别核实。"
                if external
                else "实现声明了此分支或字段，默认审计未逐分支记录。",
            )
            if name == "EntityAssetSpec":
                key = "entity/" + member.lower()
                obs = entries.get(key, {})
                r.update(
                    status="部分",
                    condition="共享场景装配入口；资产变体和宿主输入另行验证。",
                    level="CPU" if obs else UNSEEN,
                    proof=described(obs) or "默认场景图中 0 个物品产生此实体。",
                    routes=obs.get("routes", {}),
                )
            elif name == "PreparedMaterialUnsupportedInputs":
                camel = re.sub(r"_([a-z])", lambda m: m[1].upper(), member)
                ids = study["batchFlags"].get(camel, []) if study else []
                r.update(
                    status="部分",
                    condition="准备阶段可标记此输入；实际宿主是否补足及画面后果须逐批确认。",
                    level="CPU" if ids else UNSEEN,
                    ids=ids,
                    proof=(
                        f"{len(study['batchItems'])} 件定向插桩中 {len(ids)} 件有批次置位。"
                        if study
                        else ""
                    )
                    + "完整物品快照未导出该位。",
                )
            elif name.startswith("VfxTrace"):
                r.update(
                    condition="显式宿主输入可记录创建、更新、准备与退役；默认快照未启用逐实例 trace。",
                    next="按 parent_instance、item_index 和 update 对照实际注册或拒绝的子项。",
                )
            elif name == "MaterialShaderFamily":
                if member != "Unknown":
                    r.update(
                        status="部分",
                        condition="有具名 SHPK 家族分派；按具体包名查询有效批次和 MTRL 资源。",
                    )
            elif name == "PreparedTextureColorSpace":
                r.update(
                    status="部分",
                    condition="Srgb 对应 Rgba8UnormSrgb；NonColor 对应 Rgba8Unorm。特殊纹理另行处理。",
                    source=r["source"] + " · src/render/model/material/textures.rs",
                )
            elif name == "AttachmentKind":
                r.update(
                    status="部分",
                    condition={
                        "Wear": "装备合入 wearer 槽；重复或不支持槽需要单独诊断。",
                        "Origin": "父实体原点变换，可叠加局部偏移。",
                        "Bone": "按父实例命名骨骼及姿势更新，可选择继承缩放。",
                    }.get(member, "待验证新的挂载语义。"),
                    source=r["source"] + " · src/scene/runtime/motion.rs",
                )
            elif name == "MeshRole":
                r.update(
                    status="部分",
                    condition="按角色准备绘制，水面、垂直雾与阴影各有通道及材质条件。",
                    source=r["source"] + " · src/assets/formats/mdl/geometry.rs · src/assets/model.rs",
                )
            elif name == "Format":
                code = int(decl.split("=")[1].strip(", "), 0)
                evidence = [
                    described(entries[k])
                    for ext in ("tex", "atex")
                    if (k := f"header/.{ext}/{code:#010x}") in entries
                ]
                r.update(
                    proof="；".join(evidence) or "锁定数据层列出此格式，本 VFS 的 TEX/ATEX 头部中 0 条。",
                    condition="查看 TEX 头部及相应文件的读取。渲染模型和 AVFX 各有布局、精度与上传约束。",
                )
            elif name == "Layout" and member == "Cube":
                r.update(
                    status="部分",
                    condition="模型 Environment 槽接受六面 Cube；crystal 材质采样条件与独立 AVFX 路径分别验证。",
                    source=r["source"] + " · src/assets/formats/tex.rs",
                )
            yield r
    # Keep the original deep link for the removed renderer dispatch case.
    yield row(
        "rust/src/assets/model.rs/ModelMeshDrawRole/Ignored", "模型与部件", "ModelMeshDrawRole", "Ignored（历史分派）",
        "05aa8b8 · src/assets/model.rs:414",
        "旧版将 VerticalFog 映射到 Ignored；7d6d12f 起由具名角色与专用绘制通道接管。",
        next_step="按 MeshRole/VerticalFog 查询当前实现与 GPU 证据。",
    )
    for mod in schema["modules"]:
        yield row(
            "module/" + mod,
            "依赖",
            "锁定格式库",
            mod,
            "icexiv-data@" + schema["revision"][:7] + "/src/lib.rs",
            "公开模块界定可读取或解析的数据域。模块存在并不说明场景入口消费该格式。",
        )
