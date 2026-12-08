"""Extract the selected rustfmt-formatted declarations; reject unfamiliar syntax."""

import argparse
import json
import re
import subprocess
import tomllib
from pathlib import Path

from files import publish

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
# Stage, source, reviewed denominator. New members of these groups are automatic.
DATA = [
    ("模型与部件", "mdl/mod.rs", "MeshRole"),
    ("材质", "shpk.rs", "Stage ResourceKind KeyGroup"),
    ("材质", "mtrl.rs", "ColorLayout DyeOverrideProfile"),
    ("纹理", "tex/mod.rs", "Format Layout"),
    ("骨架与蒙皮", "sklb.rs", "Version"),
    ("动作", "tmb.rs", "ResourceKind"),
    ("场景", "sgb.rs", "Asset DependencyKind"),
    ("AVFX", "avfx.rs", "Kind"),
    ("AVFX", "avfx/assets.rs", "DataKind ReferenceKind ReferenceStatus"),
    ("绑定与模拟", "avfx/binder.rs", "BinderSlot"),
]
LOCAL = [
    ("入口", "src/scene/assembly_audit.rs", "Request"),
    ("入口", "src/scene/standalone.rs", "StandaloneSpec"),
    ("GPU 与输出", "src/inspector/viewport.rs", "Output"),
    ("入口", "src/scene/protocol.rs", "EntityAssetSpec FurnitureKindSpec ActorAppearanceSpec"),
    ("入口", "src/scene/web/commands.rs", "Command"),
    ("场景", "src/scene/protocol.rs", "AttachmentKind BackgroundMode"),
    ("动作", "src/scene/protocol.rs", "RecordSelector MotionClockMode"),
    ("动作", "src/scene/bundle.rs", "ActionPoseMode"),
    ("动作", "src/assets/formats/havok/animation.rs", "AnimationSourceKind"),
    ("动作", "src/scene/timeline/controller.rs", "ControllerPhase"),
    ("绑定与模拟", "src/scene/timeline/directional_goal.rs", "DirectionalQuery"),
    ("模型与部件", "src/assets/chara/models.rs", "CharaModelType"),
    ("模型与部件", "src/assets/chara/assemble.rs", "CharacterPartKind EarConcealment"),
    ("模型与部件", "src/assets/model.rs", "ModelMeshDrawRole"),
    ("骨架与蒙皮", "src/assets/model.rs", "PreparedModelRuntimeGeometryRequirements"),
    ("骨架与蒙皮", "src/assets/loaders/outfit.rs", "DressedBindSpace"),
    ("依赖", "src/assets/model.rs", "ModelLoadRole ModelLoadCandidateStatus"),
    (
        "材质",
        "src/assets/model.rs",
        "MaterialShaderFamily MaterialRenderMode MaterialAlphaMode MaterialDrawDepthMode MaterialLightingMode MaterialSpecularType MaterialFlowMode MaterialValueMode MaterialSubColorMode MaterialDecalColorMode MaterialSkinValueMode MaterialCharacterScrollVariant MaterialLightShaftType ModelMaterialReferenceFallbackKind PreparedMaterialUnsupportedInputs PreparedMaterialRuntimeInputRequirements",
    ),
    ("材质", "src/assets/formats/imc.rs", "ImcKind"),
    ("材质", "src/assets/formats/stm.rs", "StainingTemplateKind"),
    (
        "纹理",
        "src/assets/model.rs",
        "PreparedTextureBindings PreparedTextureArrayStatus PreparedTextureFilter PreparedTextureAddressMode PreparedTextureColorSpace PreparedUvSource ModelTextureKind",
    ),
    ("纹理", "src/assets/loaders/material_diagnostics.rs", "MaterialSamplerLogicalRole"),
    (
        "AVFX",
        "crates/avfx/src/parser.rs",
        "EmitterType ParticleType AvfxParticleData AvfxEmitterData AvfxEffectorData AvfxTimelineItemTarget AvfxTimelineClipType AvfxTimelineClipTarget VfxTextureSourceType",
    ),
    ("绑定与模拟", "crates/avfx/src/sim/trace.rs", "VfxTracePhase VfxTraceTarget VfxTraceAction"),
    ("绑定与模拟", "crates/avfx/src/sim/scheduling.rs", "CreationTarget"),
    ("绑定与模拟", "crates/avfx/src/sim/damage_circle.rs", "VfxDamageCircleGeometry VfxDamageCircleSource"),
    ("绑定与模拟", "crates/avfx/src/sim/model_skin_target.rs", "VfxModelSkinRegistration"),
    ("绑定与模拟", "crates/avfx/src/sim/binder.rs", "VfxBinderStep VfxBinderQueryStatus"),
    ("绑定与模拟", "crates/avfx/src/sim/binder_listener.rs", "VfxBinderListener"),
    ("绑定与模拟", "crates/avfx/src/sim/model_skin_target.rs", "VfxModelSkinTargetStatus"),
    ("绑定与模拟", "crates/avfx/src/sim/effector.rs", "VfxSceneEffectKind"),
    ("GPU 与输出", "src/assets/model.rs", "PreparedRenderPass"),
    (
        "GPU 与输出",
        "src/render/model/context.rs",
        "VfxSoftGeometry VfxDrawItem VfxDrawSegment DecalReceiver",
    ),
    ("GPU 与输出", "src/render/model/vfx.rs", "VfxBlendMode"),
    ("GPU 与输出", "src/render/model/pipelines.rs", "ModelPipelineBlend"),
    ("GPU 与输出", "src/render/model/options.rs", "ModelDebugMode ModelGlassBlendMode"),
    ("GPU 与输出", "src/render/model/postprocess.rs", "ScreenEffectStage"),
    ("依赖", "src/diagnostics.rs", "DiagnosticCode DiagnosticDomain"),
]


