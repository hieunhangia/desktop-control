use avatar_wgpu::{AvatarPipelineConfig, AvatarRenderPipeline};
pub use avatar_wgpu::{AvatarRenderInput, select_surface_format, select_transparent_alpha_mode};
use desktop_ui::renderer::BackgroundRenderPass;
pub use desktop_ui::renderer::NativeRenderer;

pub fn create_avatar_pipeline(renderer: &NativeRenderer) -> AvatarRenderPipeline {
    let ssaa_override = match std::env::var("GEHIHI_VRM_SSAA").ok().as_deref().map(str::trim) {
        Some("1") => Some(1),
        Some("2") => Some(2),
        _ => None,
    };
    AvatarRenderPipeline::new(
        renderer.device(),
        renderer.queue(),
        AvatarPipelineConfig {
            surface_format: renderer.surface_format(),
            ssaa_override,
            post_multiplied: renderer.alpha_mode() == wgpu::CompositeAlphaMode::PostMultiplied,
        },
    )
}

pub struct AvatarBackgroundPass<'a> {
    pub pipeline: &'a mut AvatarRenderPipeline,
    pub input: AvatarRenderInput<'a>,
}

impl BackgroundRenderPass for AvatarBackgroundPass<'_> {
    fn prepare_and_render_offscreen(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        surface_size: [u32; 2],
        pixels_per_point: f32,
    ) {
        let model = self.input.model;
        self.pipeline
            .prepare(device, queue, self.input, surface_size, pixels_per_point);
        self.pipeline.render_offscreen(encoder, model);
    }

    fn render_into_main_pass(&self, render_pass: &mut wgpu::RenderPass<'_>) {
        self.pipeline.render_blit(render_pass);
    }
}
