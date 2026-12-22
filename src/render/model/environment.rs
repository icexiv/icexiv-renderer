//! Optional retail sky assets. This layout is used only by the sky draw.
use super::*;
use crate::assets::{
    AsyncResource, Resource, SyncResource, texture_decode::decode_tex_bytes_rgba_with_layout,
};
use crate::scene::world_environment::WeatherLighting;

pub(super) struct SkyTextures {
    pub(super) ids: [u32; 2],
    pub(super) group: wgpu::BindGroup,
    pub(super) layout: wgpu::BindGroupLayout,
}

impl ModelRenderContext {
    /// Load the layers for a sampled ENVB key. Missing assets select the procedural sky.
    pub fn load_weather_sky(
        &mut self,
        source: &mut impl Resource,
        sample: WeatherLighting,
    ) -> bool {
        crate::assets::resource::block_on_ready(
            self.load_weather_sky_async(&SyncResource::new(source), sample),
        )
    }

    pub async fn load_weather_sky_async(
        &mut self,
        source: &impl AsyncResource,
        sample: WeatherLighting,
    ) -> bool {
        if self
            .gpu
            .sky_textures
            .as_ref()
            .is_some_and(|s| s.ids == sample.cloud_ids)
        {
            return true;
        }
        self.gpu.sky_textures = self.read_sky(source, sample.cloud_ids).await;
        self.gpu.sky_textures.is_some()
    }

    async fn read_sky(&self, source: &impl AsyncResource, ids: [u32; 2]) -> Option<SkyTextures> {
        let mut views = Vec::new();
        let top = format!("bgcommon/nature/cloud/texture/cloud_{:03}.tex", ids[0]);
        let side = format!("bgcommon/nature/cloud/texture/cloudside_{:03}.tex", ids[1]);
        for path in [
            top,
            side,
            "bgcommon/nature/star/texture/star1.tex".into(),
            "bgcommon/nature/moon/texture/moon.tex".into(),
        ] {
            if views.len() < 2 && ids[views.len()] == 0 {
                views.push(None);
                continue;
            }
            let data = decode_tex_bytes_rgba_with_layout(&source.read(&path).await.ok()?)?;
            if data.array_size != 1
                || u32::from(data.width.max(data.height))
                    > self.gpu.device.limits().max_texture_dimension_2d
            {
                return None;
            }
            let texture = self.gpu.device.create_texture_with_data(
                &self.gpu.queue,
                &wgpu::TextureDescriptor {
                    label: Some(&path),
                    size: wgpu::Extent3d {
                        width: data.width.into(),
                        height: data.height.into(),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: if views.len() >= 2 {
                        wgpu::TextureFormat::Rgba8UnormSrgb
                    } else {
                        wgpu::TextureFormat::Rgba8Unorm
                    },
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::MipMajor,
                &data.rgba,
            );
            views.push(Some(texture.create_view(&Default::default())));
        }
        let sampler = self.gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        // Reuse the four 2D bindings in main.wesl with a sky-only layout.
        let slots = [1, 2, 3, 4];
        let entries = sky_entries();
        let layout = self
            .gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("sky textures"),
                entries: &entries,
            });
        let mut bindings = views
            .iter()
            .enumerate()
            .map(|(i, v)| wgpu::BindGroupEntry {
                binding: slots[i],
                resource: wgpu::BindingResource::TextureView(
                    v.as_ref().unwrap_or_else(|| views[2].as_ref().unwrap()),
                ),
            })
            .collect::<Vec<_>>();
        bindings.push(wgpu::BindGroupEntry {
            binding: 18,
            resource: wgpu::BindingResource::Sampler(&sampler),
        });
        let group = self
            .gpu
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sky textures"),
                layout: &layout,
                entries: &bindings,
            });
        Some(SkyTextures { ids, layout, group })
    }

    pub(super) fn sky_layers(&self, options: ModelRenderOptions) -> Option<&SkyTextures> {
        let weather = options.weather?;
        self.gpu
            .sky_textures
            .as_ref()
            .filter(|s| s.ids == weather.cloud_ids)
    }
}

pub(super) fn sky_entries() -> Vec<wgpu::BindGroupLayoutEntry> {
    let slots = [1, 2, 3, 4];
    let mut entries = slots
        .into_iter()
        .map(vfx_scene_texture_layout_entry)
        .collect::<Vec<_>>();
    entries.push(wgpu::BindGroupLayoutEntry {
        binding: 18,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    });
    entries
}
