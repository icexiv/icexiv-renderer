//! Immutable material texture uploads on one device. Models keep their textures alive,
//! and the device index holds only weak references.
use super::*;
use crate::assets::{AssetId, store::texture_payload_id};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AtlasKind {
    Tile,
    Detail,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum MaterialTextureKey<I = usize> {
    Mipped {
        index: I,
        semantic: RgbaMipSemantic,
    },
    MippedFallback {
        rgba: [u8; 4],
        semantic: RgbaMipSemantic,
    },
    Rgba {
        index: I,
        format: wgpu::TextureFormat,
    },
    RgbaFallback {
        rgba: [u8; 4],
        format: wgpu::TextureFormat,
    },
    FloatRamp {
        index: I,
        neutral: [u32; 4],
    },
    FloatRampFallback {
        neutral: [u32; 4],
    },
    WaterCaustics { index: I },
    EnvironmentCube { index: Option<I> },
    TileMatrix {
        index: Option<I>,
    },
    Atlas {
        pair: Option<[I; 2]>,
        kind: AtlasKind,
    },
}

impl MaterialTextureKey {
    fn content_key(self, mut content: impl FnMut(usize) -> AssetId) -> MaterialTextureKey<AssetId> {
        use MaterialTextureKey::*;
        match self {
            Mipped { index, semantic } => Mipped {
                index: content(index),
                semantic,
            },
            Rgba { index, format } => Rgba {
                index: content(index),
                format,
            },
            FloatRamp { index, neutral } => FloatRamp {
                index: content(index),
                neutral,
            },
            WaterCaustics { index } => WaterCaustics { index: content(index) },
            EnvironmentCube { index } => EnvironmentCube { index: index.map(&mut content) },
            TileMatrix { index } => TileMatrix {
                index: index.map(content),
            },
            Atlas { pair, kind } => Atlas {
                pair: pair.map(|indices| indices.map(content)),
                kind,
            },
            MippedFallback { rgba, semantic } => MippedFallback { rgba, semantic },
            RgbaFallback { rgba, format } => RgbaFallback { rgba, format },
            FloatRampFallback { neutral } => FloatRampFallback { neutral },
        }
    }
}

pub(crate) struct SharedTexture {
    texture: wgpu::Texture,
    pub(crate) bytes: u64,
}

impl SharedTexture {
    fn new(texture: wgpu::Texture) -> Self {
        let format = texture.format();
        let (block_width, block_height) = format.block_dimensions();
        let block_bytes = u64::from(
            format
                .block_copy_size(None)
                .expect("material textures have a color format"),
        );
        let bytes = (0..texture.mip_level_count())
            .map(|mip| {
                let extent = texture.size().mip_level_size(mip, texture.dimension());
                u64::from(extent.width.div_ceil(block_width))
                    * u64::from(extent.height.div_ceil(block_height))
                    * u64::from(extent.depth_or_array_layers)
                    * block_bytes
            })
            .sum();
        Self { texture, bytes }
    }
}

#[derive(Default)]
pub(crate) struct SharedTextureCache {
    entries: HashMap<MaterialTextureKey<AssetId>, Weak<SharedTexture>>,
    pub(crate) hits: u64,
    pub(crate) misses: u64,
    pub(crate) uploaded_bytes: u64,
}

impl SharedTextureCache {
    pub(crate) fn live_usage(&self) -> (u64, u64) {
        self.entries
            .values()
            .filter_map(Weak::upgrade)
            .fold((0, 0), |(count, bytes), t| (count + 1, bytes + t.bytes))
    }

    pub(crate) fn prune(&mut self) {
        self.entries.retain(|_, t| t.strong_count() > 0);
        let live = self.entries.len();
        if self.entries.capacity() > 4 * live.max(16) {
            self.entries.shrink_to(2 * live);
        }
    }
}

pub(crate) struct MaterialTextureCache<'a> {
    shared: &'a mut SharedTextureCache,
    precomputed: Option<&'a [AssetId]>,
    digests: HashMap<usize, AssetId>,
    local: HashMap<MaterialTextureKey, Arc<SharedTexture>>,
}

impl<'a> MaterialTextureCache<'a> {
    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn new(shared: &'a mut SharedTextureCache) -> Self {
        Self::new_with_digests(shared, None)
    }

    pub(crate) fn new_with_digests(
        shared: &'a mut SharedTextureCache,
        precomputed: Option<&'a [AssetId]>,
    ) -> Self {
        shared.prune();
        Self {
            shared,
            precomputed,
            digests: HashMap::new(),
            local: HashMap::new(),
        }
    }

    pub(crate) fn finish(self) -> Vec<Arc<SharedTexture>> {
        let mut seen = HashSet::new();
        self.local
            .into_values()
            .filter(|t| seen.insert(Arc::as_ptr(t)))
            .collect()
    }
}

