export * from "./scene-protocol.js";

import type {
  BackgroundMode,
  Basis,
  CameraState,
  DiagnosticEvent,
  EntityMotion,
  EquipmentPiece,
  Matrix,
  MeshAsset,
  ObjectAsset,
  RenderCapabilities,
  RenderSettingValue,
  SceneActor,
  SceneAttachment,
  SceneBackground,
  SceneDocument,
  SceneEnvironment,
  SceneLighting,
  SceneSelection,
  StandaloneAnimation,
  WeaponAsset,
  XYZ,
} from "./scene-protocol.js";

/** Canonical declarative scene type (alias for Rust-owned `SceneDocument`). */
export type PreviewScene = SceneDocument;

export type ResourceReader = (path: string, sha256: string) => Uint8Array | Promise<Uint8Array>;
export type Files = Record<string, string>;
export interface StandalonePlayback { record: string; clips: { name: string; duration: number }[] }
export interface Target { origin: number; kind: number; id: number }
export interface ElementFrame { id: number; position: XYZ; basis: Basis }
export interface Binding {
  target: Target;
  position: XYZ;
  logical_position?: XYZ;
  quaternion?: [number, number, number, number];
  scale?: XYZ;
  elements?: ElementFrame[];
}
export type DirectionalGoal = { occurrence: number; binder: number; ordinal: number } &
  ({ basis: Basis; position: XYZ; missing?: never } | { missing: true; basis?: never; position?: never });
export interface ControllerInput {
  occurrence: number;
  allocation_available?: boolean;
  eligible?: boolean | null;
  context_code?: number;
  state_32?: boolean;
  manager_ready?: boolean;
}
export interface ActionPreview {
  controllers?: ControllerInput[];
  units_per_second: number;
  bindings: Binding[];
  enabled_tracks?: [string, number][];
  /** Resolved integer TMTR variable words; nonempty enabled_tracks overrides this evaluator. */
  condition_inputs?: {
    variables?: Record<string, number>;
    actors?: Record<string, Record<string, Record<string, number>>>;
  };
  crossfade_clips?: boolean;
  command_frames?: { occurrence: number; position: XYZ; basis: Basis; scale: XYZ }[];
  directional_goals?: DirectionalGoal[];
  ground_triangles?: [XYZ, XYZ, XYZ][];
  /** Pre-initialization slot bytes, keyed by C012 occurrence, Ptcl index, and staged instance ID. */
  simple_slot_captures?: Record<number, Record<number, Record<string, number[]>>>;
}
export interface Link {
  tmb: string;
  actor: number;
  track: number;
  command: number;
  actor_start: number;
  track_start: number;
  start: number;
  duration: number;
  ability_delay: number;
  conditions: [number, number, number][] | null;
}
export interface EffectCommand {
  chain: Link[];
  avfx: string;
  targets: [Target, Target];
  scale: XYZ;
  position: XYZ;
  rotation_radians: XYZ;
  color: [number, number, number, number];
  visibility: number;
}
export interface ActionCommands {
  effects: EffectCommand[];
  clips: { name: string; chain: Link[] }[];
}
export interface ActionBundle extends ActionCommands {
  action: number;
  timeline: number;
  entry: string;
  files: Files;
  sklb: string | null;
  paps: Record<string, string>;
  unresolvedClips: string[];
}
export interface SceneAction {
  id: string;
  label?: string;
  target?: string;
  endpoints?: { entity: string; anchor?: string; target: { origin: number; kind: number; id: number } }[];
  program: Omit<ActionBundle, "files" | "action" | "timeline"> & {
    action?: number | null;
    timeline?: number | null;
    papSkeletons?: Record<string, string>;
    props?: {
      modelMain: string;
      bone?: string;
      summonId?: number;
      atchState?: number;
      attachment?: { anchor: string; offset?: Matrix };
      attachmentBySkeleton?: Record<string, { anchor: string; offset?: Matrix }>;
      chain: ActionBundle["clips"][number]["chain"];
    }[];
  };
  preview: ActionPreview;
}

