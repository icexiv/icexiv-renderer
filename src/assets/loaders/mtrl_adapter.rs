//! Adapter converting `icexiv_data::mtrl::Mtrl` into the loader's material & color-table types.
use icexiv_data::mtrl::{ColorLayout, ColorRow, Constant, DyeRow, Error, Mtrl};

#[derive(Debug, Clone, Copy)]
pub(crate) struct MaterialShaderKey {
    pub category: u32,
    pub value: u32,
}

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub(crate) struct DawntrailColorTableRow {
    pub diffuse_color: [f32; 3],
    pub unknown1: f32,
    pub specular_color: [f32; 3],
    pub unknown2: f32,
    pub emissive_color: [f32; 3],
    pub unknown3: f32,
    pub sheen_rate: f32,
    pub sheen_tint: f32,
    pub sheen_aperture: f32,
    pub unknown4: f32,
    pub roughness: f32,
    pub unknown5: f32,
    pub metalness: f32,
    pub anisotropy: f32,
    pub unknown6: f32,
    pub sphere_mask: f32,
    pub unknown7: f32,
    pub unknown8: f32,
    pub shader_index: u16,
    pub tile_set: u16,
    pub tile_alpha: f32,
    pub sphere_index: u16,
    pub material_repeat: [f32; 2],
    pub material_skew: [f32; 2],
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct LegacyColorTableRow {
    pub diffuse_color: [f32; 3],
    pub specular_strength: f32,
    pub specular_color: [f32; 3],
    pub gloss_strength: f32,
    pub emissive_color: [f32; 3],
    pub tile_set: u16,
    pub material_repeat_x: f32,
    pub material_skew: [f32; 2],
    pub material_repeat_y: f32,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct LegacyColorTableData {
    pub rows: Vec<LegacyColorTableRow>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct DawntrailColorTableData {
    pub rows: Vec<DawntrailColorTableRow>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct OpaqueColorTableData;

#[derive(Debug, Clone)]
pub(crate) enum ParsedColorTable {
    LegacyColorTable(LegacyColorTableData),
    DawntrailColorTable(DawntrailColorTableData),
    OpaqueColorTable(OpaqueColorTableData),
}

#[derive(Debug, Clone)]
pub(crate) struct LegacyColorDyeTableRow {
    pub template: u16,
    pub diffuse: bool,
    pub specular: bool,
    pub emissive: bool,
    pub gloss: bool,
    pub specular_strength: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct DawntrailColorDyeTableRow {
    pub template: u16,
    pub channel: u8,
    pub diffuse: bool,
    pub specular: bool,
    pub emissive: bool,
    pub scalar3: bool,
    pub metalness: bool,
    pub roughness: bool,
    pub sheen_rate: bool,
    pub sheen_tint_rate: bool,
    pub sheen_aperture: bool,
    pub anisotropy: bool,
    pub sphere_map_index: bool,
    pub sphere_map_mask: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct LegacyColorDyeTableData {
    pub rows: Vec<LegacyColorDyeTableRow>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct DawntrailColorDyeTableData {
    pub rows: Vec<DawntrailColorDyeTableRow>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct OpaqueColorDyeTableData;

#[derive(Debug, Clone)]
pub(crate) enum ParsedColorDyeTable {
    LegacyColorDyeTable(LegacyColorDyeTableData),
    DawntrailColorDyeTable(DawntrailColorDyeTableData),
    #[allow(dead_code)]
    OpaqueColorDyeTable(OpaqueColorDyeTableData),
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedMaterial {
    pub shader_package_name: String,
    pub texture_paths: Vec<String>,
    pub shader_keys: Vec<MaterialShaderKey>,
    pub constants: Vec<Constant>,
    pub color_table: Option<ParsedColorTable>,
    pub color_dye_table: Option<ParsedColorDyeTable>,
}

impl ParsedMaterial {
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let mtrl = Mtrl::parse(bytes)?;
        let shader_package_name = String::from_utf8_lossy(mtrl.shader_package()?).into_owned();

        let mut texture_paths = Vec::with_capacity(mtrl.texture_count());
        for i in 0..mtrl.texture_count() {
            let tex = mtrl.texture(i)?;
            texture_paths.push(String::from_utf8_lossy(tex.path).into_owned());
        }

        let mut shader_keys = Vec::with_capacity(mtrl.key_count());
        for i in 0..mtrl.key_count() {
            let key = mtrl.shader_key(i)?;
            shader_keys.push(MaterialShaderKey {
                category: key.id,
                value: key.value,
            });
        }

        let mut constants = Vec::with_capacity(mtrl.constant_count());
        for i in 0..mtrl.constant_count() {
            constants.push(mtrl.constant(i)?);
        }

        let (color_table, color_dye_table) = match mtrl.color_table() {
            Ok(None) => (None, None),
            Ok(Some(table)) => match table.layout() {
                ColorLayout::Legacy => {
                    let mut rows = Vec::with_capacity(table.row_count());
                    for i in 0..table.row_count() {
                        rows.push(legacy_color_row(table.row(i)?)?);
                    }
                    let dye = if table.has_dye() {
                        let mut dye_rows = Vec::with_capacity(table.row_count());
                        for i in 0..table.row_count() {
                            if let Some(d) = table.dye_row(i)? {
                                dye_rows.push(legacy_dye_row(d));
                            }
                        }
                        Some(ParsedColorDyeTable::LegacyColorDyeTable(
                            LegacyColorDyeTableData { rows: dye_rows },
                        ))
                    } else {
                        None
                    };
                    (
                        Some(ParsedColorTable::LegacyColorTable(LegacyColorTableData {
                            rows,
                        })),
                        dye,
                    )
                }
                ColorLayout::Dawntrail => {
                    let mut rows = Vec::with_capacity(table.row_count());
                    for i in 0..table.row_count() {
                        rows.push(dawntrail_color_row(table.row(i)?)?);
                    }
                    let dye = if table.has_dye() {
                        let mut dye_rows = Vec::with_capacity(table.row_count());
                        for i in 0..table.row_count() {
                            if let Some(d) = table.dye_row(i)? {
                                dye_rows.push(dawntrail_dye_row(d));
                            }
                        }
                        Some(ParsedColorDyeTable::DawntrailColorDyeTable(
                            DawntrailColorDyeTableData { rows: dye_rows },
                        ))
                    } else {
                        None
                    };
                    (
                        Some(ParsedColorTable::DawntrailColorTable(
                            DawntrailColorTableData { rows },
                        )),
                        dye,
                    )
                }
            },
            Err(Error::UnsupportedDatasetSize(_) | Error::UnsupportedColorTableLayout { .. }) => (
                Some(ParsedColorTable::OpaqueColorTable(OpaqueColorTableData)),
                None,
            ),
            Err(err) => return Err(err),
        };

        Ok(Self {
            shader_package_name,
            texture_paths,
            shader_keys,
            constants,
            color_table,
            color_dye_table,
        })
    }
}

fn legacy_color_row(row: ColorRow<'_>) -> Result<LegacyColorTableRow, Error> {
    let v = row.values();
    Ok(LegacyColorTableRow {
        diffuse_color: [v[0], v[1], v[2]],
        specular_strength: v[3],
        specular_color: [v[4], v[5], v[6]],
        gloss_strength: v[7],
        emissive_color: [v[8], v[9], v[10]],
        tile_set: row.half_bits(11)?,
        material_repeat_x: v[12],
        material_skew: [v[13], v[14]],
        material_repeat_y: v[15],
    })
}

fn dawntrail_color_row(row: ColorRow<'_>) -> Result<DawntrailColorTableRow, Error> {
    let v = row.values();
    Ok(DawntrailColorTableRow {
        diffuse_color: [v[0], v[1], v[2]],
        unknown1: v[3],
        specular_color: [v[4], v[5], v[6]],
        unknown2: v[7],
        emissive_color: [v[8], v[9], v[10]],
        unknown3: v[11],
        sheen_rate: v[12],
        sheen_tint: v[13],
        sheen_aperture: v[14],
        unknown4: v[15],
        roughness: v[16],
        unknown5: v[17],
        metalness: v[18],
        anisotropy: v[19],
        unknown6: v[20],
        sphere_mask: v[21],
        unknown7: v[22],
        unknown8: v[23],
        shader_index: row.half_bits(24)?,
        tile_set: row.half_bits(25)?,
        tile_alpha: v[26],
        sphere_index: row.half_bits(27)?,
        material_repeat: [v[28], v[29]],
        material_skew: [v[30], v[31]],
    })
}

fn legacy_dye_row(dye: DyeRow) -> LegacyColorDyeTableRow {
    let flags = dye.flags();
    LegacyColorDyeTableRow {
        template: dye.template(),
        diffuse: (flags & 0x01) != 0,
        specular: (flags & 0x02) != 0,
        emissive: (flags & 0x04) != 0,
        gloss: (flags & 0x08) != 0,
        specular_strength: (flags & 0x10) != 0,
    }
}

fn dawntrail_dye_row(dye: DyeRow) -> DawntrailColorDyeTableRow {
    let flags = dye.flags();
    DawntrailColorDyeTableRow {
        template: dye.template(),
        channel: dye.channel().unwrap_or(0),
        diffuse: (flags & 0x0001) != 0,
        specular: (flags & 0x0002) != 0,
        emissive: (flags & 0x0004) != 0,
        scalar3: (flags & 0x0008) != 0,
        metalness: (flags & 0x0010) != 0,
        roughness: (flags & 0x0020) != 0,
        sheen_rate: (flags & 0x0040) != 0,
        sheen_tint_rate: (flags & 0x0080) != 0,
        sheen_aperture: (flags & 0x0100) != 0,
        anisotropy: (flags & 0x0200) != 0,
        sphere_map_index: (flags & 0x0400) != 0,
        sphere_map_mask: (flags & 0x0800) != 0,
    }
}