pub(crate) fn cached_material_texture<'a>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    textures: &[ModelTexture],
    cache: &'a mut MaterialTextureCache,
    key: MaterialTextureKey,
    label: &str,
) -> &'a wgpu::Texture {
    let entry = cache.local.entry(key).or_insert_with(|| {
        let content = key.content_key(|index| {
            if let Some(id) = cache.precomputed.and_then(|ids| ids.get(index)).copied() {
                return id;
            }
            *cache
                .digests
                .entry(index)
                .or_insert_with(|| texture_payload_id(&textures[index]))
        });
        if let Some(existing) = cache.shared.entries.get(&content).and_then(Weak::upgrade) {
            cache.shared.hits += 1;
            return existing;
        }
        let texture = match key {
            MaterialTextureKey::Mipped { index, semantic } => {
                create_mipped_model_texture(device, queue, label, &textures[index], semantic)
            }
            MaterialTextureKey::MippedFallback { rgba, semantic } => {
                create_mipped_rgba_texture(device, queue, label, 1, 1, &rgba, semantic)
            }
            MaterialTextureKey::Rgba { index, format } => {
                create_unmipped_model_texture(device, queue, label, &textures[index], format)
            }
            MaterialTextureKey::RgbaFallback { rgba, format } => {
                create_rgba_texture(device, queue, label, 1, 1, &rgba, format)
            }
            MaterialTextureKey::FloatRamp { index, neutral } => create_float_ramp_texture(
                device,
                queue,
                label,
                Some(&textures[index]),
                neutral.map(f32::from_bits),
            ),
            MaterialTextureKey::FloatRampFallback { neutral } => {
                create_float_ramp_texture(device, queue, label, None, neutral.map(f32::from_bits))
            }
            MaterialTextureKey::WaterCaustics { index } => {
                let volume = &textures[index];
                device.create_texture_with_data(
                    queue,
                    &wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width: volume.width.into(),
                            height: volume.height.into(),
                            depth_or_array_layers: volume.array_size.into(),
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D3,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    },
                    wgpu::util::TextureDataOrder::MipMajor,
                    &volume.rgba,
                )
            }
            MaterialTextureKey::EnvironmentCube { index } => create_environment_cube(
                device, queue, label, index.map(|i| &textures[i]),
            ),
            MaterialTextureKey::TileMatrix { index } => create_tile_matrix_texture(
                device,
                queue,
                label,
                index.map(|index| &textures[index]),
            ),
            MaterialTextureKey::Atlas { pair, kind } => {
                use RgbaMipSemantic::{LinearData, PackedNormalRg};
                let (a, b, fallback_a, fallback_b) = match kind {
                    AtlasKind::Tile => (
                        PackedNormalRg,
                        LinearData,
                        [128, 128, 255, 255],
                        [255, 128, 255, 255],
                    ),
                    AtlasKind::Detail => (
                        LinearData,
                        PackedNormalRg,
                        [128, 128, 128, 255],
                        [128, 128, 255, 255],
                    ),
                };
                create_array_pair_texture(
                    device,
                    queue,
                    label,
                    pair.map(|[i, j]| (&textures[i], &textures[j])),
                    a,
                    b,
                    fallback_a,
                    fallback_b,
                )
            }
        };
        let resource = Arc::new(SharedTexture::new(texture));
        cache.shared.misses += 1;
        cache.shared.uploaded_bytes += resource.bytes;
        cache
            .shared
            .entries
            .insert(content, Arc::downgrade(&resource));
        resource
    });
    &entry.texture
}

