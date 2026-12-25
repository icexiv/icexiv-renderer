export * from "./scene-protocol.js";

import type {
  ActorClipSource,
  ActorEquipmentSlotResult,
  BackgroundMode,
  Basis,
  CameraState,
  DiagnosticEvent,
  EntityMotion,
  EquipmentPiece,
  EquipmentSlot,
  EquipmentSlotName,
  EquipmentSlotVariant,
  EquipmentStainResult,
  Matrix,
  ParkResult,
  RenderCapabilities,
  RenderSettingValue,
  ResourceCacheStats,
  SceneActor,
  SceneDocument,
  SceneBackground,
  SceneEnvironment,
  SceneLighting,
  SceneSelection,
  XYZ,
} from "./scene-protocol.js";


export type Files = Record<string, string>;
export interface StandalonePlayback { record: string; clips: { name: string; duration: number }[] }
export interface ActorClipOptions extends ActorClipSource {
  /** Optional one-shot transition clip played once before seamlessly looping into the target clip. */
  intro?: ActorClipSource;
  /** Optional AbortSignal to cancel in-flight resource reads for this clip switch. */
  signal?: AbortSignal;
}
export interface ActorClipResult {
  applied: boolean;
  playback?: StandalonePlayback;
  loopRecord?: string;
  loopDuration?: number;
  hasIntro?: boolean;
}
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
type RGBA = [number, number, number, number];
export type VisualCommand = { chain: Link[] } & (
  | { kind: "fade"; from: number; to: number; mask: number }
  | { kind: "color"; from: RGBA; to: RGBA }
  | { kind: "move"; backwards: boolean; curveId: number; keys: [number, number, number, number, number][] }
  | { kind: "weaponPart"; part: number; hideStart: boolean; hideEnd: boolean }
  | { kind: "weaponAnimation"; animation: number; target: number }
);
export interface ActionCommands {
  visualCommands?: VisualCommand[];
  effects: EffectCommand[];
  clips: { name: string; chain: Link[]; sourceFrames?: [number, number]; neutralBlendFrames?: number }[];
}
export interface ActionBundle extends ActionCommands {
  action: number | null;
  timeline: number;
  entry: string;
  files: Files;
  sklb: string | null;
  paps: Record<string, string>;
  papSkeletons?: Record<string, string>;
  papLayers?: Record<string, "face">;
  weaponStyle?: string | null;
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
  exists?(path: string, options: {root: string; signal: AbortSignal}): boolean | Promise<boolean>;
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
  status: "ok" | "error" | "cancelled";
  batches: number;
  fileCount: number;
  bytes: number;
  fetchMs: number;
  totalMs: number;
  absentCount: number;
  absentPaths: string[];
  error?: string;
}

export interface WebGpuAdapterInfo {
  vendor: string;
  architecture: string;
  device: string;
  description: string;
}

export interface WebGpuAdapterProbe {
  isFallbackAdapter: boolean;
  softwareFallback: boolean;
  info: WebGpuAdapterInfo | null;
}

export interface GpuDiagnostics {
  assetCacheHits?: number;
  assetCacheMisses?: number;
  assetCacheEvictions?: number;
  assetCacheBudgetBytes?: number;
  cachedGpuBytes?: number;
  uploadedBytes?: number;
  liveInstances?: number;
  parked?: boolean;
  uploadedTextureBytes?: number;
  textureCacheHits?: number;
  textureCacheMisses?: number;
  liveTextures?: number;
  liveTextureBytes?: number;
  adapter?: {
    name?: string;
    vendor?: number;
    device?: number;
    deviceType?: string;
    driver?: string;
    driverInfo?: string;
    backend?: string;
    isFallbackAdapter?: boolean;
    softwareFallback?: boolean;
    webgpuInfo?: WebGpuAdapterInfo | null;
  };
  isFallbackAdapter?: boolean;
  softwareFallback?: boolean;
  surfaceFormat?: string;
  canvasSize?: [number, number];
  msaaSamples?: 1 | 4;
  deviceCapabilities?: {
    sampledTextures: number;
    samplers: number;
    storageBuffers: number;
    storageTextures: number;
    colorBytesPerSample: number;
    sampleCounts: number[];
    compute: boolean;
    softwareFallback?: boolean;
  };
  effectiveSamples?: 0 | 1 | 4;
  effectiveTier?: "auto" | "high" | "medium" | "low";
  offscreenPeakBytes?: number;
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
  parked: boolean;
  keepAlive: boolean;
  isFallbackAdapter: boolean;
  softwareFallback: boolean;
  deviceLoss: string | null;
  lastError: { t: number; message: string } | null;
  gpu: GpuDiagnostics | null;
  resourceCache: ResourceCacheStats;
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
  actions: { id: string; label: string; target?: string }[];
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

export const EQUIP_SLOT_CATEGORY: Readonly<Record<EquipmentSlotName, number>>;

export function resolveEquipmentSlot(slot: EquipmentSlot | string): number;

export function heldAttachment(
  actor: { weaponBindings: { ranges: [number, string][]; drawn: Record<string, { anchor: string; offset: Matrix }> } },
  main: string,
): { anchor: string; offset?: Matrix };

export function mountedScene(
  scene: SceneDocument,
  recipe: RidingRecipe,
  occupants: { id: string; seat: number; key: string; actor: SceneActor }[],
): SceneDocument;

export function isSoftwareRendererText(text: string): boolean;

export function classifyWebGpuAdapter(
  adapter?: { isFallbackAdapter?: boolean; info?: Partial<WebGpuAdapterInfo> & { isFallbackAdapter?: boolean } | null } | null,
  info?: (Partial<WebGpuAdapterInfo> & { isFallbackAdapter?: boolean }) | null,
): WebGpuAdapterProbe;

export function probeWebGpuAdapter(
  gpu?: { requestAdapter?: () => Promise<unknown> } | null,
): Promise<WebGpuAdapterProbe | null>;

export function computeCanvasPixelSize(
  cssWidth: number,
  cssHeight: number,
  dpr?: number,
  options?: { softwareFallback?: boolean; qualityTier?: "auto" | "high" | "medium" | "low" },
): [number, number];

export function mapScreenOrbitDelta(
  screenRight: number,
  screenUp: number,
  pitch?: number,
  roll?: number,
): [number, number];

export class IcexivViewport extends HTMLElement {
  // ---- Primary Scene API ----