export interface SceneSource {
  identityFor?(root: string): unknown;
  read(path: string, options: { root: string; signal: AbortSignal }): Promise<Uint8Array> | Uint8Array;
}

export interface ResidentControl { entity: string; count: number; enabled: boolean }

export interface ViewportLogEntry {
  t: number;
  source: "viewport" | "worker";
  level: "info" | "warn" | "error";
  message: string;
}

export interface DependencyRunSummary {
  t: number;
  kind: string;
  root: string;
  status: "ok" | "error";
  rounds: number;
  fileCount: number;
  bytes: number;
  fetchMs: number;
  probeMs: number;
  totalMs: number;
  absentCount: number;
  absentPaths: string[];
  error?: string;
}

export interface GpuDiagnostics {
  adapter?: {
    name: string;
    vendor: number;
    device: number;
    deviceType: string;
    driver: string;
    driverInfo: string;
    backend: string;
  };
  surfaceFormat?: string;
  canvasSize?: [number, number];
  msaaSamples?: 1 | 4;
  bcCompression?: boolean;
  enabledFeatures?: string;
  adapterFeatures?: string;
  limits?: Record<string, number>;
  uncapturedErrors?: string[];
  diagnostics?: string[];
  offhandDiagnostics?: string[];
  panics?: string[];
}

export interface ViewportDiagnostics {
  loaded: boolean;
  workerActive: boolean;
  deviceLoss: string | null;
  lastError: { t: number; message: string } | null;
  gpu: GpuDiagnostics | null;
  warnings: string[];
  events?: DiagnosticEvent[];
  playback: {
    paused: boolean;
    currentTime: number;
    duration: number;
    loopRange: number[] | null;
    camera: CameraState;
  };
  dependencyRuns: DependencyRunSummary[];
  logs: ViewportLogEntry[];
}

export interface SceneControls {
  parts: { id: string; label: string }[];
  actions: { id: string; label: string }[];
  variants: Record<string, { id: string; label: string }[]>;
  animations: Record<string, StandalonePlayback>;
  transport?: string;
  entityActions: Record<string, string>;
  actionEntity?: string;
  selected: SceneSelection;
  resident: boolean;
  residents: ResidentControl[];
  timeline: boolean;
  playback: StandalonePlayback | null;
  warnings: string[];
}

export interface RidingRecipe {
  entity?: string;
  anchor: string;
  offset?: Matrix;
  motion: EntityMotion;
  seats?: {
    index: number;
    anchor: string;
    offset: Matrix;
    riders: Record<string, { scale: number; motion: EntityMotion }>;
  }[];
}

export function heldAttachment(
  actor: { weaponBindings?: { ranges: [number, string][]; drawn: Record<string, { anchor: string; offset: Matrix }> } },
  main: string,
  legacy?: { anchor?: string; bone?: string; offset?: Matrix; grip?: Matrix },
): { anchor: string; offset?: Matrix };

export function mountedScene(
  scene: SceneDocument,
  recipe: RidingRecipe,
  occupants: { id: string; seat: number; key: string; actor: SceneActor }[],
): SceneDocument;

// ---- Deprecated pre-alpha scene schema & helper types (scheduled for removal before 0.1.0) ----

/** @deprecated Use `SceneActor` with `loadScene()` instead of `setActorBundle()`. */
export interface ActorManifest {
  customize: number[];
  equipment: EquipmentPiece[];
  sklb: string;
  pap: string;
  record: number;
  files: Files;
}

/** @deprecated Use `WeaponAsset` inside `SceneEntity`. */
export interface WeaponPart extends WeaponAsset { id: string; label?: string }
/** @deprecated Use `MeshAsset` inside `SceneEntity`. */
export interface MeshPart extends MeshAsset { id: string; label?: string }
/** @deprecated Use `ObjectAsset` inside `SceneEntity`. */
export interface ObjectPart extends ObjectAsset { id: string; label?: string }

