export type ResourceReader = (path: string, sha256: string) => Uint8Array | Promise<Uint8Array>;
export type Files = Record<string, string>;
/** Column-major 4×4. */
export type Matrix = Float32Array | number[];
export type XYZ = [number, number, number];
export type Basis = [XYZ, XYZ, XYZ];
export interface StandaloneAnimation { pap: string; record: string }
export interface StandalonePlayback { record: string; clips: { name: string; duration: number }[] }
export interface EquipmentPiece { itemId?: number; modelMain: string; modelSub?: string; equipSlotCategory: number; stainIds?: [number, number] }
export interface ActorManifest { customize: number[]; equipment: EquipmentPiece[]; sklb: string; pap: string; record: number; files: Files }
export interface Target { origin: number; kind: number; id: number }
export interface ElementFrame { id: number; position: XYZ; basis: Basis }
export interface Binding { target: Target; position: XYZ; logical_position?: XYZ; quaternion?: [number, number, number, number]; scale?: XYZ; elements?: ElementFrame[] }
export type DirectionalGoal = { occurrence: number; binder: number; ordinal: number } &
  ({ basis: Basis; position: XYZ; missing?: never } | { missing: true; basis?: never; position?: never });
export interface ControllerInput {
  occurrence: number; allocation_available?: boolean; eligible?: boolean | null;
  context_code?: number; state_32?: boolean; manager_ready?: boolean;
}
export interface ActionPreview {
  controllers?: ControllerInput[];
  units_per_second: number;
  bindings: Binding[];
  enabled_tracks?: [string, number][];
  /** Resolved integer TMTR variable words; nonempty enabled_tracks overrides this evaluator. */
  condition_inputs?: {variables?: Record<string, number>; actors?: Record<string, Record<string, Record<string, number>>>};
  crossfade_clips?: boolean;
  command_frames?: {occurrence: number; position: XYZ; basis: Basis; scale: XYZ}[];
  directional_goals?: DirectionalGoal[];
  ground_triangles?: [XYZ, XYZ, XYZ][];
  /** Pre-initialization slot bytes, keyed by C012 occurrence, Ptcl index, and staged instance ID. */
  simple_slot_captures?: Record<number, Record<number, Record<string, number[]>>>;
}
export interface Link {
  tmb: string; actor: number; track: number; command: number;
  actor_start: number; track_start: number; start: number; duration: number; ability_delay: number;
  conditions: [number,number,number][] | null;
}
export interface EffectCommand {
  chain: Link[]; avfx: string; targets: [Target, Target]; scale: XYZ; position: XYZ;
  rotation_radians: XYZ; color: [number, number, number, number]; visibility: number;
}
export interface ActionCommands {effects: EffectCommand[]; clips: {name: string; chain: Link[]}[]}
export interface ActionBundle extends ActionCommands {
  action: number; timeline: number; entry: string; files: Files; sklb: string | null;
  paps: Record<string,string>; unresolvedClips: string[];
}

export interface WeaponPart {
  kind: "weapon"; id: string; label?: string;
  main: string; model: string; resident: boolean;
}
export type SceneActor = Omit<ActorManifest, "files"|"pap"|"record"> & {pap?:string;poseSklb?:string;record?:string|number;
  appearance?: {kind:"hair";feature:number;color?:number;highlight?:number}
    | {kind:"facePaint";feature:number;color:number;flip:boolean}};
export interface MeshPart {
  kind:"mesh"; id:string; label?:string; model:string; materials?:Record<string,string>; variant?:number;sklb?:string;
  animation?:{sklb:string;pap:string;record:string|number};
}
export type ObjectSpec =
  | ({kind:"equipment"; raceId?:number} & EquipmentPiece)
  | {kind:"weapon";modelMain:string;modelSub?:string;stainIds?:[number,number];itemId?:number}
  | {kind:"chara";modelId:number;baseId:number;variantId?:number;charaKind?:string;isDemihuman?:boolean}
  | {kind:"furniture";modelKey:number;furnitureKind?:"indoor"|"outdoor"}
  | {kind:"chocobo";headId?:number;bodyId?:number;feetId?:number;headVariant?:number;bodyVariant?:number;feetVariant?:number};
