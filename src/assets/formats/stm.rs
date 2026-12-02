use anyhow::{Result, anyhow};
#[cfg(test)]
use half::f16;
use icexiv_data::stm::{Encoding, Layout, Stm};
use serde::{Deserialize, Serialize};

use crate::assets::model::{
    ColorTableRowColors, ModelColorDyeTable, ModelDawntrailColorDyeTableRow,
    ModelLegacyColorDyeTableRow, StainingApplicationReport,
};

pub const LEGACY_STAINING_TEMPLATE_PATH: &str = "chara/base_material/stainingtemplate.stm";
pub const DAWNTRAIL_STAINING_TEMPLATE_PATH: &str = "chara/base_material/stainingtemplate_gud.stm";
pub const MAX_STAIN_ID: u8 = 254;

#[cfg(test)]
const STM_MAGIC: u16 = 0x534d;
#[cfg(test)]
const STM_VERSION_LEGACY: u16 = 0x0101;
#[cfg(test)]
const STM_VERSION_2_1: u16 = 0x0201;
#[cfg(test)]
const STAIN_COUNT: usize = MAX_STAIN_ID as usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StainingTemplateKind {
    Legacy,
    Dawntrail,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyStainingTemplateDye {
    pub diffuse: [f32; 3],
    pub specular: [f32; 3],
    pub emissive: [f32; 3],
    pub shininess: f32,
    pub specular_mask: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DawntrailStainingTemplateDye {
    pub diffuse: [f32; 3],
    pub specular: [f32; 3],
    pub emissive: [f32; 3],
    pub scalar3: f32,
    pub metalness: f32,
    pub roughness: f32,
    pub sheen_rate: f32,
    pub sheen_tint_rate: f32,
    pub sheen_aperture: f32,
    pub anisotropy: f32,
    pub sphere_map_index: u16,
    pub sphere_map_mask: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", content = "dye", rename_all = "camelCase")]
pub enum StainingTemplateDye {
    Legacy(LegacyStainingTemplateDye),
    Dawntrail(DawntrailStainingTemplateDye),
}

#[derive(Clone, Debug)]
pub struct StainingTemplate {
    kind: StainingTemplateKind,
    version: u16,
    entry_count: usize,
    bytes: Vec<u8>,
}

impl StainingTemplate {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let stm = Stm::parse(bytes).map_err(|err| anyhow!("failed to parse STM: {err}"))?;
        let (kind, version) = match stm.layout() {
            Layout::Legacy => (StainingTemplateKind::Legacy, 0x0101),
            Layout::Dawntrail => (StainingTemplateKind::Dawntrail, 0x0201),
        };
        Ok(Self {
            kind,
            version,
            entry_count: stm.template_count(),
            bytes: bytes.to_vec(),
        })
    }

    pub fn kind(&self) -> StainingTemplateKind {
        self.kind
    }

    pub fn version(&self) -> u16 {
        self.version
    }

    pub fn entry_count(&self) -> usize {
        self.entry_count
    }

    pub fn contains_template(&self, template: u16) -> bool {
        let Ok(stm) = Stm::parse(&self.bytes) else {
            return false;
        };
        stm.find_template(self.resolve_template_key(template))
            .ok()
            .flatten()
            .is_some()
    }

    pub fn dye(&self, template: u16, stain_id: u8) -> Option<StainingTemplateDye> {
        if stain_id == 0 || stain_id > MAX_STAIN_ID {
            return None;
        }
        let stm = Stm::parse(&self.bytes).ok()?;
        let entry = stm
            .find_template(self.resolve_template_key(template))
            .ok()??;
        let sample_col = |index: usize| -> Option<[f32; 3]> {
            let col = entry.column(index).ok()?;
            if usize::from(stain_id) > col.stain_capacity() && col.encoding() == Encoding::Palette {
                return Some([0.0; 3]);
            }
            col.value(u16::from(stain_id)).ok()
        };

        match self.kind {
            StainingTemplateKind::Legacy => {
                Some(StainingTemplateDye::Legacy(LegacyStainingTemplateDye {
                    diffuse: sample_col(0)?,
                    specular: sample_col(1)?,
                    emissive: sample_col(2)?,
                    shininess: sample_col(3)?[0],
                    specular_mask: sample_col(4)?[0],
                }))
            }
            StainingTemplateKind::Dawntrail => Some(StainingTemplateDye::Dawntrail(
                DawntrailStainingTemplateDye {
                    diffuse: sample_col(0)?,
                    specular: sample_col(1)?,
                    emissive: sample_col(2)?,
                    scalar3: sample_col(3)?[0],
                    metalness: sample_col(4)?[0],
                    roughness: sample_col(5)?[0],
                    sheen_rate: sample_col(6)?[0],
                    sheen_tint_rate: sample_col(7)?[0],
                    sheen_aperture: sample_col(8)?[0],
                    anisotropy: sample_col(9)?[0],
                    sphere_map_index: sample_col(10)?[0] as u16,
                    sphere_map_mask: sample_col(11)?[0],
                },
            )),
        }
    }

    fn resolve_template_key(&self, template: u16) -> u32 {
        if self.kind == StainingTemplateKind::Legacy && template >= 1000 {
            u32::from(template - 1000)
        } else {
            u32::from(template)
        }
    }
}

pub fn apply_staining_template_to_rows(
    rows: &mut [ColorTableRowColors],
    dye_table: &ModelColorDyeTable,
    stain_ids: &[u8],
    template: &StainingTemplate,
) -> StainingApplicationReport {
    match template.kind() {
        StainingTemplateKind::Legacy => {
            apply_staining_templates_to_rows(rows, dye_table, stain_ids, None, Some(template))
        }
        StainingTemplateKind::Dawntrail => {
            apply_staining_templates_to_rows(rows, dye_table, stain_ids, Some(template), None)
        }
    }
}

pub fn apply_staining_templates_to_rows(
    rows: &mut [ColorTableRowColors],
    dye_table: &ModelColorDyeTable,
    stain_ids: &[u8],
    dawntrail_template: Option<&StainingTemplate>,
    legacy_template: Option<&StainingTemplate>,
) -> StainingApplicationReport {
    match dye_table {
        ModelColorDyeTable::Legacy(dye_rows) => {
            let Some(template) = legacy_template else {
                return StainingApplicationReport {
                    template_kind_mismatch: dawntrail_template.is_some(),
                    ..StainingApplicationReport::default()
                };
            };
            if template.kind() != StainingTemplateKind::Legacy {
                return StainingApplicationReport {
                    template_kind_mismatch: true,
                    ..StainingApplicationReport::default()
                };
            }
            apply_legacy_rows(rows, dye_rows, stain_ids, template)
        }
        ModelColorDyeTable::Dawntrail(dye_rows) => {
            apply_dawntrail_rows(rows, dye_rows, stain_ids, dawntrail_template, legacy_template)
        }
        ModelColorDyeTable::Opaque => StainingApplicationReport::default(),
    }
}

fn apply_legacy_rows(
    rows: &mut [ColorTableRowColors],
    dye_rows: &[ModelLegacyColorDyeTableRow],
    stain_ids: &[u8],
    template: &StainingTemplate,
) -> StainingApplicationReport {
    let mut report = StainingApplicationReport {
        rows_unavailable: dye_rows
            .iter()
            .skip(rows.len())
            .filter(|dye_row| legacy_dye_row_has_flags(dye_row))
            .count(),
        ..StainingApplicationReport::default()
    };
    for (row, dye_row) in rows.iter_mut().zip(dye_rows) {
        if !legacy_dye_row_has_flags(dye_row) {
            continue;
        }
        report.rows_considered += 1;
        let Some(stain_id) = stain_ids
            .first()
            .copied()
            .filter(|stain_id| *stain_id != 0 && *stain_id <= MAX_STAIN_ID)
        else {
            report.rows_skipped_no_stain += 1;
            continue;
        };
        let Some(StainingTemplateDye::Legacy(dye)) = template.dye(dye_row.template, stain_id)
        else {
            report.rows_skipped_missing_template += 1;
            continue;
        };
        if apply_legacy_dye(row, dye_row, dye) {
            report.rows_changed += 1;
        }
    }
    report
}

fn apply_dawntrail_rows(
    rows: &mut [ColorTableRowColors],
    dye_rows: &[ModelDawntrailColorDyeTableRow],
    stain_ids: &[u8],
    dawntrail_template: Option<&StainingTemplate>,
    legacy_template: Option<&StainingTemplate>,
) -> StainingApplicationReport {
    let mut report = StainingApplicationReport {
        rows_unavailable: dye_rows
            .iter()
            .skip(rows.len())
            .filter(|dye_row| dawntrail_dye_row_has_flags(dye_row))
            .count(),
        ..StainingApplicationReport::default()
    };
    for (row, dye_row) in rows.iter_mut().zip(dye_rows) {
        if !dawntrail_dye_row_has_flags(dye_row) {
            continue;
        }
        report.rows_considered += 1;
        let Some(stain_id) = stain_ids
            .get(usize::from(dye_row.channel))
            .copied()
            .filter(|stain_id| *stain_id != 0 && *stain_id <= MAX_STAIN_ID)
        else {
            report.rows_skipped_no_stain += 1;
            continue;
        };
        let Some(dye) = dawntrail_template
            .and_then(|template| template.dye(dye_row.template, stain_id))
            .or_else(|| {
                legacy_template.and_then(|template| template.dye(dye_row.template, stain_id))
            })
        else {
            report.rows_skipped_missing_template += 1;
            continue;
        };
        let changed = match dye {
            StainingTemplateDye::Legacy(dye) => {
                apply_legacy_dye_to_dawntrail_row(row, dye_row, dye)
            }
            StainingTemplateDye::Dawntrail(dye) => apply_dawntrail_dye(row, dye_row, dye),
        };
        if changed {
            report.rows_changed += 1;
        }
    }
    report
}

fn apply_legacy_dye(
    row: &mut ColorTableRowColors,
    dye_row: &ModelLegacyColorDyeTableRow,
    dye: LegacyStainingTemplateDye,
) -> bool {
    let mut changed = false;
    changed |= replace_if(&mut row.diffuse, dye.diffuse, dye_row.diffuse);
    changed |= replace_if(
        &mut row.specular,
        dye.specular,
        dye_row.specular && !is_black(dye.specular),
    );
    changed |= replace_if(&mut row.emissive, dye.emissive, dye_row.emissive);
    changed |= replace_if(&mut row.gloss_strength, dye.shininess, dye_row.gloss);
    changed |= replace_if(
        &mut row.specular_strength,
        dye.specular_mask,
        dye_row.specular_strength,
    );
    changed
}

fn apply_legacy_dye_to_dawntrail_row(
    row: &mut ColorTableRowColors,
    dye_row: &ModelDawntrailColorDyeTableRow,
    dye: LegacyStainingTemplateDye,
) -> bool {
    let mut changed = false;
    changed |= replace_if(&mut row.diffuse, dye.diffuse, dye_row.diffuse);
    changed |= replace_if(
        &mut row.specular,
        dye.specular,
        dye_row.specular && !is_black(dye.specular),
    );
    changed |= replace_if(&mut row.emissive, dye.emissive, dye_row.emissive);
    changed |= replace_if(&mut row.gloss_strength, dye.shininess, dye_row.scalar3);
    changed |= replace_if(
        &mut row.specular_strength,
        dye.specular_mask,
        dye_row.metalness,
    );
    changed
}

fn apply_dawntrail_dye(
    row: &mut ColorTableRowColors,
    dye_row: &ModelDawntrailColorDyeTableRow,
    dye: DawntrailStainingTemplateDye,
) -> bool {
    let mut changed = false;
    changed |= replace_if(&mut row.diffuse, dye.diffuse, dye_row.diffuse);
    changed |= replace_if(
        &mut row.specular,
        dye.specular,
        dye_row.specular && !is_black(dye.specular),
    );
    changed |= replace_if(&mut row.emissive, dye.emissive, dye_row.emissive);
    changed |= replace_if(&mut row.scalar3, dye.scalar3, dye_row.scalar3);
    changed |= replace_if(&mut row.metalness, dye.metalness, dye_row.metalness);
    changed |= replace_if(&mut row.roughness, dye.roughness, dye_row.roughness);
    changed |= replace_if(&mut row.sheen_rate, dye.sheen_rate, dye_row.sheen_rate);
    changed |= replace_if(
        &mut row.sheen_tint,
        dye.sheen_tint_rate,
        dye_row.sheen_tint_rate,
    );
    changed |= replace_if(
        &mut row.sheen_aperture,
        dye.sheen_aperture,
        dye_row.sheen_aperture,
    );
    changed |= replace_if(&mut row.anisotropy, dye.anisotropy, dye_row.anisotropy);
    changed |= replace_if(
        &mut row.sphere_index,
        f32::from(dye.sphere_map_index),
        dye_row.sphere_map_index,
    );
    changed |= replace_if(
        &mut row.sphere_mask,
        dye.sphere_map_mask,
        dye_row.sphere_map_mask,
    );
    changed
}

fn replace_if<T: Copy + PartialEq>(target: &mut T, value: T, enabled: bool) -> bool {
    if enabled && *target != value {
        *target = value;
        true
    } else {
        false
    }
}

fn is_black(color: [f32; 3]) -> bool {
    color == [0.0; 3]
}

fn legacy_dye_row_has_flags(row: &ModelLegacyColorDyeTableRow) -> bool {
    row.diffuse || row.specular || row.emissive || row.gloss || row.specular_strength
}

fn dawntrail_dye_row_has_flags(row: &ModelDawntrailColorDyeTableRow) -> bool {
    row.diffuse
        || row.specular
        || row.emissive
        || row.scalar3
        || row.metalness
        || row.roughness
        || row.sheen_rate
        || row.sheen_tint_rate
        || row.sheen_aperture
        || row.anisotropy
        || row.sphere_map_index
        || row.sphere_map_mask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_legacy_staining_template_singletons() {
        let columns = vec![
            half_color([0.25, 0.5, 1.0]),
            half_color([1.0, 0.5, 0.25]),
            half_color([0.0, 0.25, 0.5]),
            half_scalar(16.0),
            half_scalar(0.75),
        ];
        let bytes = staining_fixture(STM_VERSION_LEGACY, 3, 2, 42, 4, columns);
        let template = StainingTemplate::from_bytes(&bytes).expect("parse legacy STM");

        assert_eq!(template.kind(), StainingTemplateKind::Legacy);
        assert_eq!(template.version(), STM_VERSION_LEGACY);
        assert_eq!(template.entry_count(), 1);
        assert!(template.contains_template(42));
        assert_eq!(template.dye(42, 0), None);
        assert_eq!(template.dye(42, 255), None);
        assert_eq!(
            template.dye(42, 1),
            Some(StainingTemplateDye::Legacy(LegacyStainingTemplateDye {
                diffuse: [0.25, 0.5, 1.0],
                specular: [1.0, 0.5, 0.25],
                emissive: [0.0, 0.25, 0.5],
                shininess: 16.0,
                specular_mask: 0.75,
            }))
        );
        assert_eq!(template.dye(42, 254), template.dye(42, 1));
        assert_eq!(template.dye(1042, 1), template.dye(42, 1));
    }

    #[test]
    fn parses_dawntrail_staining_template_singletons() {
        let columns = vec![
            half_color([0.5, 0.25, 0.125]),
            half_color([1.0, 0.5, 0.25]),
            half_color([0.0, 0.125, 0.25]),
            half_scalar(0.75),
            half_scalar(0.5),
            half_scalar(0.25),
            half_scalar(0.125),
            half_scalar(0.375),
            half_scalar(2.0),
            half_scalar(-0.5),
            half_scalar(7.0),
            half_scalar(0.625),
        ];
        let bytes = staining_fixture(STM_VERSION_2_1, 3, 9, 1001, 4, columns);
        let template = StainingTemplate::from_bytes(&bytes).expect("parse GUD STM");

        assert_eq!(template.kind(), StainingTemplateKind::Dawntrail);
        assert_eq!(
            template.dye(1001, 1),
            Some(StainingTemplateDye::Dawntrail(
                DawntrailStainingTemplateDye {
                    diffuse: [0.5, 0.25, 0.125],
                    specular: [1.0, 0.5, 0.25],
                    emissive: [0.0, 0.125, 0.25],
                    scalar3: 0.75,
                    metalness: 0.5,
                    roughness: 0.25,
                    sheen_rate: 0.125,
                    sheen_tint_rate: 0.375,
                    sheen_aperture: 2.0,
                    anisotropy: -0.5,
                    sphere_map_index: 7,
                    sphere_map_mask: 0.625,
                }
            ))
        );
    }

    #[test]
    fn decodes_repeating_direct_and_indexed_columns() {
        let direct = (0..STAIN_COUNT)
            .flat_map(|index| half_scalar(index as f32))
            .collect::<Vec<_>>();
        let mut indexed = Vec::new();
        indexed.extend_from_slice(&half_scalar(0.25));
        indexed.extend_from_slice(&half_scalar(0.75));
        let mut indices = vec![0u8; STAIN_COUNT];
        indices[0] = 0xff;
        indices[1] = 1;
        indices[2] = 2;
        indexed.extend_from_slice(&indices);

        let columns = vec![
            half_color([0.0, 0.0, 0.0]),
            half_color([0.0, 0.0, 0.0]),
            half_color([0.0, 0.0, 0.0]),
            direct,
            indexed,
        ];
        let bytes = staining_fixture(STM_VERSION_LEGACY, 3, 2, 10, 4, columns);
        let template = StainingTemplate::from_bytes(&bytes).expect("parse STM columns");
        let check_scalar = |stain_id: u8| match template.dye(10, stain_id).unwrap() {
            StainingTemplateDye::Legacy(d) => (d.shininess, d.specular_mask),
            _ => unreachable!(),
        };
        assert_eq!(check_scalar(1), (0.0, 0.25));
        assert_eq!(check_scalar(2), (1.0, 0.75));
        assert_eq!(check_scalar(3), (2.0, 0.0));
        assert_eq!(check_scalar(33).0, 32.0);
        assert_eq!(check_scalar(254).1, 0.0);
    }

    #[test]
    fn rejects_unknown_staining_template_version() {
        let mut bytes = vec![0u8; 8];
        bytes[0..2].copy_from_slice(&STM_MAGIC.to_le_bytes());
        bytes[2..4].copy_from_slice(&0x0300u16.to_le_bytes());

        assert!(StainingTemplate::from_bytes(&bytes).is_err());
    }

    #[test]
    fn applies_legacy_dye_flags_and_preserves_black_specular() {
        let template = staining_template_from_entries(
            STM_VERSION_LEGACY,
            3,
            2,
            &[(
                42,
                [[0.25, 0.5, 1.0], [0.0, 0.0, 0.0], [0.1, 0.2, 0.3]],
                &[16.0, 0.75],
            )],
        );
        let dye_table = ModelColorDyeTable::Legacy(vec![ModelLegacyColorDyeTableRow {
            template: 42,
            diffuse: true,
            specular: true,
            emissive: true,
            gloss: true,
            specular_strength: true,
        }]);
        let mut rows = vec![ColorTableRowColors {
            specular: [0.4, 0.5, 0.6],
            ..ColorTableRowColors::default()
        }];

        let report = apply_staining_template_to_rows(&mut rows, &dye_table, &[1], &template);

        assert_eq!(report.rows_changed, 1);
        assert_eq!(rows[0].diffuse, [0.25, 0.5, 1.0]);
        assert_eq!(rows[0].specular, [0.4, 0.5, 0.6]);
        for (actual, expected) in rows[0].emissive.iter().zip([0.1_f32, 0.2, 0.3]) {
            assert!((actual - expected).abs() < 1e-3);
        }
        assert_eq!(rows[0].gloss_strength, 16.0);
        assert_eq!(rows[0].specular_strength, 0.75);
    }

    #[test]
    fn applies_dawntrail_dye_by_channel_and_flag() {
        let template = staining_template_from_entries(
            STM_VERSION_2_1,
            3,
            9,
            &[
                (
                    1001,
                    [[0.25, 0.5, 1.0], [1.0, 1.0, 1.0], [0.0, 0.0, 0.0]],
                    &[0.1, 0.2, 0.3, 0.4, 0.5, 2.0, -0.25, 7.0, 0.75],
                ),
                (
                    1002,
                    [[1.0, 0.5, 0.25], [0.5, 0.5, 0.5], [0.1, 0.2, 0.3]],
                    &[0.9, 0.8, 0.7, 0.6, 0.5, 4.0, 0.25, 9.0, 0.35],
                ),
            ],
        );
        let mut first = dawntrail_dye_row(1001, 0);
        first.diffuse = true;
        first.roughness = true;
        first.sheen_aperture = true;
        let mut second = dawntrail_dye_row(1002, 1);
        second.metalness = true;
        second.sphere_map_index = true;
        let dye_table = ModelColorDyeTable::Dawntrail(vec![first, second]);

        let mut rows = vec![ColorTableRowColors::default(); 2];
        let first_report =
            apply_staining_template_to_rows(&mut rows, &dye_table, &[1, 0], &template);
        assert_eq!(first_report.rows_changed, 1);
        assert_eq!(first_report.rows_skipped_no_stain, 1);
        assert_eq!(rows[0].diffuse, [0.25, 0.5, 1.0]);
        assert!((rows[0].roughness - 0.3).abs() < 1e-3);
        // STM scalar column 5 is the ColorTable SheenAptitude ramp input.
        assert_eq!(rows[0].sheen_aperture, 2.0);
        assert_eq!(rows[1].metalness, 0.0);

        rows = vec![ColorTableRowColors::default(); 2];
        let second_report =
            apply_staining_template_to_rows(&mut rows, &dye_table, &[0, 1], &template);
        assert_eq!(second_report.rows_changed, 1);
        assert_eq!(second_report.rows_skipped_no_stain, 1);
        assert_eq!(rows[0].diffuse, [0.0; 3]);
        assert!((rows[1].metalness - 0.8).abs() < 1e-3);
        assert_eq!(rows[1].sphere_index, 9.0);
    }

    #[test]
    fn reports_staining_template_kind_mismatch() {
        let template = staining_template_from_entries(STM_VERSION_2_1, 3, 9, &[]);
        let dye_table = ModelColorDyeTable::Legacy(vec![ModelLegacyColorDyeTableRow {
            template: 42,
            diffuse: true,
            specular: false,
            emissive: false,
            gloss: false,
            specular_strength: false,
        }]);
        let mut rows = vec![ColorTableRowColors::default()];

        let report = apply_staining_template_to_rows(&mut rows, &dye_table, &[1], &template);

        assert!(report.template_kind_mismatch);
        assert_eq!(report.rows_changed, 0);
    }

    #[test]
    fn ignores_dye_rows_without_enabled_flags() {
        let template = staining_template_from_entries(STM_VERSION_LEGACY, 3, 2, &[]);
        let dye_table = ModelColorDyeTable::Legacy(vec![ModelLegacyColorDyeTableRow {
            template: 0,
            diffuse: false,
            specular: false,
            emissive: false,
            gloss: false,
            specular_strength: false,
        }]);
        let mut rows = vec![ColorTableRowColors::default()];

        let report = apply_staining_template_to_rows(&mut rows, &dye_table, &[1], &template);

        assert_eq!(report.rows_considered, 0);
        assert_eq!(report.rows_skipped_missing_template, 0);
    }

    #[test]
    fn applies_dawntrail_dye_table_with_legacy_template_ids_via_fallback() {
        let gud_template = staining_template_from_entries(
            STM_VERSION_2_1,
            3,
            9,
            &[(
                1540,
                [[0.1, 0.2, 0.3], [1.0, 1.0, 1.0], [0.0, 0.0, 0.0]],
                &[0.1, 0.2, 0.3, 0.4, 0.5, 2.0, 0.0, 0.0, 0.0],
            )],
        );
        let legacy_template = staining_template_from_entries(
            STM_VERSION_LEGACY,
            3,
            2,
            &[(
                540,
                [[0.75, 0.5, 0.25], [0.9, 0.8, 0.7], [0.0, 0.0, 0.0]],
                &[5.0, 1.0],
            )],
        );
        let mut legacy_in_dt = dawntrail_dye_row(540, 0);
        legacy_in_dt.diffuse = true;
        legacy_in_dt.specular = true;
        legacy_in_dt.scalar3 = true;
        let dye_table = ModelColorDyeTable::Dawntrail(vec![legacy_in_dt]);
        let mut rows = vec![ColorTableRowColors::default()];

        let report = apply_staining_templates_to_rows(
            &mut rows,
            &dye_table,
            &[1, 0],
            Some(&gud_template),
            Some(&legacy_template),
        );

        assert_eq!(report.rows_considered, 1);
        assert_eq!(report.rows_changed, 1);
        assert_eq!(report.rows_skipped_missing_template, 0);
        assert_eq!(rows[0].diffuse, [0.75, 0.5, 0.25]);
        for (actual, expected) in rows[0].specular.iter().zip([0.9_f32, 0.8, 0.7]) {
            assert!((actual - expected).abs() < 1e-3);
        }
        assert_eq!(rows[0].gloss_strength, 5.0);
    }

    #[test]
    #[ignore = "requires an installed FFXIV game directory"]
    fn parses_installed_game_staining_templates() {
        use std::path::PathBuf;

        use crate::assets::resource::{Resource, SqPackResource};

        let game_dir = std::env::var_os("XIV_GAME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"E:\_ff14\game"));
        let game_dir = game_dir.to_string_lossy();
        let mut resource = SqPackResource::from_existing(game_dir.as_ref());

        for (path, expected_kind) in [
            (LEGACY_STAINING_TEMPLATE_PATH, StainingTemplateKind::Legacy),
            (
                DAWNTRAIL_STAINING_TEMPLATE_PATH,
                StainingTemplateKind::Dawntrail,
            ),
        ] {
            let bytes = resource.read(path).expect("read staining template");
            let template = StainingTemplate::from_bytes(&bytes).expect("parse staining template");
            assert_eq!(template.kind(), expected_kind);
            assert!(template.entry_count() > 0);
            let stm = Stm::parse(&bytes).expect("icexiv-data stm");
            let key = u16::try_from(stm.template_id(0).unwrap()).expect("template key fits u16");
            assert!(template.dye(key, 1).is_some());
        }
    }

    #[test]
    #[ignore = "requires an installed FFXIV game directory"]
    fn audits_installed_gud_sphere_map_index_values() {
        use std::path::PathBuf;

        use crate::assets::resource::{Resource, SqPackResource};

        let game_dir = std::env::var_os("XIV_GAME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"E:\_ff14\game"));
        let game_dir = game_dir.to_string_lossy();
        let mut resource = SqPackResource::from_existing(game_dir.as_ref());
        let bytes = resource
            .read(DAWNTRAIL_STAINING_TEMPLATE_PATH)
            .expect("read GUD STM");
        let stm = Stm::parse(&bytes).expect("parse GUD STM");

        let mut count = 0usize;
        for index in 0..stm.template_count() {
            let entry = stm.template(index).unwrap();
            let col = entry.column(3 + 7).unwrap();
            for stain in 1..=col.stain_capacity() {
                let value = col.value(stain as u16).unwrap()[0];
                assert!(value.is_finite());
                count += 1;
            }
        }
        assert!(count > 0);
    }

    #[test]
    #[ignore = "requires an installed FFXIV game directory"]
    fn audits_installed_gud_anisotropy_values() {
        use std::path::PathBuf;

        use crate::assets::resource::{Resource, SqPackResource};

        let game_dir = std::env::var_os("XIV_GAME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"E:\_ff14\game"));
        let game_dir = game_dir.to_string_lossy();
        let mut resource = SqPackResource::from_existing(game_dir.as_ref());
        let bytes = resource
            .read(DAWNTRAIL_STAINING_TEMPLATE_PATH)
            .expect("read GUD STM");
        let stm = Stm::parse(&bytes).expect("parse GUD STM");

        let mut count = 0usize;
        for index in 0..stm.template_count() {
            let entry = stm.template(index).unwrap();
            let col = entry.column(3 + 6).unwrap();
            for stain in 1..=col.stain_capacity() {
                let value = col.value(stain as u16).unwrap()[0];
                assert!(value.is_finite());
                count += 1;
            }
        }
        assert!(count > 0);
    }

    fn staining_fixture(
        version: u16,
        color_count: u8,
        scalar_count: u8,
        key: u32,
        key_width: usize,
        columns: Vec<Vec<u8>>,
    ) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&STM_MAGIC.to_le_bytes());
        bytes.extend_from_slice(&version.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        if version == STM_VERSION_LEGACY {
            bytes.extend_from_slice(&[0, 0]);
        } else {
            bytes.extend_from_slice(&[color_count, scalar_count]);
        }
        match key_width {
            2 => {
                bytes.extend_from_slice(&(key as u16).to_le_bytes());
                bytes.extend_from_slice(&1u16.to_le_bytes());
            }
            4 => {
                bytes.extend_from_slice(&key.to_le_bytes());
                bytes.extend_from_slice(&0u32.to_le_bytes());
            }
            _ => panic!("unsupported fixture key width"),
        }
        if key_width == 2 {
            bytes.extend_from_slice(&[0, 0]);
        }

        let mut cumulative_bytes = 0usize;
        for column in &columns {
            cumulative_bytes += column.len();
            bytes.extend_from_slice(&u16::try_from(cumulative_bytes / 2).unwrap().to_le_bytes());
        }
        for column in columns {
            bytes.extend_from_slice(&column);
        }
        bytes
    }

    fn half_color(color: [f32; 3]) -> Vec<u8> {
        color
            .into_iter()
            .flat_map(|value| f16::from_f32(value).to_bits().to_le_bytes())
            .collect()
    }

    fn half_scalar(value: f32) -> Vec<u8> {
        f16::from_f32(value).to_bits().to_le_bytes().to_vec()
    }

    fn staining_template_from_entries(
        version: u16,
        color_count: u8,
        scalar_count: u8,
        entries: &[(u32, [[f32; 3]; 3], &[f32])],
    ) -> StainingTemplate {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&STM_MAGIC.to_le_bytes());
        bytes.extend_from_slice(&version.to_le_bytes());
        bytes.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        if version == STM_VERSION_LEGACY {
            bytes.extend_from_slice(&[0, 0]);
        } else {
            bytes.extend_from_slice(&[color_count, scalar_count]);
        }
        for &(key, _, _) in entries {
            bytes.extend_from_slice(&key.to_le_bytes());
        }
        let mut payloads = Vec::with_capacity(entries.len());
        let mut offset_words = 0_u32;
        for &(_, colors, scalars) in entries {
            bytes.extend_from_slice(&offset_words.to_le_bytes());
            let mut cols: Vec<Vec<u8>> = colors.into_iter().map(half_color).collect();
            cols.extend(scalars.iter().copied().map(half_scalar));
            let mut entry_bytes = Vec::new();
            let mut cumulative_bytes = 0usize;
            for col in &cols {
                cumulative_bytes += col.len();
                entry_bytes
                    .extend_from_slice(&u16::try_from(cumulative_bytes / 2).unwrap().to_le_bytes());
            }
            for col in cols {
                entry_bytes.extend_from_slice(&col);
            }
            offset_words += u32::try_from(entry_bytes.len() / 2).unwrap();
            payloads.push(entry_bytes);
        }
        for payload in payloads {
            bytes.extend_from_slice(&payload);
        }
        StainingTemplate::from_bytes(&bytes).expect("parse fixture STM")
    }

    fn dawntrail_dye_row(template: u16, channel: u8) -> ModelDawntrailColorDyeTableRow {
        ModelDawntrailColorDyeTableRow {
            template,
            channel,
            diffuse: false,
            specular: false,
            emissive: false,
            scalar3: false,
            metalness: false,
            roughness: false,
            sheen_rate: false,
            sheen_tint_rate: false,
            sheen_aperture: false,
            anisotropy: false,
            sphere_map_index: false,
            sphere_map_mask: false,
        }
    }
}
