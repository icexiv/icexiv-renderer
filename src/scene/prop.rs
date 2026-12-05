//! Bone-attached 3D props (e.g. C198 emote items: teacups, brooms, books, food).
use super::{EffectPlayer, pose};
use anyhow::{Context, Result};
use crate::assets::{ModelSkeleton, SkeletonPose, WeaponModelData, WeaponVfxAttachments};
use crate::render::{ModelInstance, ModelRenderContext, PreparedModelOptions};

pub(super) fn load_weapon_geometry(
    source: &mut impl crate::assets::Resource,
    main: u64,
) -> Result<(crate::assets::LoadedModel, PreparedModelOptions)> {
    let model = crate::assets::load_weapon_model_from_resource_request(source,
        &crate::assets::WeaponModelLoadRequest {
            item_id: 0, item_name: String::new(), model_main: main, model_sub: 0, stain_ids: [0; 2],
        })?;
    let options = super::standalone::weapon_attribute_options(
        source, &model, PreparedModelOptions::default().with_component_preview_layout(false),
    )?;
    Ok((model, options))
}

pub struct PropAssets {
    pub model: WeaponModelData,
    pub options: PreparedModelOptions,
    pub skeleton: Option<ModelSkeleton>,
    pub mounts: WeaponVfxAttachments,
    pub(super) points: Vec<crate::assets::avfx::VfxBindPoint>,
    pub(super) bounds: Option<super::damage_circle::DamageCircleRig>,
}

impl PropAssets {
    pub fn load<R: crate::assets::resource::Resource>(source: &mut R, main: u64, resident: bool) -> Result<Self> {
        let (model, options) = load_weapon_geometry(source, main)?;
        let sk_path = crate::assets::weapon_skeleton_path(model.model_main.model_id);
        let skeleton = match source.read(&sk_path) {
            Ok(bytes) => Some(crate::assets::load_skeleton_from_sklb_bytes(&bytes)?),
            Err(crate::assets::resource::Error::FileNotFound { .. }) => None,
            Err(e) => return Err(e.into()),
        };
        let mut mounts = if resident {
            crate::assets::load_weapon_vfx_attachments_from_resource(source, &model)?.unwrap_or_default()
        } else { WeaponVfxAttachments::default() };
        mounts.model_skin_targets = crate::assets::loaded_weapon_aura_targets(&model)?;
        super::item_vfx::refine_attachments(&mut mounts);
        let mut points = Vec::new();
        let mut bounds = skeleton.as_ref().map(|_| super::damage_circle::DamageCircleRig::default());
        for path in model.loaded_paths.iter().filter(|p| p.ends_with(".mdl")) {
            let bytes = source.read(path)?;
            points.extend(pose::mdl_points(&bytes)?);
            if let (Some(rig), Some(bounds)) = (&skeleton, &mut bounds) {
                bounds.append(&bytes, |name| rig.bone_index(name))?;
            }
        }
        Ok(Self {
            model,
            options,
            skeleton,
            mounts,
            points,
            bounds,
        })
    }
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineProp {
    pub summon_id: u8,
    pub window: [f64; 2],
}

pub(super) struct Prop {
    pub(super) timeline: Option<TimelineProp>,
    pub(super) id: String,
    pub(super) bone: String,
    pub(super) visible: bool,
    pub(super) mesh: ModelInstance,
    bind: Option<pose::OwnerPose>,
    rest: Vec<f32>,
    grip: [f32; 16],
    last_hand: Option<[f32; 16]>,
    pub(super) mounts: WeaponVfxAttachments,
    pub(super) last_pose: Option<SkeletonPose>,
}

impl Prop {
    pub(super) fn new(
        ctx: &ModelRenderContext,
        id: String,
        data: PropAssets,
        bone: String,
        grip: [f32; 16],
    ) -> Self {
        let mesh = ctx.create_model_with_skeleton(
            &data.model,
            data.options.with_component_preview_layout(false),
            data.skeleton.as_ref(),
        );
        let mounts = EffectPlayer::forward_depth_mounts(data.mounts);
        let (bind, rest) = match data.skeleton {
            Some(sk) => {
                let owner = pose::OwnerPose::from_bind(sk);
                let rest = owner.rest_locals();
                (Some(owner), rest)
            }
            None => (None, Vec::new()),
        };
        Self {
            id,
            bone,
            visible: true,
            timeline: None,
            mesh,
            bind,
            rest,
            grip,
            last_hand: None,
            mounts,
            last_pose: None,
        }
    }

    pub(super) fn pose_to_hand(&mut self, ctx: &ModelRenderContext, hand: [f32; 16]) -> Result<()> {
        if self.last_hand == Some(hand) {
            return Ok(());
        }
        let Some(bind) = &mut self.bind else {
            return Ok(());
        };
        if self.mesh.joint_names().is_empty() {
            return Ok(());
        }
        let trs = bind.gripped_locals(&hand, &self.grip, &self.rest)?;
        let mut empty = Default::default();
        let (matrices, pose) = bind.resolve(&trs, self.mesh.joint_names(), &mut empty, None)?;
        self.mesh.update_joint_matrices(ctx, &matrices);
        for attachment in &mut self.mounts.attachments {
            attachment
                .data
                .binder_targets_for_pose(&pose)
                .map_err(anyhow::Error::msg)?;
        }
        self.last_pose = Some(pose);
        self.last_hand = Some(hand);
        Ok(())
    }

    fn apply_mount_pose(&self, particles: &mut crate::render::WeaponVfxParticles) -> Result<()> {
        let Some(pose) = &self.last_pose else {
            return Ok(());
        };
        for attachment in &self.mounts.attachments {
            particles
                .set_attachment_pose(&attachment.model_path, pose)
                .map_err(anyhow::Error::msg)?;
        }
        Ok(())
    }
}

impl EffectPlayer {
    pub fn add_prop(
        &mut self,
        id: String,
        data: PropAssets,
        bone: String,
        grip: [f32; 16],
        timeline: Option<TimelineProp>,
    ) -> Result<()> {
        self.props.retain(|p| p.id != id);
        let mut prop = Prop::new(self.renderer.context(), id, data, bone, grip);
        prop.timeline = timeline;
        if let Some(actor) = &self.actor
            && let Some(hand) = actor.bone_world(&prop.bone)
        {
            prop.pose_to_hand(self.renderer.context(), hand)?;
        }
        self.props.push(prop);
        self.particles = None;
        Ok(())
    }

    pub fn set_prop_visible(&mut self, id: &str, visible: bool) -> Result<()> {
        let prop = self
            .props
            .iter_mut()
            .find(|p| p.id == id)
            .with_context(|| format!("unknown prop: {id}"))?;
        prop.visible = visible;
        self.particles = None;
        Ok(())
    }

    pub fn clear_props(&mut self) {
        self.props.clear();
        self.particles = None;
    }

    pub(super) fn update_props(&mut self) -> Result<()> {
        let Some(actor) = &self.actor else {
            return Ok(());
        };
        let ctx = self.renderer.context();
        for prop in &mut self.props {
            if let Some(hand) = actor.bone_world(&prop.bone) {
                prop.pose_to_hand(ctx, hand)?;
            }
        }
        if let Some(particles) = &mut self.particles {
            for prop in &self.props {
                prop.apply_mount_pose(particles)?;
            }
        }
        Ok(())
    }
}