export interface ObjectPart {
  kind:"object"; id:string; label?:string; model:string; spec:ObjectSpec; animation?:StandaloneAnimation;
}
export interface SceneAction {
  id: string; label?: string; target?:string;
  endpoints?:{entity:string;anchor?:string;target:{origin:number;kind:number;id:number}}[];
  program: Omit<ActionBundle, "files"|"action"|"timeline"> & {
    action?:number|null; timeline?:number|null;
    papSkeletons?:Record<string,string>;
    props?: {modelMain:string; bone?:string; summonId?:number; atchState?:number;
      attachment?:{anchor:string;offset?:Matrix}; attachmentBySkeleton?:Record<string,{anchor:string;offset?:Matrix}>;chain:ActionBundle["clips"][number]["chain"]}[];
  };
  preview: ActionPreview;
}
export interface SceneSelection {part?:string; variants?:Record<string,string>; action?:string|null;entityActions?:Record<string,string|null>}
/** Parts are mutually exclusive representations. A primary weapon coexists with
 * an actor via a bone attachment. Action IDs select programs, not PAP records. */
export interface LegacyPreviewScene {
  territory?:number;
  parts?: (WeaponPart|MeshPart|ObjectPart)[];
  actor?: SceneActor;
  attachment?: {bone:string; grip?:Matrix};
  actions?: SceneAction[];
  props?: {id:string;model:string;main:string;bone:string;grip?:Matrix}[];
  initial?: SceneSelection;
}
export type EntityAsset =
  | (SceneActor & {kind:"actor"})
  | Omit<WeaponPart,"id"|"label"> | Omit<MeshPart,"id"|"label"> | Omit<ObjectPart,"id"|"label">
  | {kind:"prop"; model:string; main:string}
  | {kind:"equipment";piece:EquipmentPiece;model?:string;raceId?:number};
export interface EntityMotion {clip?:{pap:string;record:string;sklb?:string};time?:number;paused?:boolean;clock?:"scene"|"parent";followRecords?:Record<string,string>;fallbackRecord?:string}
export type SceneEntity = {id:string;transform?:Matrix;motion?:EntityMotion} & (
  {asset:EntityAsset;variants?:never} |
  {variants:{id:string;label?:string;asset:EntityAsset}[];asset?:never});
export type SceneAttachment = {parent:string;child:string} & (
  {kind?:"bone";anchor:string;offset?:Matrix;inheritBoneScale?:boolean} | {kind:"origin";anchor?:never;offset?:Matrix} | {kind:"wear";anchor?:never;offset?:never});