  readonly sceneControls: SceneControls;
  readonly residentEnabled: boolean;
  readonly isFallbackAdapter: boolean;
  readonly softwareFallback: boolean;
  readonly paused: boolean;
  readonly parked: boolean;
  /**
   * When `true` (or when `keep-alive` / `persist` attribute is set), DOM
   * disconnects park transient targets instead of destroying the Worker / GPUDevice.
   * Defaults to `false`.
   */
  keepAlive: boolean;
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
  /** Automatic camera-distance selection or the requested model detail level. */
  readonly shadowsEnabled: boolean;
  readonly taaEnabled: boolean;
  readonly dofEnabled: boolean;
  readonly colorGradeStrength: number;
  setDepthOfField(lens: {focusDistance: number; focusRange: number; nearRadius: number; farRadius: number}): Promise<void>;
  setColorLut(lut: {side: number; rgb: [number, number, number][]} | null): Promise<void>;
  setTaaEnabled(value: boolean): Promise<void>;
  setDofEnabled(value: boolean): Promise<void>;
  setColorGradeStrength(value: number): Promise<void>;
  readonly ssaoEnabled: boolean;
  setShadowsEnabled(value: boolean): Promise<void>;
  setSsaoEnabled(value: boolean): Promise<void>;
  readonly modelLod: "auto" | 0 | 1 | 2;
  setModelLod(value: "auto" | 0 | 1 | 2): Promise<void>;
  /** Validate and apply a setting advertised by `getRenderCapabilities()`. */
  setRenderSetting(id: string, value: RenderSettingValue): Promise<void>;

  /** Primary entry point: load a declarative `SceneDocument`. */
  loadScene(
    scene: SceneDocument,
    options: { source: SceneSource; signal?: AbortSignal; selection?: SceneSelection },
  ): Promise<SceneControls>;
  /** Stop RAF, drain in-flight GPU work, and release regenerable transient RenderTargets while keeping pipelines & caches alive. */
  park(): Promise<ParkResult>;
  /** Re-activate canvas observers, reconfigure surface, and render a clean first frame. */
  resume(): Promise<{ parked: boolean }>;
  /** Enable `keepAlive`, park transient targets, and detach from the current DOM parent without terminating the Worker. */
  detach(): Promise<ParkResult>;
  /** Mount into `container` (if supplied) and resume rendering cleanly. */
  attach(container?: Node | null): Promise<{ parked: boolean }>;
  /** Configure bounded LRU memory limits for GPU assets and JS VFS byte cache. */
  setCacheBudgets(budgets: { assetCacheBudgetBytes?: number; resourceCacheBudgetBytes?: number }): Promise<void>;
  dispose(): void;

