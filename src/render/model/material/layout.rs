use super::*;
use crate::assets::model::{
    CharacterShader, MaterialKind, OpticalParams, OrganicParams, SpecialParams,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(crate) enum MaterialLayoutKind {
    CharacterPbr(PbrMap),
    CharacterStockings,
    CharacterOrganic(OrganicMap),
    EnvironmentBg(BgMap),
    OpticalWater,
    OpticalGlass,
    OpticalCrystal,
    SpecialLightShaft,
    VerticalFog,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(crate) enum BgMap {
    Secondary,
    Crest,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(crate) enum PbrMap {
    Multi,
    Reflection,
    Toon,
    Scroll,
    Tattoo,
    Aura,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(crate) enum OrganicMap {
    Paint,
    Aura,
    Iris,
}
include!(concat!(env!("OUT_DIR"), "/modules.rs"));

impl MaterialLayoutKind {
    pub(crate) fn for_material(material: Option<&ModelMaterial>) -> Self {
        let Some(material) = material else {
            return Self::CharacterPbr(PbrMap::Multi);
        };
        match material.kind() {
            MaterialKind::CharacterPbr(p) => match p.shader {
                CharacterShader::Reflection { .. } => Self::CharacterPbr(PbrMap::Reflection),
                CharacterShader::Stockings => Self::CharacterStockings,
                CharacterShader::Scroll { .. } => Self::CharacterPbr(PbrMap::Scroll),
                CharacterShader::Tattoo(_) => Self::CharacterPbr(PbrMap::Tattoo),
                CharacterShader::Toon(_) => Self::CharacterPbr(PbrMap::Toon),
                _ if material_accepts_aura(material) && p.multi_map.is_none() => {
                    Self::CharacterPbr(PbrMap::Aura)
                }
                _ => Self::CharacterPbr(PbrMap::Multi),
            },
            MaterialKind::CharacterOrganic(p) => Self::CharacterOrganic(match p {
                OrganicParams::Skin { paint: None, .. } => OrganicMap::Aura,
                OrganicParams::Iris { .. } => OrganicMap::Iris,
                _ => OrganicMap::Paint,
            }),
            MaterialKind::EnvironmentBg(bg) => Self::EnvironmentBg(if bg.crest.is_some() {
                BgMap::Crest
            } else {
                BgMap::Secondary
            }),
            MaterialKind::Optical(OpticalParams::Water { .. }) => Self::OpticalWater,
            MaterialKind::Optical(OpticalParams::Glass { .. }) => Self::OpticalGlass,
            MaterialKind::Optical(OpticalParams::Crystal { .. }) => Self::OpticalCrystal,
            MaterialKind::Special(SpecialParams::VerticalFog(_)) => Self::VerticalFog,
            MaterialKind::Special(SpecialParams::LightShaft { .. }) => Self::SpecialLightShaft,
        }
    }
    pub(crate) fn bindings(self) -> &'static [u32] {
        match self {
            Self::CharacterPbr(PbrMap::Multi) => {
                &[0, 1, 2, 3, 4, 5, 10, 11, 13, 15, 16, 17, 18, 19, 20, 21, 22]
            }
            Self::CharacterPbr(PbrMap::Toon) => {
                &[0, 1, 2, 3, 4, 5, 11, 13, 15, 16, 17, 18, 19, 20, 21, 22, 29]
            }
            Self::CharacterPbr(PbrMap::Scroll) => {
                &[0, 1, 2, 3, 4, 5, 11, 13, 15, 16, 17, 18, 19, 20, 21, 22, 30]
            }
            Self::CharacterPbr(PbrMap::Tattoo) => {
                &[0, 1, 2, 3, 4, 5, 9, 11, 13, 15, 16, 17, 18, 19, 20, 21, 22]
            }
            Self::CharacterPbr(PbrMap::Aura) => {
                &[0, 1, 2, 3, 4, 5, 11, 13, 15, 16, 17, 18, 19, 20, 21, 22, 31]
            }
            Self::CharacterStockings => {
                &[0, 1, 2, 3, 11, 13, 15, 17, 18, 19, 20, 21, 22, 23, 24, 25]
            }
            Self::CharacterOrganic(OrganicMap::Paint) => {
                &[0, 1, 2, 3, 4, 9, 11, 18, 19, 20, 21, 22, 26, 27]
            }
            Self::CharacterOrganic(OrganicMap::Aura) => {
                &[0, 1, 2, 3, 4, 11, 18, 19, 20, 21, 22, 26, 27, 31]
            }
            Self::CharacterOrganic(OrganicMap::Iris) => {
                &[0, 1, 2, 3, 4, 11, 18, 19, 20, 21, 22, 32]
            }
            Self::CharacterPbr(PbrMap::Reflection) => &[
                0, 2, 3, 4, 5, 10, 11, 13, 15, 16, 17, 18, 19, 20, 21, 22, 34,
            ],
            Self::EnvironmentBg(BgMap::Crest) => &[0, 1, 2, 4, 5, 7, 8, 12, 18, 19, 20, 21, 22, 33],
            Self::EnvironmentBg(BgMap::Secondary) => {
                &[0, 1, 2, 4, 5, 6, 7, 8, 12, 18, 19, 20, 21, 22]
            }
            Self::OpticalWater => &[0, 1, 2, 7, 18, 19, 20, 21, 22, 28],
            Self::OpticalGlass => &[0, 1, 2, 3, 4, 11, 13, 15, 17, 18, 19, 20, 21, 22],
            Self::OpticalCrystal => &[0, 1, 2, 3, 4, 5, 14, 18, 19, 20, 21, 22],
            Self::SpecialLightShaft => &[0, 1, 6, 18, 19, 20, 21, 22],
            Self::VerticalFog => &[0, 3, 18],
        }
    }
}