#[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires XIV_ALLOW_GPU_TESTS=1 and native wgpu"]
    fn uploads_share_pixel_payloads_and_respect_semantic_and_atlas_identity() {
        crate::render::test_support::require_gpu_test_opt_in().unwrap();
        pollster::block_on(async {
            let adapter = wgpu::Instance::default()
                .request_adapter(&Default::default())
                .await
                .unwrap();
            let (device, queue) = adapter.request_device(&Default::default()).await.unwrap();
            let make = |path: &str, value: u8| ModelTexture {
                path: path.into(),
                kind: ModelTextureKind::BaseColor,
                cube_mips: Vec::new(),
                texel_layout: Default::default(),
                width: 4,
                height: 8,
                array_size: 2,
                array_layer_height: 4,
                rgba: vec![value; 4 * 8 * 4],
                rgba_f32: None,
                bc: None,
            };
            let normal = make("bg/n.tex", 128);
            let orb = make("bg/o.tex", 64);
            let mut cache = SharedTextureCache::default();
            let upload = |cache: &mut SharedTextureCache,
                          model: &[ModelTexture],
                          key: MaterialTextureKey| {
                let mut local = MaterialTextureCache::new(cache);
                cached_material_texture(
                    &device,
                    &queue,
                    model,
                    &mut local,
                    key,
                    "cross-model sharing",
                );
                local.finish().pop().unwrap()
            };
            let atlas = |first, second| MaterialTextureKey::Atlas {
                pair: Some([first, second]),
                kind: AtlasKind::Tile,
            };
            let map = |semantic| MaterialTextureKey::Mipped { index: 0, semantic };
            let tile = upload(&mut cache, &[normal.clone(), orb.clone()], atlas(0, 1));
            assert_eq!(tile.bytes, (8 * 8 + 4 * 4 + 2 * 2) * 4);
            let mut same = normal.clone();
            same.path = "chara/common/n.tex".into();
            let shared = upload(&mut cache, &[orb.clone(), same.clone()], atlas(1, 0));
            assert!(Arc::ptr_eq(&tile, &shared));
            let swapped = upload(&mut cache, &[orb.clone(), same.clone()], atlas(0, 1));
            assert!(!Arc::ptr_eq(&tile, &swapped));
            let detail = upload(
                &mut cache,
                &[same.clone(), orb.clone()],
                MaterialTextureKey::Atlas {
                    pair: Some([0, 1]),
                    kind: AtlasKind::Detail,
                },
            );
            assert!(!Arc::ptr_eq(&tile, &detail));
            let first = upload(
                &mut cache,
                &[normal.clone()],
                map(RgbaMipSemantic::SrgbColor),
            );
            let duplicate = upload(&mut cache, &[same], map(RgbaMipSemantic::SrgbColor));
            assert!(Arc::ptr_eq(&first, &duplicate));
            let linear = upload(
                &mut cache,
                &[normal.clone()],
                map(RgbaMipSemantic::LinearData),
            );
            assert_ne!(first.texture.format(), linear.texture.format());
            let mut modified = normal;
            modified.rgba[0] ^= 1;
            let changed = upload(&mut cache, &[modified], map(RgbaMipSemantic::SrgbColor));
            assert!(!Arc::ptr_eq(&first, &changed));
            assert_eq!((cache.hits, cache.misses), (2, 6));
            assert_eq!(cache.live_usage().0, 6);
            drop((
                tile, shared, swapped, detail, first, duplicate, linear, changed,
            ));
            assert_eq!(cache.live_usage(), (0, 0));
            cache.prune();
            assert!(cache.entries.is_empty());

            // Cycling through independent scenes leaves at most one just-dropped key.
            for value in 0..128 {
                let texture = make("replacement.tex", value);
                drop(upload(&mut cache, &[texture], map(RgbaMipSemantic::LinearData)));
                assert_eq!(cache.entries.len(), 1);
            }
            cache.prune();
            assert!(cache.entries.is_empty());

            // Precomputed texture payload IDs from Assets hit the exact same cache entries.
            let pre_tex = make("precomputed.tex", 99);
            let pre_ids = [texture_payload_id(&pre_tex)];
            let first = {
                let mut local = MaterialTextureCache::new_with_digests(&mut cache, Some(&pre_ids));
                cached_material_texture(
                    &device,
                    &queue,
                    std::slice::from_ref(&pre_tex),
                    &mut local,
                    map(RgbaMipSemantic::SrgbColor),
                    "precomputed first",
                );
                local.finish().pop().unwrap()
            };
            let second = upload(&mut cache, &[pre_tex], map(RgbaMipSemantic::SrgbColor));
            assert!(Arc::ptr_eq(&first, &second));
            drop((first, second));
            cache.prune();
            assert!(cache.entries.is_empty());
        });
    }
}

#[cfg(test)]
mod identity_tests {
    use super::*;
    use crate::assets::model::{ModelTextureBc, ModelTextureBcFormat, ModelTextureBcMip};

    #[test]
    fn source_identity_tracks_compressed_mips_float_words_and_array_layout() {
        let mut texture = ModelTexture {
            path: "common.tex".into(),
            kind: ModelTextureKind::BaseColor,
            cube_mips: Vec::new(),
            texel_layout: Default::default(),
            width: 4,
            height: 4,
            array_size: 1,
            array_layer_height: 4,
            rgba: Vec::new(),
            rgba_f32: None,
            bc: Some(ModelTextureBc {
                format: ModelTextureBcFormat::Bc1,
                mips: vec![
                    ModelTextureBcMip {
                        width: 4,
                        height: 4,
                        data: vec![1; 8],
                    },
                    ModelTextureBcMip {
                        width: 2,
                        height: 2,
                        data: vec![2; 8],
                    },
                ],
            }),
        };
        let original = texture_payload_id(&texture);
        texture.path = "copy.tex".into();
        texture.kind = ModelTextureKind::TileOrbArray;
        assert_eq!(texture_payload_id(&texture), original);
        texture.bc.as_mut().unwrap().mips[1].data[0] += 1;
        assert_ne!(texture_payload_id(&texture), original);
        let old = texture_payload_id(&texture);
        texture.rgba_f32 = Some(vec![[0.25; 4]]);
        assert_ne!(texture_payload_id(&texture), old);
        let old = texture_payload_id(&texture);
        texture.array_size = 2;
        texture.array_layer_height = 2;
        assert_ne!(texture_payload_id(&texture), old);
    }
}