def members(text, name):
    m = re.search(
        r"^[^\n]*?\b(enum|struct) " + name + r"(?:<[^>]+>)? \{\n(.*?)^\}", text, re.MULTILINE | re.DOTALL
    )
    if not m:
        raise ValueError(name)
    found = {}
    first = text.count("\n", 0, m.start(2)) + 1
    for n, line in enumerate(m[2].splitlines(), first):
        if not line.strip() or line.lstrip().startswith(("//", "#")) or line.startswith("        "):
            continue
        if line.strip() in ("},", "),"):
            continue
        pattern = r"    (\w+)\s*(?:[,({=]|$)" if m[1] == "enum" else r"    pub (\w+):"
        member = re.match(pattern, line)
        if not member or member[1] in found:
            raise ValueError(f"{name} line {n}: {line}")
        found[member[1]] = [n, line.strip()]
    if not found:
        raise ValueError(f"empty {name}")
    return found


def locked_revision():
    (pkg,) = [
        p for p in tomllib.loads((ROOT / "Cargo.lock").read_text())["package"] if p["name"] == "icexiv-data"
    ]
    return pkg["source"].split("#")[1]


def collect_data(repo):
    rev = locked_revision()

    def read(path):
        return subprocess.check_output(["git", "-C", repo, "show", f"{rev}:src/{path}"], text=True)

    groups = []
    for stage, path, names in DATA:
        text = read(path)
        for name in names.split():
            groups.append([stage, "src/" + path, name, members(text, name)])
    assets = read("avfx/assets.rs")
    pairs = re.findall(r"\(Kind::(\w+), (\d+)\) => (\w+),", assets)
    types = {}
    for family, value, kind in pairs:
        table = types.setdefault(family, {})
        if value in table:
            raise ValueError(f"duplicate AVFX selector {family}/{value}")
        table[value] = kind
    if {kind for _, _, kind in pairs} != members(assets, "DataKind").keys():
        raise ValueError("unmapped AVFX DataKind")
    tmb = dict(re.findall(r'b"(C\d{3})" => \(ResourceKind::(\w+),', read("tmb.rs")))
    if not tmb:
        raise ValueError("missing TMB resource dispatch")
    return {
        "revision": rev,
        "modules": re.findall(r"^pub mod (\w+);", read("lib.rs"), re.MULTILINE),
        "groups": groups,
        "avfx": types,
        "tmb": tmb,
    }


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("data_repo", type=Path)
    p.add_argument("output", type=Path)
    a = p.parse_args()
    publish(a.output, json.dumps(collect_data(a.data_repo), ensure_ascii=False, indent=2) + "\n")
