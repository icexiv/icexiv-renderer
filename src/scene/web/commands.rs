//! Entity commands for the Web viewport. Runtime state stays on the native Scene.
use super::SceneViewportEngine;
use super::assembly::{ActionMeta, ViewportScene};
use super::resource::GroupResource;
use crate::assets::{AssetId, VfxBinderMatrix, VfxBinderTargetSnapshot};
use crate::render::{Camera, RenderFrame, RenderSettingValue};
use crate::scene::prop::PropAssets;
use crate::scene::timeline::{
    ActionPlayer, BindTarget, Binding, DirectionalGoalFrame, Element, Event, Preview,
};
use crate::scene::{EntitySpec, InstanceId, SceneEnvironment, SceneError};
use anyhow::{Context, Result, ensure};
use glam::Mat4;
use js_sys::{Float32Array, Function};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use wasm_bindgen::{JsCast, JsValue};

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(super) enum Command {
    Rig {
        entity: String,
    },
    SetResidentEnabled {
        entity: String,
        enabled: bool,
    },
    ReplayResident {
        entity: Option<String>,
    },
    SetEntityVisible {
        entity: String,
        enabled: bool,
    },
    SetVisor {
        entity: String,
        enabled: bool,
        #[serde(default)]
        immediate: bool,
    },
    SetAttributeVisible {
        entity: String,
        attribute: String,
        visible: bool,
    },
    SetActorClip {
        entity: String,
        pap: String,
        #[serde(default)]
        pose_sklb: Option<String>,
        #[serde(default)]
        record: Option<crate::scene::protocol::RecordSelector>,
        #[serde(default)]
        intro: Option<crate::scene::protocol::ActorClipSource>,
        #[serde(default)]
        generation: Option<u64>,
    },
    SetEquipmentStain {
        entity: String,
        #[serde(default)]
        slot: Option<u32>,
        stain_ids: [u8; 2],
    },
    SetActorEquipmentSlot {
        entity: String,
        slot: u32,
        #[serde(default)]
        piece: Option<crate::scene::protocol::EquipmentPieceSpec>,
    },
    SetTerrainPlateEdges {
        entity: String,
        edges: crate::assets::model::TerrainPlateEdges,
    },
    Reparent {
        entity: String,
        parent: Option<String>,
        anchor: Option<String>,
        offset: Option<[f32; 16]>,
        #[serde(default)]
        rigid: bool,
    },
    EntityState {
        entity: String,
    },
    EntityWorld {
        entity: String,
        bone: Option<String>,
    },
    SelectAnimation {
        entity: String,
        record: String,
        #[serde(default)]
        intro_record: Option<String>,
    },
    SeekMotion {
        seconds: f64,
    },
    PlayAction(Box<PlayAction>),
    StopEntityAction {
        entity: String,
    },
    SeekAction {
        entity: String,
        seconds: f64,
    },
    SetActionOccurrenceEnabled {
        entity: String,
        occurrence: usize,
        enabled: bool,
    },
    ActionTarget {
        entity: String,
        binding: Binding,
    },
    ActionElements {
        entity: String,
        selector: BindTarget,
        elements: Vec<Element>,
    },
    DirectionalGoal {
        entity: String,
        frame: DirectionalGoalFrame,
    },
    ActionController {
        entity: String,
        input: crate::scene::timeline::ControllerInput,
    },
    ControllerStatus {
        entity: String,
        occurrence: usize,
    },
    EndActionCommands {
        entity: String,
    },
    RandomState,
    Reset {
        seed: Option<[u32; 4]>,
    },
    ActorPartialRigs {
        entity: String,
    },
    ActorPartialSkeleton {
        entity: String,
        path: String,
    },
    ActorClothState {
        entity: String,
    },
    SetActorCloth {
        entity: String,
        wind: Option<[f32; 3]>,
    },
    SetActorPartialPose {
        entity: String,
        path: String,
        locals: Vec<f32>,
    },
    SetActorPartialClip {
        entity: String,
        path: String,
        name: String,
        looping: bool,
    },
    ClearActorPartial {
        entity: String,
        path: String,
    },
    SceneEnvironment {
        environment: SceneEnvironment,
    },
    ResetTemporalHistory,
    SetDepthOfField { lens: crate::render::DepthOfField },
    SetColorLut { side: u32, rgb: Option<Vec<[u8; 3]>> },
    SetRenderSetting {
        setting: String,
        value: RenderSettingValue,
    },
    SetAssetCacheBudget {
        bytes: u64,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ActionTimingOverride {
    pub(super) loop_range: Option<[f64; 2]>,
    pub(super) action_end: Option<f64>,
    #[serde(default)]
    pub(super) authored_windows: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PlayAction {
    pub(super) entity: String,
    action_id: Option<String>,
    events: Vec<Event>,
    preview: Preview,
    #[serde(default)]
    endpoints: Vec<Endpoint>,
    #[serde(default)]
    props: Vec<Prop>,
    #[serde(default)]
    face_clips: Vec<crate::scene::actor::face::FaceClip>,
    loop_range: Option<[f64; 2]>,
    camera: Option<ActionCamera>,
}

impl PlayAction {
    pub(super) fn apply_timing(&mut self, timing: ActionTimingOverride) {
        if timing.authored_windows {
            return;
        }
        if let Some([start, end]) = timing.loop_range
            && start.is_finite()
            && end.is_finite()
            && start >= 0.
            && end > start
        {
            self.loop_range = Some([start, end]);
            self.preview.loop_range = Some([start, end]);
            let resolved_end = if start == 0. {
                Some(end)
            } else {
                timing.action_end.filter(|v| v.is_finite() && *v > 0.)
            };
            if let Some(resolved_end) = resolved_end {
                self.preview.action_end = Some(
                    self.preview
                        .action_end
                        .map_or(resolved_end, |prev| prev.max(resolved_end)),
                );
            }
        }
    }
}

#[derive(Deserialize)]
struct ActionCamera {
    w: u32,
    h: u32,
    yaw: f32,
    pitch: f32,
    distance: f32,
    #[serde(default)]
    roll: f32,
    #[serde(default)]
    pan: [f32; 2],
}

#[derive(Deserialize)]
struct Endpoint {
    entity: String,
    target: BindTarget,
    anchor: Option<String>,
}

#[derive(Deserialize)]
struct Prop {
    link: PropLink,
    main: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PropLink {
    id: String,
    parent: String,
    anchor: String,
    transform: Option<[f32; 16]>,
    summon_id: Option<u8>,
    window: [f64; 2],
}

impl ViewportScene {
    fn action_prop_assets(
        &self,
        props: impl Iterator<Item = InstanceId>,
    ) -> Vec<(AssetId, Option<AssetId>)> {
        props
            .filter_map(|id| self.scene.entity(id))
            .map(|e| (e.model, e.skeleton))
            .collect()
    }

    pub(super) fn release_prop_assets(&mut self, assets: Vec<(AssetId, Option<AssetId>)>) {
        for (model, skeleton) in assets {
            if !self.scene.entities().iter().any(|e| e.model == model) {
                self.assets.remove_model(model);
            }
            if let Some(rig) = skeleton
                && !self
                    .scene
                    .entities()
                    .iter()
                    .any(|e| e.skeleton == Some(rig))
            {
                self.assets.remove_skeleton(rig);
            }
        }
    }

    fn discard_entity_action(&mut self, owner: InstanceId) {
        let props = self
            .scene
            .entities()
            .iter()
            .filter(|e| {
                e.parent == Some(owner)
                    && e.name
                        .as_deref()
                        .is_some_and(|name| name.starts_with("@timeline/"))
            })
            .map(|e| e.id);
        let removed = self.action_prop_assets(props);
        self.scene.stop_action(owner);
        self.release_prop_assets(removed);
        self.actions.remove(&owner);
        self.stopping_actions.remove(&owner);
    }

    fn end_entity_action(&mut self, owner: InstanceId) -> Result<()> {
        let props = self
            .scene
            .entities()
            .iter()
            .filter(|e| {
                e.parent == Some(owner)
                    && e.name
                        .as_deref()
                        .is_some_and(|name| name.starts_with("@timeline/"))
            })
            .map(|e| e.id);
        let removed = self.action_prop_assets(props);
        self.scene.end_action(owner)?;
        self.stopping_actions.insert(owner, removed);
        Ok(())
    }
}

impl SceneViewportEngine {
    pub(super) async fn run_command(
        &mut self,
        command: Command,
        read: Option<Function>,
        sample: Option<Function>,
        bytes: Option<Vec<u8>>,
    ) -> Result<Value> {
        let world = &mut self.world;
        match command {
            Command::Rig { entity } => return world.rig(&entity),
            Command::SetResidentEnabled { entity, enabled } => {
                world
                    .scene
                    .set_resident_enabled(world.id(&entity)?, enabled)?;
            }
            Command::ReplayResident { entity } => {
                let ids = match entity {
                    Some(name) => vec![world.id(&name)?],
                    None => world
                        .scene
                        .entities()
                        .iter()
                        .filter(|e| world.scene.resident_mounts(e.id).is_some())
                        .map(|e| e.id)
                        .collect(),
                };
                for id in ids {
                    world.scene.replay_resident(id)?;
                }
            }
            Command::SetEntityVisible { entity, enabled } => {
                world.scene.set_visible(world.id(&entity)?, enabled)?
            }
            Command::SetVisor { entity, enabled, immediate } => {
                let id = world.id(&entity)?;
                world.scene.set_visor(&world.assets, id, enabled, immediate)?;
            }
            Command::SetAttributeVisible {
                entity,
                attribute,
                visible,
            } => {
                let id = world.id(&entity)?;
                world
                    .scene
                    .set_attribute_visible(&world.assets, id, &attribute, visible)?;
            }
            Command::SetActorClip {
                entity,
                pap,
                pose_sklb,
                record,
                intro,
                generation,
            } => {
                let read = read.context("setActorClip requires a resource reader")?;
                return world
                    .set_actor_clip(
                        &entity,
                        &pap,
                        pose_sklb.as_deref(),
                        record,
                        intro,
                        generation,
                        &read,
                    )
                    .await;
            }
            Command::SetEquipmentStain {
                entity,
                slot,
                stain_ids,
            } => {
                let id = self.world.id(&entity)?;
                let staining = self.ensure_staining_templates(read.as_ref()).await?;
                let updated = self.world.scene.set_equipment_stain(
                    &mut self.world.assets,
                    id,
                    slot,
                    stain_ids,
                    &staining,
                )?;
                if let Some(slot_cat) = slot
                    && let Some(wardrobe) = self.world.actor_wardrobes.get_mut(&id)
                {
                    wardrobe.update_slot_stain(slot_cat, stain_ids, &staining);
                }
                return Ok(json!({
                    "updated": updated,
                    "entity": entity,
                    "slot": slot,
                    "stainIds": stain_ids,
                }));
            }
            Command::SetActorEquipmentSlot {
                entity,
                slot,
                piece,
            } => {
                let read = read.context("setActorEquipmentSlot requires a resource reader")?;
                if let Some(staining) = self.staining_templates.as_ref()
                    && let Ok(id) = self.world.id(&entity)
                    && let Some(wardrobe) = self.world.actor_wardrobes.get_mut(&id)
                {
                    wardrobe.seed_staining_templates(staining.clone());
                }
                let result = self
                    .world
                    .set_actor_equipment_slot(&entity, slot, piece, &read)
                    .await?;
                if self.staining_templates.is_none()
                    && let Some(staining) = self.world.cached_staining_templates()
                {
                    self.staining_templates = Some(staining.clone());
                }
                return Ok(result);
            }
            Command::SetTerrainPlateEdges { entity, edges } => {
                let id = world.id(&entity)?;
                world.scene.entity_mut(id).unwrap().terrain_plate_edges = edges;
            }
            Command::Reparent {
                entity,
                parent,
                anchor,
                offset,
                rigid,
            } => {
                let id = world.id(&entity)?;
                let parent = parent.as_deref().map(|name| world.id(name)).transpose()?;
                world.scene.reparent(
                    &world.assets,
                    id,
                    parent,
                    anchor.as_deref(),
                    offset.as_ref().map(Mat4::from_cols_array),
                    rigid,
                )?;
            }
            Command::EntityState { entity } => {
                let id = world.id(&entity)?;
                let e = world.scene.entity(id).unwrap();
                let mut animations = Vec::new();
                let mut layout = Vec::new();
                let active = world.scene.action(id).zip(world.scene.action_age(id));
                let facing = active.and_then(|(action, age)| action.facing_progress(age));
                if let Some((action, age)) = active {
                    action.visit_layout_cues(age, |cue| layout.push(cue));
                    action.visit_weapon_animations(age, |event| animations.push(event));
                }
                return Ok(
                    json!({"weaponAnimations":animations,"facingProgress":facing,"layoutCommands":layout,"world":e.world_transform.to_cols_array(),"visible":e.visible,"time":e.clock,"actionTime":world.scene.action_age(id),"actionId":world.actions.get(&id).and_then(|meta|meta.id.as_ref()),"finished":world.scene.action_finished(id)}),
                );
            }
            Command::EntityWorld { entity, bone } => {
                let world_transform =
                    world
                        .scene
                        .entity_world(&world.assets, world.id(&entity)?, bone.as_deref())?;
                return Ok(json!(world_transform.to_cols_array()));
            }
            Command::SelectAnimation {
                entity,
                record,
                intro_record,
            } => {
                return world.select_animation(&entity, &record, intro_record.as_deref());
            }
            Command::SeekMotion { seconds } => world.scene.seek_motion(&world.assets, seconds)?,
            Command::PlayAction(action) => {
                self.play_action(
                    *action,
                    &read.context("playAction requires a resource reader")?,
                    sample,
                )
                .await?
            }
            Command::StopEntityAction { entity } => {
                let id = world.id(&entity)?;
                world.end_entity_action(id)?;
            }
            Command::SeekAction { entity, seconds } => {
                world
                    .scene
                    .seek_action(&world.assets, world.id(&entity)?, seconds)?
            }
            Command::SetActionOccurrenceEnabled {
                entity,
                occurrence,
                enabled,
            } => {
                let player = self.player_mut(&entity)?;
                ensure!(
                    occurrence < player.events.len(),
                    "unknown action occurrence {occurrence}"
                );
                player.set_occurrence_enabled(occurrence, enabled);
            }
            Command::ActionTarget { entity, binding } => {
                self.player_mut(&entity)?.set_target_binding(binding)?
            }
            Command::ActionElements {
                entity,
                selector,
                elements,
            } => {
                let elements = elements
                    .into_iter()
                    .map(|e| VfxBinderTargetSnapshot {
                        id: e.id,
                        matrix: VfxBinderMatrix {
                            basis: e.basis,
                            position: e.position,
                        },
                    })
                    .collect();
                self.player_mut(&entity)?
                    .set_caster_elements(selector, elements)?;
            }
            Command::DirectionalGoal { entity, frame } => {
                self.player_mut(&entity)?.set_directional_goal(frame)?
            }
            Command::ActionController { entity, input } => {
                self.player_mut(&entity)?.set_controller_input(input)?
            }
            Command::ControllerStatus { entity, occurrence } => {
                return Ok(json!(
                    self.player_mut(&entity)?.controller_status(occurrence)
                ));
            }
            Command::EndActionCommands { entity } => {
                world.end_entity_action(world.id(&entity)?)?;
            }
            Command::Reset { seed } => match seed {
                Some(words) => world.scene.replay_with_random_seed(words),
                None => world.scene.reset(),
            },
            Command::RandomState => return Ok(json!(world.scene.random_state())),
            Command::ActorPartialRigs { entity } => {
                let e = world.scene.entity(world.id(&entity)?).unwrap();
                return Ok(json!(
                    e.actor_partial_rigs()
                        .map(|(path, _)| path)
                        .collect::<Vec<_>>()
                ));
            }
            Command::ActorPartialSkeleton { entity, path } => {
                let e = world.scene.entity(world.id(&entity)?).unwrap();
                let (_, rig) = e
                    .actor_partial_rigs()
                    .find(|(name, _)| *name == path)
                    .context("unknown actor partial rig")?;
                return Ok(
                    json!({"names":rig.bone_names, "rest":super::assembly::rest_locals(rig)}),
                );
            }
            Command::ActorClothState { entity } => {
                let id = world.id(&entity)?;
                let e = world.scene.entity(id).unwrap();
                let nodes = e.cloth_nodes().map(|(bone, p, radius, angle)| {
                    json!({"bone":bone, "position":p.to_array(), "localRadius":radius, "angle":angle})
                }).collect::<Vec<_>>();
                let capsules = world.scene.actor_capsules().filter(|(owner, _)| *owner == id)
                    .map(|(_, c)| json!({"start":c.start.to_array(), "end":c.end.to_array(), "radius":c.radius}))
                    .collect::<Vec<_>>();
                return Ok(json!({"nodes":nodes, "capsules":capsules, "contacts":e.cloth_contacts()}));
            }
            Command::SetActorCloth { entity, wind } => {
                world.scene.set_actor_cloth(world.id(&entity)?, wind.map(glam::Vec3::from_array))?;
            }
            Command::SetActorPartialPose {
                entity,
                path,
                locals,
            } => {
                world
                    .scene
                    .set_actor_partial_locals(world.id(&entity)?, &path, &locals)?;
            }
            Command::SetActorPartialClip {
                entity,
                path,
                name,
                looping,
            } => {
                let pap = bytes.context("setActorPartialClip requires PAP bytes")?;
                return Ok(json!(world.scene.set_actor_partial_clip(
                    world.id(&entity)?,
                    &path,
                    &pap,
                    &name,
                    looping
                )?));
            }
            Command::ClearActorPartial { entity, path } => {
                world.scene.clear_actor_partial(world.id(&entity)?, &path)?
            }
            Command::SceneEnvironment { environment } => {
                self.frame.scene_options(&environment)?;
                if let Some(reader) = read {
                    world.scene.set_environment_async(environment, &GroupResource::new("", &reader)).await;
                } else {
                    world.scene.set_environment(environment);
                }
            }
            Command::SetDepthOfField { lens } => self.renderer.set_depth_of_field(lens)?,
            Command::ResetTemporalHistory => self.renderer.reset_temporal_history(),
            Command::SetColorLut { side, rgb } => {
                let lut = rgb.map(|rgb| crate::render::model::ColorLut::new(side, rgb)).transpose()?;
                self.renderer.set_color_lut(lut);
            }
            Command::SetRenderSetting { setting, value } => {
                self.renderer.set_setting(&setting, value)?
            }
            Command::SetAssetCacheBudget { bytes } => {
                self.renderer.set_asset_cache_budget_bytes(bytes)?;
            }
        }
        Ok(Value::Null)
    }

    async fn ensure_staining_templates(
        &mut self,
        read: Option<&Function>,
    ) -> Result<crate::assets::StainingTemplates> {
        if let Some(cached) = self.staining_templates.as_ref() {
            return Ok(cached.clone());
        }
        if let Some(cached) = self.world.cached_staining_templates() {
            let cloned = cached.clone();
            self.staining_templates = Some(cloned.clone());
            return Ok(cloned);
        }
        let read = read.context("setEquipmentStain requires a resource reader on first call")?;
        let source = GroupResource::new("staining", read);
        let loaded = crate::assets::load_staining_templates_all_async(&source).await;
        source.confirm().await?;
        self.staining_templates = Some(loaded.clone());
        Ok(loaded)
    }

    fn player_mut(&mut self, entity: &str) -> Result<&mut ActionPlayer> {
        let id = self.world.id(entity)?;
        self.world
            .scene
            .action_mut(id)
            .with_context(|| format!("entity {entity} has no action"))
    }

    pub(super) async fn play_action(
        &mut self,
        action: PlayAction,
        read: &Function,
        sample: Option<Function>,
    ) -> Result<()> {
        let PlayAction {
            entity,
            action_id,
            events,
            face_clips,
            mut preview,
            endpoints,
            props,
            loop_range,
            camera,
        } = action;
        let owner = self.world.id(&entity)?;
        let end = preview.action_end;
        let loop_range = loop_range.or(preview.loop_range);
        preview.loop_range = loop_range;
        let resource = GroupResource::new(&entity, read);
        let face_layer = crate::scene::actor::face::FaceLayer::load(
            self.world.scene.entity(owner).unwrap(), face_clips, &preview, &resource,
        ).await?;
        let (player, draws) = ActionPlayer::load_async(events, preview, &resource).await?;

        let existing_props: HashSet<_> = self
            .world
            .scene
            .entities()
            .iter()
            .filter(|e| {
                e.parent == Some(owner)
                    && e.name
                        .as_deref()
                        .is_some_and(|n| n.starts_with("@timeline/"))
            })
            .map(|e| e.id)
            .collect();
        let mut names = HashSet::new();
        let mut loaded = Vec::with_capacity(props.len());
        ensure!(props.len() <= 1024, "prop count exceeds the action limit");
        for prop in props {
            let link = prop.link;
            ensure!(
                link.parent == entity && link.id.starts_with("@timeline/"),
                "invalid action prop {}",
                link.id
            );
            ensure!(
                names.insert(link.id.clone()),
                "duplicate action prop {}",
                link.id
            );
            if let Some(e) = self.world.scene.entity_by_name(&link.id) {
                ensure!(
                    existing_props.contains(&e.id),
                    "prop conflicts with existing entity {}",
                    link.id
                );
            }
            self.world
                .scene
                .entity_world(&self.world.assets, owner, Some(&link.anchor))?;
            let spec = EntitySpec {
                parent: Some(owner),
                anchor_bone: Some(link.anchor),
                window: Some(link.window),
                summon_id: link.summon_id,
                transform: link
                    .transform
                    .as_ref()
                    .map(Mat4::from_cols_array)
                    .unwrap_or(Mat4::IDENTITY),
                ..Default::default()
            };
            self.world.scene.validate_entity_spec(&spec)?;
            let model = PropAssets::load_async(
                &resource,
                prop.main.parse().context("invalid ModelMain")?,
                true,
            )
            .await?;
            loaded.push((link.id, spec, model));
        }

        resource.confirm().await?;

        // Props stay anonymous until every binding and GPU camera input has been verified.
        // The old action, its named props and its motion callback remain live during staging.
        let mut staged = Vec::<(String, InstanceId)>::new();
        let prepare = (|| {
            for (name, spec, model) in loaded {
                let id = self
                    .world
                    .scene
                    .spawn(&mut self.world.assets, spec, model)?;
                staged.push((name, id));
            }
            let props: HashMap<_, _> = staged
                .iter()
                .map(|(name, id)| (name.as_str(), *id))
                .collect();
            let mut bindings = Vec::with_capacity(endpoints.len());
            for endpoint in endpoints {
                ensure!(
                    player.has_binding(endpoint.target),
                    "unknown action endpoint {:?}",
                    endpoint.target
                );
                let host = match props.get(endpoint.entity.as_str()) {
                    Some(&id) => id,
                    None => self.world.id(&endpoint.entity)?,
                };
                ensure!(
                    !existing_props.contains(&host),
                    "target prop {} is removed by this action",
                    endpoint.entity
                );
                self.world.scene.entity_world(
                    &self.world.assets,
                    host,
                    endpoint.anchor.as_deref(),
                )?;
                bindings.push((endpoint.target, host, endpoint.anchor));
            }
            let frame = camera
                .map(|c| RenderFrame {
                    viewport: [c.w, c.h],
                    camera: Camera {
                        yaw: c.yaw,
                        pitch: c.pitch,
                        zoom: c.distance,
                        roll: c.roll,
                        pan: c.pan,
                    },
                    ..self.frame
                })
                .unwrap_or(self.frame);
            let view = self
                .renderer
                .camera_view(&self.world.scene, &self.world.assets, frame)?;
            self.world.scene.set_camera_view(view)?;
            Ok::<_, anyhow::Error>((bindings, frame))
        })();
        let (bindings, frame) = match prepare {
            Ok(result) => result,
            Err(error) => {
                let assets = self
                    .world
                    .action_prop_assets(staged.iter().map(|(_, id)| *id));
                for (_, id) in staged {
                    self.world.scene.remove_entity(id)?;
                }
                self.world.release_prop_assets(assets);
                return Err(error);
            }
        };

        self.world.discard_entity_action(owner);
        for (name, id) in staged {
            self.world.scene.name_entity(id, name)?;
        }
        let persistent_loop = player.has_persistent_loop();
        self.world.scene.play_action(owner, player, draws)?;
        self.world.scene.set_action_face_layer(owner, face_layer)?;
        for (target, host, anchor) in bindings {
            self.world
                .scene
                .bind_action_endpoint(owner, target, host, anchor)?;
        }
        if let Some(sample) = sample {
            self.world
                .scene
                .set_action_pose_sampler(owner, move |time| {
                    let failure = |reason| SceneError::Action {
                        entity: owner.0,
                        reason,
                    };
                    sample
                        .call1(&JsValue::UNDEFINED, &JsValue::from_f64(time))
                        .map_err(|e| failure(format!("C010 sampler failed: {e:?}")))?
                        .dyn_into::<Float32Array>()
                        .map(|v| v.to_vec())
                        .map_err(|_| failure("C010 sampler must return a Float32Array".to_owned()))
                })?;
        }
        self.frame = frame;
        self.world.actions.insert(
            owner,
            ActionMeta {
                id: action_id,
                loop_range,
                end,
                persistent_loop,
            },
        );
        Ok(())
    }
}
