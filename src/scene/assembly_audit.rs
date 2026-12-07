//! CPU-side inspection of the same model and action loaders used by the Web SDK.
use super::{
    actor::{ActorAssets, ActorRequest},
    prop::PropAssets,
    standalone::{StandaloneAnimation, StandaloneSpec},
    timeline::{ActionPlayer, Event, Preview},
};
use crate::{
    animation::PapPose,
    assets::{AsyncResource, LoadedModel, ModelSkeleton, WeaponVfxAttachments},
    render::{PreparedModelOptions, model::flatten_model_with_options_and_skeleton},
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Request {
    Object {
        spec: StandaloneSpec,
        animation: Option<StandaloneAnimation>,
    },
    Prop {
        main: String,
    },
    Actor {
        actor: ActorRequest,
        clip: Option<Clip>,
    },
    Action {
        effects: Vec<Event>,
        preview: Preview,
        props: Vec<String>,
        clips: Vec<Clip>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Clip {
    sklb: String,
    pap: String,
    record: Record,
    layer: Option<Layer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Layer {
    Face,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Record {
    Name(String),
    Index(usize),
}

impl Clip {
    async fn sample(self, source: &impl AsyncResource) -> Result<Value> {
        let sklb = source.read(&self.sklb).await?;
        let pap = source.read(&self.pap).await?;
        if let Some(Layer::Face) = self.layer {
            let Record::Name(name) = &self.record else {
                anyhow::bail!("expected facial C010 name");
            };
            let rig = crate::assets::load_skeleton_from_sklb_bytes(&sklb)?;
            let clip = super::actor::partial::PartialClip::load_face(&self.sklb, &rig, &pap, name)?;
            let first = clip.sample(&rig, 0.)?;
            let mid = clip.sample(&rig, clip.duration() * 0.5)?;
            let posed = (0..rig.bone_count())
                .filter(|&i| mid.transform(i).as_ref() != rig.rest_pose.get(i))
                .count();
            let changed = (0..rig.bone_count())
                .filter(|&i| first.transform(i) != mid.transform(i))
                .count();
            return Ok(json!({"pap":self.pap, "sklb":self.sklb, "record":name, "layer":"face",
                "frames":clip.frame_count(), "duration":clip.duration(),
                "posedBonesAtMidpoint":posed, "changedBonesAtMidpoint":changed}));
        }
        let mut pose = match self.record {
            Record::Name(name) => PapPose::named(&sklb, pap, name.as_bytes()),
            Record::Index(index) => PapPose::new(&sklb, pap, index),
        }
        .with_context(|| format!("{} with {}", self.pap, self.sklb))?;
        pose.sample(0.0)?;
        Ok(json!({"pap": self.pap, "sklb": self.sklb, "frames": pose.frame_count()}))
    }
}

fn model(data: &LoadedModel, opts: PreparedModelOptions, sk: Option<&ModelSkeleton>) -> Value {
    let geometry = flatten_model_with_options_and_skeleton(data, opts, sk);
    let mut slots: Vec<_> = geometry
        .draw_batches
        .iter()
        .map(|b| b.material_slot)
        .collect();
    slots.sort_unstable();
    slots.dedup();
    let materials: Vec<_> = slots
        .iter()
        .map(|&slot| match data.materials.get(slot) {
            Some(m) => json!({
                "slot": slot, "name": m.name, "path": m.path,
                "shader": m.shader_package_name, "fallback": m.reference_fallback,
            }),
            None => json!({"slot": slot, "path": null}),
        })
        .collect();
    json!({
        "paths": data.loaded_paths, "diagnostics": data.load_diagnostics, "materials": materials,
        "vertices": geometry.vertices.len(), "indices": geometry.indices.len(),
        "batches": geometry.draw_batches.len(), "bones": sk.map(ModelSkeleton::bone_count),
    })
}

fn effects(mounts: &WeaponVfxAttachments) -> Value {
    json!({
        "mounts": mounts.attachments.iter().map(|mount| &mount.data.avfx_path).collect::<Vec<_>>(),
        "diagnostics": mounts.diagnostics,
        "effectNotes": mounts.attachments.iter().flat_map(|mount| {
            mount.data.diagnostics.iter().map(|message| json!([mount.data.avfx_path, message]))
        }).collect::<Vec<_>>(),
    })
}

async fn audit(
    plan: Request,
    source: &impl AsyncResource,
    stage: &mut &'static str,
    steps: &mut Vec<Value>,
) -> Result<()> {
    match plan {
        Request::Object { spec, animation } => {
            *stage = "object-loader";
            let object = crate::scene::standalone::prepare_object(
                source,
                &spec,
                animation.as_ref(),
                |data, opts, sk| model(&data, opts, sk),
            )
            .await?;
            steps.push(json!({
                "stage": *stage, "models": object.instances, "resident": effects(&object.mounts),
                "animation": object.motion.as_ref().map(|m| m.playback()),
                "collision": object.collision.is_some(),
            }));
        }
        Request::Prop { main } => {
            *stage = "weapon-loader";
            let data = PropAssets::load_async(source, main.parse()?, true).await?;
            steps.push(json!({"stage": *stage, "models": [model(&data.model, data.options, data.skeleton.as_ref())],
                "resident": effects(&data.mounts)}));
            *stage = "weapon-bind-points";
            for path in data
                .model
                .loaded_paths
                .iter()
                .filter(|p| p.ends_with(".mdl"))
            {
                super::pose::mdl_points(&source.read(path).await?).with_context(|| path.clone())?;
            }
            if let Some(skeleton) = &data.skeleton {
                super::damage_circle::DamageCircleRig::load(
                    source,
                    &data.model.loaded_paths,
                    skeleton,
                )
                .await?;
            }
        }
        Request::Actor { actor, clip } => {
            *stage = "actor-loader";
            let data = ActorAssets::load_async(source, &actor.dressed()?).await?;
            steps.push(json!({"stage": *stage, "models": [model(&data.model, data.options.clone(), Some(&data.skeleton))],
                "resident": effects(data.vfx_mounts())}));
            if let Some(clip) = clip {
                *stage = "actor-pap";
                steps.push(json!({"stage": *stage, "clip": clip.sample(source).await?}));
            }
        }
        Request::Action {
            effects,
            preview,
            props,
            clips,
        } => {
            *stage = "action-pap";
            for clip in clips {
                steps.push(json!({"stage": *stage, "clip": clip.sample(source).await?}));
            }
            *stage = "action-prop";
            for main in props {
                let data = PropAssets::load_async(source, main.parse()?, true)
                    .await
                    .with_context(|| format!("action prop {main}"))?;
                steps.push(json!({"stage": *stage, "models": [model(&data.model, data.options, data.skeleton.as_ref())]}));
            }
            *stage = "action-vfx";
            let (player, draw) = ActionPlayer::load_async(effects, preview, source).await?;
            steps.push(json!({"stage": *stage, "events": player.events.len(),
                "textures": draw.textures.len(), "modelsCount": draw.models.len(),
                "diagnostics": player.diagnostics}));
        }
    }
    *stage = "cpu-batches";
    ensure!(
        !steps
            .iter()
            .filter_map(|s| s.get("models"))
            .filter_map(Value::as_array)
            .flatten()
            .any(|m| m["batches"] == 0),
        "model has no draw batches"
    );
    Ok(())
}

/// Returns completed CPU stages even when a later loader fails.
pub fn inspect_scene_assembly(request: &str, source: &impl AsyncResource) -> Value {
    let mut stage = "request";
    let mut steps = Vec::new();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let plan = serde_json::from_str(request)?;
        pollster::block_on(audit(plan, source, &mut stage, &mut steps))
    }));
    let failure = match result {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(json!({"stage": stage, "message": format!("{error:#}")})),
        Err(payload) => {
            let message = payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied())
                .unwrap_or("loader panicked");
            Some(json!({"stage": "native-panic", "message": format!("{stage}: {message}")}))
        }
    };
    json!({"steps": steps, "failure": failure})
}