/** @deprecated Construct `SceneDocument` with `entities` and `attachments` directly. */
export interface LegacyPreviewScene {
  territory?: number;
  parts?: (WeaponPart | MeshPart | ObjectPart)[];
  actor?: SceneActor;
  attachment?: { bone: string; grip?: Matrix };
  actions?: SceneAction[];
  props?: { id: string; model: string; main: string; bone: string; grip?: Matrix }[];
  initial?: SceneSelection;
}

/** @deprecated Construct `SceneDocument` directly. */
export function entityScene(input: LegacyPreviewScene | SceneDocument): SceneDocument;

/** @deprecated Adapter for legacy model exports; prefer constructing `SceneDocument` directly. */
export function modelPartScene(
  manifest: {
    files: Files;
    parts?: object[];
    animation?: MeshAsset["animation"];
    resourceGroups?: Record<string, Files>;
  },
  part: {
    model: string;
    materials?: Files;
    effect?: object;
    standalonePreview?: object;
    scene?: SceneDocument;
  },
  basic?: boolean,
): { scene: SceneDocument; groups: Map<string, Files> };

export class IcexivViewport extends HTMLElement {
  // ---- Primary Scene API ----

  readonly sceneControls: SceneControls;
  readonly residentEnabled: boolean;
  readonly paused: boolean;
  readonly currentTime: number;
  readonly duration: number;
  readonly zoom: number;
  readonly timeline: {
    duration: number;
    loopRange: number[] | null;
    hasFiniteDuration: boolean;
    hasContinuous: boolean;
    roots: unknown[];
  } | null;

  /** Renderer-owned settings schema; safe to call before opening a scene. */
  getRenderCapabilities(): Promise<RenderCapabilities>;
  /** Read a setting advertised by `getRenderCapabilities()`. */
  getRenderSetting(id: string): Promise<RenderSettingValue | null>;
  /** Validate and apply a setting advertised by `getRenderCapabilities()`. */
  setRenderSetting(id: string, value: RenderSettingValue): Promise<void>;

  /** Primary entry point: load a declarative `SceneDocument`. */
  loadScene(
    scene: SceneDocument | LegacyPreviewScene,
    options: { source: SceneSource; signal?: AbortSignal; selection?: SceneSelection },
  ): Promise<SceneControls>;
  dispose(): void;

  /** Entity variants, attachments, animations, actions, and resident VFX. */
  selectVariant(entity: string, id: string, options?: { signal?: AbortSignal }): Promise<SceneControls>;
  selectEntityAnimation(entity: string, record: string): Promise<void>;
  setTransportEntity(entity: string): Promise<void>;
  entityWorld(entity: string, bone?: string): Promise<Float32Array>;
  entityState(entity: string): Promise<{ world: Float32Array; visible: boolean; time: number; actionTime?: number }>;
  selectEntityAction(entity: string, id: string | null, options?: { signal?: AbortSignal }): Promise<SceneControls>;
  seekEntityAction(entity: string, seconds: number): Promise<void>;
  setActionTransport(entity: string): Promise<void>;
  setAttachment(
    child: string,
    relation:
      | { parent: string; kind?: "bone"; anchor: string; offset?: Matrix; inheritBoneScale?: boolean }
      | { parent: string; kind: "origin"; offset?: Matrix }
      | null,
    rootTransform?: Matrix,
  ): Promise<void>;
  setEntityResidentEnabled(entity: string, enabled: boolean): Promise<void>;
  replayEntityResident(entity?: string | null): Promise<void>;
  setActionTarget(binding: Binding, entity?: string): Promise<void>;
  setActionElements(selector: Target, elements: ElementFrame[], entity?: string): Promise<void>;
  setDirectionalGoal(frame: DirectionalGoal, entity?: string): Promise<void>;
  setTrackEnabled(node: unknown, enabled: boolean): Promise<void>;

