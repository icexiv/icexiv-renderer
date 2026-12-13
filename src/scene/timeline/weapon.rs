//! C043 state on the common host path. The selector addresses an attribute
//! or model slot. The host's equipment determines which bone carries the model.
use super::script::{HostCommand, Script};
use crate::{
    assets::{
        Assets,
        formats::tmb::WeaponState,
        loaders::{WEAPON_ATTACH_BONE_MAIN_HAND, WEAPON_ATTACH_BONE_OFF_HAND},
    },
    scene::{InstanceId, Scene},
};
use anyhow::{Context, Result, ensure};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    MainHand,
    OffHand,
    BackRight,
    BackLeft,
    HipRight,
    HipLeft,
}
impl Anchor {
    pub fn bone(self) -> &'static str {
        match self {
            Self::MainHand => WEAPON_ATTACH_BONE_MAIN_HAND,
            Self::OffHand => WEAPON_ATTACH_BONE_OFF_HAND,
            Self::BackRight => "j_buki_sebo_r",
            Self::BackLeft => "j_buki_sebo_l",
            Self::HipRight => "j_buki_kosi_r",
            Self::HipLeft => "j_buki_kosi_l",
        }
    }
    pub fn attach(self, scene: &mut Scene, assets: &Assets, child: InstanceId) -> Result<()> {
        let parent = scene
            .entity(child)
            .and_then(|e| e.parent)
            .context("missing weapon parent")?;
        let sk = assets.skeleton(
            scene
                .entity(parent)
                .and_then(|e| e.skeleton)
                .context("missing wearer skeleton")?,
        )?;
        ensure!(
            sk.bone_index(self.bone()).is_some(),
            "missing attachment {}",
            self.bone()
        );
        scene.entity_mut(child).unwrap().anchor_bone = Some(self.bone().into());
        Ok(())
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WeaponFrame {
    pub arrow: Option<bool>,
    /// None leaves the host's starting model intact. Zero clears slot 2.
    pub slot_two: Option<u64>,
}

impl Script {
    /// Replay from the host baseline. Types 2 and 5 have no exit handler.
    /// Supply the resolved host item only after matching its action record.
    pub fn weapon_frame(&self, actor: u16, frame: i64, host_item: Option<u64>) -> WeaponFrame {
        let mut out = WeaponFrame::default();
        for cue in self
            .host_cues()
            .iter()
            .take_while(|c| c.start <= frame)
            .filter(|c| c.actor == actor)
        {
            let HostCommand::Weapon(op) = cue.operation else {
                continue;
            };
            match op {
                WeaponState::Arrow(show) => out.arrow = Some(show || frame >= cue.end),
                WeaponState::SlotTwo => out.slot_two = Some(0),
                WeaponState::HostItem if frame < cue.end && host_item.is_some() => {
                    out.slot_two = host_item
                }
                WeaponState::Inline(model) if frame < cue.end => out.slot_two = Some(model),
                _ => {}
            }
        }
        out
    }
}

pub struct SlotModel {
    pub child: InstanceId,
    pub model: u64,
    pub initially_equipped: bool,
    pub equipped: Option<Anchor>,
    pub stowed: Option<Anchor>,
}

impl WeaponFrame {
    /// Change only atr_arrow mesh visibility, retaining other concealment.
    pub fn apply_arrow(
        self,
        scene: &mut Scene,
        assets: &Assets,
        bow: InstanceId,
        initial: bool,
    ) -> Result<()> {
        let entity = scene.entity_mut(bow).context("missing bow")?;
        let model = assets.model(entity.model)?;
        let hidden = entity
            .prepared_options
            .hidden_mesh_indices
            .get_or_insert_default();
        for (i, m) in model.meshes.iter().enumerate() {
            if m.submesh
                .as_ref()
                .is_some_and(|s| s.attribute_names.iter().any(|a| a == "atr_arrow"))
            {
                hidden.retain(|&v| v != i);
                if !self.arrow.unwrap_or(initial) {
                    hidden.push(i)
                }
            }
        }
        Ok(())
    }

    /// Place a preloaded slot-two model on its equipped or stowed anchor.
    /// A missing anchor hides the model in that state.
    pub fn apply_slot(self, scene: &mut Scene, assets: &Assets, slot: SlotModel) -> Result<()> {
        let SlotModel {
            child,
            model,
            equipped,
            stowed,
            initially_equipped,
        } = slot;
        ensure!(model != 0, "empty slot model");
        let anchor = if self
            .slot_two
            .map_or(initially_equipped, |current| current == model)
        {
            equipped
        } else {
            stowed
        };
        if let Some(a) = anchor {
            a.attach(scene, assets, child)?
        }
        scene.set_visible(child, anchor.is_some())?;
        Ok(())
    }
}

/// Common C043 type 3 lookup (CN 8349a0). The caller provides the matched
/// host action's Item ID. Strip the high-quality and collectable ID ranges
/// before indexing Item.ModelMain, including the two strict lower bounds.
pub fn host_item_model(
    source: &mut impl crate::assets::Resource,
    item: u32,
) -> Result<Option<u64>> {
    use icexiv_data::excel::{Exd, Exh, Value};
    let mut id = item;
    for base in [1_000_000, 500_000] {
        if id > base && id < 2 * base {
            id -= base;
        }
    }
    if id >= 0xce41 {
        return Ok(None);
    }
    let header = Exh::parse(&source.read("exd/item.exh")?)?;
    ensure!(
        header.columns().get(47).is_some_and(|c| c.offset == 24),
        "unsupported Item layout"
    );
    let Some(page) = header.page_for_row(id) else {
        return Ok(None);
    };
    let suffix = header.languages().first().map_or("", |l| l.suffix());
    let bytes = source.read(&format!("exd/item_{}{suffix}.exd", page.start_id))?;
    let rows = Exd::parse(&bytes, &header)?;
    let Some(row) = rows.row(id)? else {
        return Ok(None);
    };
    let Value::UInt64(model) = row.field(47)? else {
        anyhow::bail!("invalid Item.ModelMain")
    };
    Ok(Some(model))
}
