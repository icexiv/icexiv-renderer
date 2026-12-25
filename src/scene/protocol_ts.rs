//! Deterministic TypeScript declaration emitter for the Rust-owned scene,
//! renderer capability, and diagnostic protocol (`web/scene-protocol.d.ts`).
//!
//! Run with `UPDATE_PROTOCOL_TS=1 cargo test protocol_ts_declarations_are_up_to_date`
//! to regenerate `web/scene-protocol.d.ts` after changing Rust protocol types.

/// Emit the complete TypeScript declarations matching `crate::scene::protocol`,
/// `crate::render::capabilities`, and `crate::diagnostics`.
pub fn render_protocol_dts() -> String {
    r#"// AUTO-GENERATED from Rust protocol definitions (`src/scene/protocol.rs`,
// `src/render/capabilities.rs`, `src/diagnostics.rs`).
// Do not edit manually; run:
//   UPDATE_PROTOCOL_TS=1 cargo test protocol_ts_declarations_are_up_to_date

/** Column-major 4×4 transform matrix. */
export type Matrix = Float32Array | number[];
export type XYZ = [number, number, number];
export type Basis = [XYZ, XYZ, XYZ];

// ---- Diagnostics (`src/diagnostics.rs`) ----

export type DiagnosticSeverity = "info" | "warning" | "error";
export type DiagnosticDomain =
  | "asset"
  | "material"
  | "skeleton"
  | "animation"
  | "avfx"
  | "scene"
  | "render"
  | "webGpu";
export type DiagnosticCode =
  | "missing_resource"
  | "resource_read_failed"
  | "parse_failed"
  | "material_fallback"
  | "missing_bone"
  | "avfx_unsupported_feature"
  | "avfx_tone_map_note"
  | "render_fallback"
  | "device_lost"
  | "other";

export interface DiagnosticEvent {
  severity: DiagnosticSeverity;
  domain: DiagnosticDomain;
  code: DiagnosticCode;
  entity?: string;
  path?: string;
  message: string;
}

// ---- Render Capabilities (`src/render/capabilities.rs`) ----

export type RenderSettingType = "enum" | "boolean" | "number";
export type RenderSettingValue = number | string | boolean;

export interface RenderSettingOption {
  value: RenderSettingValue;
  label: string;
}

export interface RenderSetting {
  id: string;
  label: string;
  description?: string;
  type: RenderSettingType;
  default: RenderSettingValue;
  values?: RenderSettingOption[];
  min?: number;
  max?: number;
  step?: number;
  runtimeSwitchable: boolean;
  getter: string;
  setter: string;
}

export interface RenderCapabilities {
  version: number;
  settings: RenderSetting[];
}

// ---- Camera & Environment (`src/scene/protocol.rs`) ----

export interface CameraState {
  yaw: number;
  pitch: number;
  roll: number;
  zoom: number;
  pan: [number, number];
}

export type BackgroundMode = "studio" | "solid" | "transparent";

export interface SceneBackground {
  mode: BackgroundMode;
  color: string;
}

/** Up to 16 lights. Directions point away from the lamp, cone half-angles in radians. */
export type LocalLight = {
  position: [number, number, number];
  color: [number, number, number];
  radius: number;
  shadowSlot?: 0 | 1 | 2 | 3;
} & ({ type: "point" } | {
  type: "spot";
  direction: [number, number, number];
  innerCone: number;
  outerCone: number;
});

export interface SceneLighting {
  localLights?: LocalLight[];
  yaw: number;
  key: number;
  ambient: number;
}

export type EnvProbeMode = "procedural" | "retailStudio" | "worldProbe" | "custom";
export interface EnvProbeSettings {
  mode?: EnvProbeMode;
  probeSpecularIntensity?: number;
  probeExposureScale?: number;
  /** Radians about positive Y. */
  probeRotationY?: number;
  probeMipBias?: number;
  probeAmbientBias?: number;
  probeReplaceBlend?: number;
  /** null restores automatic volume weighting. */
  probeBlend?: number | null;
  position?: XYZ;
  lvb?: string | null;
  paths?: [string | null, string | null];
}

export interface SceneEnvironment {
  probe?: EnvProbeSettings;
  background: SceneBackground;
  lighting: SceneLighting;
}

// ---- Scene Protocol (`src/scene/protocol.rs`) ----

export interface StandaloneAnimation {
  pap: string;
  record: string;
}

export interface ActorClipSource {
  pap: string;
  poseSklb?: string;
  record?: string | number;
}

export interface MeshAnimation {
  sklb: string;
  pap: string;
  record: string | number;
}

export type EquipmentSlotName =
  | "met"
  | "top"
  | "glv"
  | "dwn"
  | "sho"
  | "ear"
  | "nek"
  | "wrs"
  | "rir"
  | "ril"
  | "facewear";

export type EquipmentSlot = number | EquipmentSlotName;

export type EquipmentSlotVariant = "rir" | "ril" | "facewear";

export interface EquipmentPiece {
  itemId?: number;
  modelMain: string;
  modelSub?: string;
  /**
   * Wearable slot category: `3` (`met`), `4` (`top`), `5` (`glv`), `7` (`dwn`),
   * `8` (`sho`), `9` (`ear`), `10` (`nek`), `11` (`wrs`), `12` (`rir`, default
   * right ring), `24` (`ril`, left ring), `100` (`facewear`, independent 7.0
   * glasses/facewear coexisting with headgear slot `3`).
   */
  equipSlotCategory: number;
  /**
   * Optional slot disambiguator for EXD categories shared by multiple preview
   * slots: `"rir"` / `"ril"` (with `equipSlotCategory: 12`) or `"facewear"`
   * (with `equipSlotCategory: 3` or `100`).
   */
  slotVariant?: EquipmentSlotVariant;
  stainIds?: [number, number];
}

export type ActorAppearance =
  | { kind: "hair"; feature: number; color?: number; highlight?: number }
  | { kind: "facePaint"; feature: number; color: number; flip: boolean };

export interface SceneActor {
  customize: number[];
  equipment: EquipmentPiece[];
  sklb: string;
  pap?: string;
  poseSklb?: string;
  record?: string | number;
  appearance?: ActorAppearance;
}

export interface WeaponAsset {
  kind: "weapon";
  modelMain: string;
  modelSub?: string;
  stainIds?: [number, number];
  itemId?: number;
  model?: string;
  resident?: boolean;
  animation?: StandaloneAnimation;
  hiddenAttributes?: string[];
}

export interface EquipmentAsset extends EquipmentPiece {
  kind: "equipment";
  raceId?: number;
  model?: string;
}

export interface CharaAsset {
  kind: "chara";
  modelId: number;
  baseId: number;
  variantId?: number;
  charaKind?: string;
  isDemihuman?: boolean;
  model?: string;
  animation?: StandaloneAnimation;
}

export interface FurnitureAsset {
  kind: "furniture";
  modelKey: number;
  furnitureKind?: "indoor" | "outdoor";
  model?: string;
}

export interface ChocoboAsset {
  kind: "chocobo";
  headId?: number;
  bodyId?: number;
  feetId?: number;
  headVariant?: number;
  bodyVariant?: number;
  feetVariant?: number;
  model?: string;
}

export interface MeshAsset {
  kind: "mesh";
  model: string;
  materials?: Record<string, string>;
  variant?: number;
  sklb?: string;
  animation?: MeshAnimation;
}

export type EntityAsset =
  | (SceneActor & { kind: "actor" })
  | WeaponAsset
  | EquipmentAsset
  | CharaAsset
  | FurnitureAsset
  | ChocoboAsset
  | MeshAsset;

export interface EntityMotionClip {
  pap: string;
  record: string;
  sklb?: string;
}

export interface EntityMotion {
  clip?: EntityMotionClip;
  time?: number;
  paused?: boolean;
  clock?: "scene" | "parent";
  followRecords?: Record<string, string>;
  fallbackRecord?: string;
}

export interface EntityVariant {
  id: string;
  label?: string;
  asset: EntityAsset;
}

/** Per-instance preview policy, independent of game event routing. */
export type CombatStatusOverride =
  | {kind: "hitFlash"; strength: number; color: XYZ}
  | {kind: "frozen" | "petrified" | "stealth" | "metallize"; strength: number};

export interface InstanceOptics {
  combatStatus?: CombatStatusOverride;
  raceId?: number | null;
  rainWetness?: number;
  waterWetness?: number;
  waterlineHeight?: number;
  waterlineEnabled?: boolean;
  visorEnabled?: boolean;
  dynamicEmissiveMultiplier?: [number, number, number, number];
  cameraFill?: [number, number, number, number] | null;
  cameraLight?: [number, number, number, number] | null;
  cameraLightOffset?: [number, number, number];
  irisSphereGain?: number | null;
  irisSphereInverseRotation?: boolean;
  overrideWetness?: boolean;
  wetnessScale?: number;
  modelScale?: number;
  furCompositeAlpha?: number;
  probeMode?: "scene" | "studio" | "world";
}

export type SceneEntity = {
  optics?: InstanceOptics;
  id: string;
  transform?: Matrix;
  motion?: EntityMotion;
} & (
  | { asset: EntityAsset; variants?: never }
  | { variants: EntityVariant[]; asset?: never }
);

export type SceneAttachment = { parent: string; child: string } & (
  | { kind?: "bone"; anchor: string; offset?: Matrix; inheritBoneScale?: boolean }
  | { kind: "origin"; anchor?: never; offset?: Matrix }
  | { kind: "wear"; anchor?: never; offset?: never }
);

export interface SceneSelection {
  variants?: Record<string, string>;
  action?: string | null;
  entityActions?: Record<string, string | null>;
}

export interface SceneDocument {
  /** TerritoryType row supplying world-space collision to this scene. */
  territory?: number;
  entities: SceneEntity[];
  attachments?: SceneAttachment[];
  actions?: unknown[];
  initial?: SceneSelection;
  environment?: SceneEnvironment;
}

export interface CompiledLink {
  id: string;
  parent?: string;
  anchor?: string;
  rigidAnchor: boolean;
  transform?: number[];
  time?: number;
  paused?: boolean;
  parentClock: boolean;
}

export interface CompiledInstance {
  optics?: InstanceOptics;
  id: string;
  asset: EntityAsset;
  motion?: EntityMotion;
  transform?: number[];
  link: CompiledLink;
}

export interface CompiledSceneGraph {
  environment?: SceneEnvironment;
  instances: CompiledInstance[];
  variants: Record<string, EntityVariant[]>;
  selectedVariants: Record<string, string>;
  aliases: Record<string, string>;
  wearSlots?: Record<string, number>;
}

// ---- Hot Wardrobe & Lifecycle Protocol (`v0.7.0`) ----

export interface EquipmentStainResult {
  updated: boolean;
  entity: string;
  slot: number | null;
  stainIds: [number, number];
}

export interface ActorEquipmentSlotResult {
  entity: string;
  slot: number;
  visorSupported: boolean;
  residents: { entity: string; count: number; enabled: boolean }[];
}

export interface ParkResult {
  parked: boolean;
  releasedTransientBytes: number;
  offscreenPeakBytes: number;
}

export interface ResourceCacheStats {
  bytes: number;
  maxBytes: number;
  entries: number;
  scopes: number;
  hits: number;
  misses: number;
  evictions: number;
  evictedBytes: number;
}

export interface IcexivHotWardrobeApi {
  /**
   * When `true` (or when the `keep-alive` HTML attribute is present), DOM
   * disconnects park the viewport instead of destroying the Worker / GPUDevice.
   */
  keepAlive: boolean;
  readonly parked: boolean;

  /**
   * Park an idle viewport: stop RAF, drain in-flight GPU work, and release
   * regenerable transient RenderTargets while keeping compiled pipelines and
   * bounded asset caches alive.
   */
  park(): Promise<ParkResult>;

  /**
   * Resume a parked viewport: re-attach observers, reconfigure surface, and
   * render a clean first frame.
   */
  resume(): Promise<{ parked: boolean }>;

  /**
   * In-place dye stain update (`<16 ms`, zero scene/skeleton/mesh/texture rebuild).
   * - 2-arg form: targets a standalone equipment/weapon entity (`"item"`, `"item:sub"`, `"item:off"`)
   *   or a worn-attachment alias ID (`"gear:<slotKey>"`).
   * - 3-arg form: targets a specific equipment slot on a dressed actor.
   */
  setEquipmentStain(
    entity: string,
    stainIds: readonly [number, number],
  ): Promise<EquipmentStainResult>;
  setEquipmentStain(
    entity: string,
    slot: EquipmentSlot,
    stainIds: readonly [number, number],
  ): Promise<EquipmentStainResult>;

  /**
   * In-place single-slot equip, replace, or unequip (`null`) on a dressed actor,
   * reusing the base skeleton, body/face/hair, unchanged slots, and animation phase.
   */
  setActorEquipmentSlot(
    entity: string,
    slot: EquipmentSlot,
    piece: EquipmentPiece | null,
    options?: { signal?: AbortSignal },
  ): Promise<ActorEquipmentSlotResult>;
}
"#
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::{DiagnosticCode, DiagnosticDomain, DiagnosticEvent};
    use crate::render::default_render_capabilities;
    use crate::scene::protocol::{
        AttachmentKind, EntityAssetSpec, SceneAttachmentDoc, SceneDocument, SceneEntityDoc,
        SceneEnvironment, compile_scene_document,
    };

    #[test]
    fn protocol_ts_declarations_are_up_to_date() {
        let generated = render_protocol_dts();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("web/scene-protocol.d.ts");
        if std::env::var_os("UPDATE_PROTOCOL_TS").is_some() {
            std::fs::write(&path, &generated).expect("write web/scene-protocol.d.ts");
            return;
        }
        let actual = std::fs::read_to_string(&path)
            .expect("web/scene-protocol.d.ts must exist; run UPDATE_PROTOCOL_TS=1 cargo test");
        assert_eq!(
            actual, generated,
            "web/scene-protocol.d.ts drifted from Rust protocol definitions; run UPDATE_PROTOCOL_TS=1 cargo test protocol_ts_declarations_are_up_to_date"
        );
    }

    #[test]
    fn protocol_json_matches_documented_ts_field_names() {
        let doc = SceneDocument {
            territory: Some(128),
            entities: vec![SceneEntityDoc {
                optics: None,
                id: "model".into(),
                transform: None,
                motion: None,
                asset: Some(EntityAssetSpec::Mesh {
                    model: "chara/weapon/w0001/obj/body/b0001/model/w0001b0001.mdl".into(),
                    materials: None,
                    variant: Some(1),
                    sklb: None,
                    animation: None,
                }),
                variants: None,
            }],
            attachments: vec![],
            actions: vec![],
            initial: None,
            environment: Some(SceneEnvironment::default()),
        };
        let compiled = compile_scene_document(&doc, None).unwrap();
        let compiled_json = serde_json::to_value(&compiled).unwrap();
        assert_eq!(compiled_json["instances"][0]["link"]["rigidAnchor"], false);
        assert_eq!(compiled_json["instances"][0]["link"]["parentClock"], false);

        let caps_json = serde_json::to_value(default_render_capabilities()).unwrap();
        assert_eq!(caps_json["version"], 1);
        assert_eq!(caps_json["settings"][0]["runtimeSwitchable"], true);

        let diag = DiagnosticEvent::warning(
            DiagnosticDomain::WebGpu,
            DiagnosticCode::RenderFallback,
            "fallback",
        );
        let diag_json = serde_json::to_value(&diag).unwrap();
        assert_eq!(diag_json["domain"], "webGpu");
        assert_eq!(diag_json["code"], "render_fallback");

        let attachment = SceneAttachmentDoc {
            parent: "a".into(),
            child: "b".into(),
            kind: Some(AttachmentKind::Bone),
            anchor: Some("n_buki_r".into()),
            offset: None,
            inherit_bone_scale: Some(false),
        };
        let att_json = serde_json::to_value(&attachment).unwrap();
        assert_eq!(att_json["inheritBoneScale"], false);

        let weapon = EntityAssetSpec::Weapon {
            model_main: "1".into(),
            model_sub: None,
            stain_ids: None,
            item_id: None,
            model: None,
            resident: true,
            animation: None,
            hidden_attributes: vec!["atr_arrow".into()],
        };
        let weapon_json = serde_json::to_value(&weapon).unwrap();
        assert_eq!(weapon_json["hiddenAttributes"], serde_json::json!(["atr_arrow"]));
        let roundtrip: EntityAssetSpec = serde_json::from_value(weapon_json).unwrap();
        assert_eq!(roundtrip, weapon);

        let default_weapon: EntityAssetSpec = serde_json::from_value(serde_json::json!({
            "kind": "weapon",
            "modelMain": "1"
        }))
        .unwrap();
        let default_weapon_json = serde_json::to_value(&default_weapon).unwrap();
        assert!(default_weapon_json.get("hiddenAttributes").is_none());

        let clip_source = crate::scene::protocol::ActorClipSource {
            pap: "chara/human/c0801/animation/a0001/bt_2ff_emp/emote/b_pose01_loop.pap".into(),
            pose_sklb: Some("chara/human/c0801/skeleton/base/b0001/skl_c0801b0001.sklb".into()),
            record: Some(crate::scene::protocol::RecordSelector::Name("cbbm_pose01_2lp".into())),
        };
        let clip_json = serde_json::to_value(&clip_source).unwrap();
        assert_eq!(
            clip_json["poseSklb"],
            "chara/human/c0801/skeleton/base/b0001/skl_c0801b0001.sklb"
        );
        assert_eq!(clip_json["record"], "cbbm_pose01_2lp");
        let clip_roundtrip: crate::scene::protocol::ActorClipSource =
            serde_json::from_value(clip_json).unwrap();
        assert_eq!(clip_roundtrip, clip_source);
    }
}