  /** Clock & playback controls. */
  play(): void;
  pause(): void;
  seek(seconds: number): void;
  stepScene(ticks?: number): Promise<void>;
  frame(): void;

  /** Camera & environment controls. */
  setZoom(zoom: number): void;
  getCamera(): CameraState;
  setCamera(state: Partial<CameraState>): Promise<void>;
  resetCamera(): Promise<void>;
  setCameraPreset(name: string): Promise<void>;
  getSceneEnvironment(): SceneEnvironment;
  setSceneEnvironment(env: {
    background?: Partial<SceneBackground>;
    lighting?: Partial<SceneLighting>;
  }): Promise<void>;
  resetSceneEnvironment(): Promise<void>;

  /** Diagnostics & screenshots. */
  getDiagnostics(options?: { timeoutMs?: number }): Promise<ViewportDiagnostics>;
  captureScreenshot(options?: { type?: string; quality?: number; background?: BackgroundMode | string }): Promise<Blob>;
  clearDiagnosticsLog(): void;

  /** Convenience MSAA accessor backed by `getRenderCapabilities()` / `setRenderSetting("msaa", ...)`. */
  msaaSamples: 1 | 4 | null;
  setMsaaSamples(samples: 1 | 4): Promise<void>;

  // ---- Deprecated Legacy API (scheduled for removal before 0.1.0) ----

  /** @deprecated Use `selectVariant(entity, id)` instead. */
  selectPart(id: string, options?: { signal?: AbortSignal }): Promise<SceneControls>;
  /** @deprecated Use `selectEntityAction(entity, id)` instead. */
  selectAction(id: string | null, options?: { signal?: AbortSignal }): Promise<SceneControls>;
  /** @deprecated Use `setEntityResidentEnabled(entity, enabled)` instead. */
  setEffectEnabled(enabled: boolean): Promise<void>;
  /** @deprecated Use `replayEntityResident(entity)` instead. */
  replayEffect(): Promise<void>;
  /** @deprecated Use `entityWorld(id, bone)` instead. */
  attachmentFrames(): Promise<{ parent: Float32Array; child: Float32Array; hand?: Float32Array; weaponRoot?: Float32Array }>;
  /** @deprecated Use `loadScene()` instead. */
  openScene(): Promise<void>;
  /** @deprecated Use `loadScene()` with an `actor` entity instead. */
  setActorBundle(
    actor: ActorManifest,
    read: ResourceReader,
    overrides?: { files?: Files; customize?: number[]; equipment?: EquipmentPiece[] },
  ): Promise<void>;
  /** @deprecated Use `loadScene()` with updated `actor` equipment instead. */
  updateActorBundle(...args: Parameters<IcexivViewport["setActorBundle"]>): Promise<void>;
  /** @deprecated Use `loadScene()` with a `prop` entity and `attachments` instead. */
  addProp(id: string, main: string, bone: string, files: Files, read: ResourceReader): Promise<void>;
  /** @deprecated Use `loadScene()` with `actions` and `selectEntityAction()` instead. */
  playActionBundle(bundle: ActionBundle, preview: ActionPreview, read: ResourceReader): Promise<string[] | undefined>;
  /** @deprecated Use `loadScene()` with an `object` entity instead. */
  setStandalone(spec: object, files: Files, read: ResourceReader, animation?: StandaloneAnimation): Promise<StandalonePlayback | null>;
  /** @deprecated Use `selectEntityAnimation(entity, record)` instead. */
  selectStandaloneAnimation(record: string): Promise<void>;
  /** @deprecated Use `seek(seconds)` instead. */
  seekStandaloneAnimation(seconds: number): Promise<void>;
  /** @deprecated Use `loadScene()` or `dispose()` instead. */
  clearStandalone(): Promise<void>;
}

declare global {
  interface HTMLElementTagNameMap {
    "icexiv-viewport": IcexivViewport;
  }
}
