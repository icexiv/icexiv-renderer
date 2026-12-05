use anyhow::Result;
use icexiv_renderer::prelude::{Assets, Camera, ModelRenderOptions, RenderFrame, Renderer, Scene};

pub struct Viewport<'a> {
    pub scene: Scene,
    pub assets: Assets,
    pub renderer: Renderer,
    pub target: &'a wgpu::TextureView,
    pub size: [u32; 2],
}

impl Viewport<'_> {
    pub fn draw(
        &mut self,
        yaw: f32,
        pitch: f32,
        zoom: f32,
        delta: f64,
        effects: bool,
    ) -> Result<()> {
        let frame = RenderFrame {
            camera: Camera {
                yaw,
                pitch,
                zoom,
                ..Default::default()
            },
            viewport: self.size,
            options: ModelRenderOptions {
                vfx_enabled: effects,
                ..Default::default()
            },
        };
        self.renderer
            .step_and_render(self.target, &mut self.scene, &self.assets, frame, delta)?;
        Ok(())
    }
}
