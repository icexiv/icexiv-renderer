//! Entity commands for the Web viewport. Runtime state stays on the native Scene.
use super::SceneViewportEngine;
use super::assembly::{ActionMeta, ViewportScene};
use super::resource::GroupResource;
use crate::assets::{AssetId, AsyncResource, VfxBinderMatrix, VfxBinderTargetSnapshot};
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
    GraphResidents,
    GraphResidentEnabled {
        entity: String,
        enabled: bool,
    },
    GraphResidentReplay {
        entity: Option<String>,
    },
    GraphEnabled {
        entity: String,
        enabled: bool,
    },
    GraphReparent {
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
    #[serde(rename = "action-target")]
    ActionTarget {
        entity: String,
        binding: Binding,
    },
    #[serde(rename = "action-elements")]
    ActionElements {
        entity: String,
        selector: BindTarget,
        elements: Vec<Element>,
    },
    #[serde(rename = "directional-goal")]
    DirectionalGoal {
        entity: String,
        frame: DirectionalGoalFrame,
    },
    #[serde(rename = "action-controller")]
    Controller {
        entity: String,
        input: crate::scene::timeline::ControllerInput,
    },
    #[serde(rename = "controller-status")]
    ControllerStatus {
        entity: String,
        occurrence: usize,
    },
    #[serde(rename = "end-action-commands")]
    EndCommands {
        entity: String,
    },
    #[serde(rename = "action-trigger")]
    Trigger {
        entity: String,
        occurrence: usize,
        scheduler: i32,
        trigger: i32,
    },
    #[serde(rename = "action-fade")]
    Fade {
        entity: String,
        occurrence: usize,
        scheduler: i32,
        frames: i32,
        mode: u32,
        keep: bool,
    },
    #[serde(rename = "random-state")]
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
    SetActorPartialPose {
        entity: String,
        path: String,
        locals: Vec<f32>,
    },
    SetActorPartialClip {
        entity: String,
        path: String,
        pap: String,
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
    SetRenderSetting {
        setting: String,
        value: RenderSettingValue,
    },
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
    loop_range: Option<[f64; 2]>,
    camera: Option<ActionCamera>,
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

    fn release_prop_assets(&mut self, assets: Vec<(AssetId, Option<AssetId>)>) {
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

    fn stop_entity_action(&mut self, owner: InstanceId) {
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
    }
}

impl SceneViewportEngine {
    pub(super) async fn run_command(
        &mut self,
        command: Command,
        read: Option<Function>,
        sample: Option<Function>,
    ) -> Result<Value> {
        let world = &mut self.world;
        match command {
            Command::Rig { entity } => return world.rig(&entity),
            Command::GraphResidents => return Ok(world.residents()),
            Command::GraphResidentEnabled { entity, enabled } => {
                world
                    .scene
                    .set_resident_enabled(world.id(&entity)?, enabled)?;
            }
            Command::GraphResidentReplay { entity } => {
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
            Command::GraphEnabled { entity, enabled } => {
                world.scene.set_visible(world.id(&entity)?, enabled)?
            }
            Command::GraphReparent {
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
                return Ok(
                    json!({"world":e.world_transform.to_cols_array(),"visible":e.visible,"time":e.clock,"actionTime":world.scene.action_age(id),"actionId":world.actions.get(&id).and_then(|meta|meta.id.as_ref()),"finished":world.scene.action(id).map(ActionPlayer::finished)}),
                );
            }
            Command::EntityWorld { entity, bone } => {
                let world_transform =
                    world
                        .scene
                        .entity_world(&world.assets, world.id(&entity)?, bone.as_deref())?;
                return Ok(json!(world_transform.to_cols_array()));
            }
            Command::SelectAnimation { entity, record } => {
                return world.select_animation(&entity, &record);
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
                world.stop_entity_action(id);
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
            Command::Controller { entity, input } => {
                self.player_mut(&entity)?.set_controller_input(input)?
            }
            Command::ControllerStatus { entity, occurrence } => {
                return Ok(json!(
                    self.player_mut(&entity)?.controller_status(occurrence)
                ));
            }
            Command::EndCommands { entity } => self.player_mut(&entity)?.end_commands(),
            Command::Trigger {
                entity,
                occurrence,
                scheduler,
                trigger,
            } => {
                return Ok(json!(
                    self.player_mut(&entity)?
                        .trigger(occurrence, scheduler, trigger)?
                ));
            }
            Command::Fade {
                entity,
                occurrence,
                scheduler,
                frames,
                mode,
                keep,
            } => {
                return Ok(json!(
                    self.player_mut(&entity)?
                        .fade(occurrence, scheduler, frames, mode, keep)?
                ));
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
                pap,
                name,
                looping,
            } => {
                let resource = GroupResource::new(
                    &entity,
                    read.as_ref().context("partial PAP requires a reader")?,
                );
                let pap = resource.read(&pap).await?;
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
                world.scene.set_environment(environment);
            }
            Command::SetRenderSetting { setting, value } => {
                self.renderer.set_setting(&setting, value)?
            }
        }
        Ok(Value::Null)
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
                    .add_weapon(&mut self.world.assets, spec, model)?;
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

        self.world.stop_entity_action(owner);
        for (name, id) in staged {
            self.world.scene.name_entity(id, name)?;
        }
        self.world.scene.play_action(owner, player, draws)?;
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
            },
        );
        Ok(())
    }
}