export interface PreviewScene {
  /** TerritoryType row supplying world-space collision to this scene. */
  territory?:number;
  entities:SceneEntity[];
  attachments?:SceneAttachment[];
  actions?:SceneAction[];
  initial?:SceneSelection;
}
export function entityScene(input:LegacyPreviewScene|PreviewScene):PreviewScene;
export function heldAttachment(actor:{weaponBindings?:{ranges:[number,string][];drawn:Record<string,{anchor:string;offset:Matrix}>}},main:string,legacy?:{anchor?:string;bone?:string;offset?:Matrix;grip?:Matrix}):{anchor:string;offset?:Matrix};
export interface RidingRecipe {entity?:string;anchor:string;offset?:Matrix;motion:EntityMotion;seats?:{index:number;anchor:string;offset:Matrix;riders:Record<string,{scale:number;motion:EntityMotion}>}[]}
export function mountedScene(scene:PreviewScene,recipe:RidingRecipe,occupants:{id:string;seat:number;key:string;actor:SceneActor}[]):PreviewScene;
export interface SceneSource {
  identityFor?(root:string):unknown;
  read(path:string, options:{root:string; signal:AbortSignal}): Promise<Uint8Array> | Uint8Array;
}
export interface ResidentControl { entity: string; count: number; enabled: boolean }
export interface CameraState { yaw: number; pitch: number; roll: number; zoom: number; pan: [number, number] }
export type BackgroundMode = "studio" | "solid" | "transparent";
export interface SceneBackground { mode: BackgroundMode; color: string }
export interface SceneLighting { yaw: number; key: number; ambient: number }
export interface SceneEnvironment { background: SceneBackground; lighting: SceneLighting }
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
  parts:{id:string;label:string}[]; actions:{id:string;label:string}[];
  variants:Record<string,{id:string;label:string}[]>;animations:Record<string,StandalonePlayback>;transport?:string;
  entityActions:Record<string,string>;actionEntity?:string;
  selected:SceneSelection; resident:boolean; residents:ResidentControl[]; timeline:boolean; playback:StandalonePlayback|null; warnings:string[];
}
export class IcexivViewport extends HTMLElement {
  readonly sceneControls:SceneControls;
  readonly residentEnabled:boolean;
  loadScene(scene:PreviewScene|LegacyPreviewScene, options:{source:SceneSource;signal?:AbortSignal;selection?:SceneSelection}):Promise<SceneControls>;
  selectPart(id:string, options?:{signal?:AbortSignal}):Promise<SceneControls>;
  selectVariant(entity:string,id:string,options?:{signal?:AbortSignal}):Promise<SceneControls>;
  selectEntityAnimation(entity:string,record:string):Promise<void>;
  setTransportEntity(entity:string):Promise<void>;
  entityWorld(entity:string,bone?:string):Promise<Float32Array>;
  entityState(entity:string):Promise<{world:Float32Array;visible:boolean;time:number;actionTime?:number}>;
  selectEntityAction(entity:string,id:string|null,options?:{signal?:AbortSignal}):Promise<SceneControls>;
  seekEntityAction(entity:string,seconds:number):Promise<void>;
  setActionTransport(entity:string):Promise<void>;
  setAttachment(child:string,relation:({parent:string;kind?:"bone";anchor:string;offset?:Matrix;inheritBoneScale?:boolean}|{parent:string;kind:"origin";offset?:Matrix})|null,rootTransform?:Matrix):Promise<void>;
  selectAction(id:string|null, options?:{signal?:AbortSignal}):Promise<SceneControls>;
  /** Evaluated bone and attached actor origin for an object→actor link. */
  attachmentFrames():Promise<{parent:Float32Array;child:Float32Array;hand?:Float32Array;weaponRoot?:Float32Array}>;
  setEffectEnabled(enabled:boolean):Promise<void>;
  replayEffect():Promise<void>;
  setEntityResidentEnabled(entity:string, enabled:boolean):Promise<void>;
  replayEntityResident(entity?:string|null):Promise<void>;
  stepScene(ticks?:number):Promise<void>;
  readonly paused:boolean; readonly currentTime:number; readonly duration:number; readonly zoom:number;
  readonly timeline:{duration:number;loopRange:number[]|null;hasFiniteDuration:boolean;hasContinuous:boolean;roots:unknown[]}|null;
  play():void; pause():void; seek(seconds:number):void; dispose():void; frame():void;
  setZoom(zoom:number):void; getCamera():CameraState; setCamera(state:Partial<CameraState>):Promise<void>; resetCamera():Promise<void>; setCameraPreset(name:string):Promise<void>;
  getSceneEnvironment():SceneEnvironment;
  setSceneEnvironment(env:{background?:Partial<SceneBackground>;lighting?:Partial<SceneLighting>}):Promise<void>;
  resetSceneEnvironment():Promise<void>;
  getDiagnostics(options?:{timeoutMs?:number}):Promise<ViewportDiagnostics>;
  captureScreenshot(options?:{type?:string;quality?:number;background?:BackgroundMode|string}):Promise<Blob>;
  clearDiagnosticsLog():void;
  setTrackEnabled(node:unknown, enabled:boolean):Promise<void>;
  openScene():Promise<void>;
  setActorBundle(actor:ActorManifest, read:ResourceReader, overrides?:{files?:Files;customize?:number[];equipment?:EquipmentPiece[]}):Promise<void>;
  updateActorBundle(...args:Parameters<IcexivViewport["setActorBundle"]>):Promise<void>;
  addProp(id:string, main:string, bone:string, files:Files, read:ResourceReader):Promise<void>;
  setActionTarget(binding:Binding, entity?:string):Promise<void>;
  setActionElements(selector:Target, elements:ElementFrame[], entity?:string):Promise<void>;
  setDirectionalGoal(frame:DirectionalGoal, entity?:string):Promise<void>;
  playActionBundle(bundle:ActionBundle, preview:ActionPreview, read:ResourceReader):Promise<string[]|undefined>;
  setStandalone(spec:object, files:Files, read:ResourceReader, animation?:StandaloneAnimation):Promise<StandalonePlayback|null>;
  selectStandaloneAnimation(record:string):Promise<void>; seekStandaloneAnimation(seconds:number):Promise<void>; clearStandalone():Promise<void>;
}
declare global {interface HTMLElementTagNameMap {"icexiv-viewport":IcexivViewport}}
export function modelPartScene(manifest:{files:Files;parts?:object[];animation?:MeshPart["animation"];resourceGroups?:Record<string,Files>},part:{model:string;materials?:Files;effect?:object;standalonePreview?:object;scene?:PreviewScene},basic?:boolean):{scene:PreviewScene;groups:Map<string,Files>};
