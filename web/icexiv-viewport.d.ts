import type {ActionBundle, ActionPreview, ActorManifest, EquipmentPiece, Files, Matrix, ResourceReader, StandaloneAnimation, StandalonePlayback} from "./component.js";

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
export interface SceneControls {
  parts:{id:string;label:string}[]; actions:{id:string;label:string}[];
  variants:Record<string,{id:string;label:string}[]>;animations:Record<string,StandalonePlayback>;transport?:string;
  entityActions:Record<string,string>;actionEntity?:string;
  selected:SceneSelection; resident:boolean; timeline:boolean; playback:StandalonePlayback|null; warnings:string[];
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
  stepScene(ticks?:number):Promise<void>;
  readonly paused:boolean; readonly currentTime:number; readonly duration:number; readonly zoom:number;
  readonly timeline:{duration:number;loopRange:number[]|null;roots:unknown[]}|null;
  play():void; pause():void; seek(seconds:number):void; dispose():void; frame():void;
  setZoom(zoom:number):void; resetCamera():Promise<void>; setCameraPreset(name:string):Promise<void>;
  setTrackEnabled(node:unknown, enabled:boolean):Promise<void>;
  openScene():Promise<void>;
  setActorBundle(actor:ActorManifest, read:ResourceReader, overrides?:{files?:Files;customize?:number[];equipment?:EquipmentPiece[]}):Promise<void>;
  updateActorBundle(...args:Parameters<IcexivViewport["setActorBundle"]>):Promise<void>;
  addProp(id:string, main:string, bone:string, files:Files, read:ResourceReader):Promise<void>;
  playActionBundle(bundle:ActionBundle, preview:ActionPreview, read:ResourceReader):Promise<string[]|undefined>;
  setStandalone(spec:object, files:Files, read:ResourceReader, animation?:StandaloneAnimation):Promise<StandalonePlayback|null>;
  selectStandaloneAnimation(record:string):Promise<void>; seekStandaloneAnimation(seconds:number):Promise<void>; clearStandalone():Promise<void>;
}
declare global {interface HTMLElementTagNameMap {"icexiv-viewport":IcexivViewport}}
export function modelPartScene(manifest:{files:Files;parts?:object[];animation?:MeshPart["animation"];resourceGroups?:Record<string,Files>},part:{model:string;materials?:Files;effect?:object;standalonePreview?:object;scene?:PreviewScene},basic?:boolean):{scene:PreviewScene;groups:Map<string,Files>};