  /** Entity variants, attachments, animations, actions, and resident VFX. */
  selectVariant(entity: string, id: string, options?: { signal?: AbortSignal }): Promise<SceneControls>;
  selectEntityAnimation(entity: string, record: string, options?: { introRecord?: string }): Promise<void>;
  /** Hot-swap an actor's PAP clip (with optional retargeting `poseSklb` and one-shot `intro` clip) in place without rebuilding GPU resources. */
  setActorClip(entity: string, options: ActorClipOptions): Promise<ActorClipResult>;
  /** Show or hide submeshes matching an MDL attribute name (e.g. `"atr_arrow"`), preserving unrelated hidden mesh indices. */
  setVisor(entity: string, enabled: boolean, immediate?: boolean): Promise<void>;
  setAttributeVisible(entity: string, attribute: string, visible: boolean): Promise<void>;
  /**
   * In-place dye stain update (`<16 ms`, zero scene/skeleton/mesh/texture rebuild).
   * - 2-arg form: targets a standalone equipment/weapon entity (`"item"`, `"item:sub"`, `"item:off"`)
   *   or a worn-attachment alias ID (`"gear:<slotKey>"`).
   * - 3-arg form: targets a specific equipment slot on a dressed actor.
   */
  setEquipmentStain(entity: string, stainIds: readonly [number, number]): Promise<EquipmentStainResult>;
  setEquipmentStain(entity: string, slot: EquipmentSlot, stainIds: readonly [number, number]): Promise<EquipmentStainResult>;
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
  setTransportEntity(entity: string): Promise<void>;
  entityWorld(entity: string, bone?: string): Promise<Float32Array>;
  entityState(entity: string): Promise<{ world: Float32Array; weaponAnimations: {occurrence: number; target: number; animation: number; localSeconds: number}[]; visible: boolean; time: number; actionTime: number | null; actionId: string | null; actionClip: {name: string; start: number; end: number; occurrence: number} | null; finished: boolean | null }>;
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
  /** Per-instance terrain.shpk edge displacement in model space. Defaults to zero. */
  setTerrainPlateEdges(entity: string, edges: {
    x: [number, number, number, number];
    z: [number, number, number, number];
    normalBias: number;
  }): Promise<void>;
  replayEntityResident(entity?: string | null): Promise<void>;
  replayScene(seed?: [number, number, number, number] | Uint32Array): Promise<void>;
  randomState(): Promise<[number, number, number, number]>;
  entityActionControllerStatus(entity: string, occurrence: number): Promise<{
    phase: "waiting" | "allocation_failed" | "ineligible" | "state_blocked" | "attached" | "detached" | "released" | "skipped";
    external: boolean;
    trigger_requests: number;
    trigger_attached: boolean;
    state_32_stop: boolean;
  } | null>;
  setEntityActionController(entity: string, input: ControllerInput): Promise<void>;
  endEntityActionCommands(entity: string): Promise<void>;
  actorPartialRigs(entity: string): Promise<string[]>;
  actorPartialSkeleton(entity: string, path: string): Promise<{names: string[]; rest: Float32Array}>;
  /** Last simulated world positions and capsules. Joint angles are in radians. */
  actorClothState(entity: string): Promise<{
    nodes: {bone: string; position: [number, number, number]; localRadius: number; angle: number}[];
    capsules: {start: [number, number, number]; end: [number, number, number]; radius: number}[];
    contacts: number;
  }>;
  setActorCloth(entity: string, wind: [number, number, number] | null): Promise<void>;
  setActorPartialPose(entity: string, path: string, locals: Float32Array): Promise<void>;
  setActorPartialClip(entity: string, path: string, pap: Uint8Array, name: string, looping?: boolean): Promise<number>;
  clearActorPartial(entity: string, path: string): Promise<void>;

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
    probe?: SceneEnvironment["probe"] | null;
  }): Promise<void>;
  resetSceneEnvironment(): Promise<void>;

  /** Diagnostics & screenshots. */
  getDiagnostics(options?: { timeoutMs?: number }): Promise<ViewportDiagnostics>;
  captureScreenshot(options?: { type?: string; quality?: number; background?: BackgroundMode | string }): Promise<Blob>;
  clearDiagnosticsLog(): void;

  /** Convenience MSAA accessor backed by `getRenderCapabilities()` / `setRenderSetting("msaa", ...)`. */
  msaaSamples: 1 | 4 | null;
  frameOptions: {
    qualityTier?: "auto" | "high" | "medium" | "low";
    offscreenBudgetBytes?: number;
    outputColorMode?: "legacySrgb" | "gameSqrtUnorm";
    gammaSlider?: number;
    colorVisionFilter?: "protanopia" | "deuteranopia" | "tritanopia";
    autoExposure?: boolean;
    wetness?: number;
    specularGlareGain?: number;
    subsurfaceAo?: number;
    materialDiffusion?: boolean;
    localLights?: SceneLighting["localLights"];
    aoTemporal?: boolean;
    taaCameraOnly?: boolean;
    aoMode?: "off" | "ssao" | "gtao";
    shadowCascades?: "two" | "three" | "four" | { focus: { center: [number, number, number]; radius: number } };
    shadowFilter?: "pcf" | "rotated20" | "pcss";
    furBlur?: "off" | "directional" | "twoPass";
    starBlur?: "auto" | "off" | "preview" | "chromatic";
    starBlurRounds?: 2 | 3;
    starAngleDegrees?: number;
    softFocusWeight?: number;
    glareDepth?: number;
    glareOcclusion?: number;
  };
  setMsaaSamples(samples: 1 | 4): Promise<void>;
}

declare global {
  interface HTMLElementTagNameMap {
    "icexiv-viewport": IcexivViewport;
  }
}
