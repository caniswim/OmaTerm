use super::{Scene, atlas::AtlasError, bind};
use crate::{model::Frame, motion::Motion};
use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ParticleVertex {
    trajectory: [f32; 4],
    glyph: [f32; 4],
    uv: [f32; 4],
    fg: [f32; 4],
    birth: u32,
    effect: u32,
    kind: u32,
    life: f32,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    viewport: [f32; 2],
    time_ms: u32,
    scale: f32,
    accent: [f32; 4],
    dim: [f32; 4],
}

pub(super) struct Particles {
    pub pipeline: wgpu::RenderPipeline,
    pub bind: wgpu::BindGroup,
    pub uniforms: wgpu::Buffer,
    vertices: wgpu::Buffer,
    items: Vec<ParticleVertex>,
}

fn linear(rgb: [u8; 3]) -> [f32; 4] {
    let [r, g, b] = rgb.map(|v| {
        let x = f32::from(v) / 255.;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    });
    [r, g, b, 1.]
}

impl Particles {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        atlas: &super::Atlas,
        sampler: &wgpu::Sampler,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Metalterm deletion effects"),
            source: wgpu::ShaderSource::Wgsl(include_str!("decay.wgsl").into()),
        });
        let constants = [("encoded_output", if format.is_srgb() { 0. } else { 1. })];
        let compile = wgpu::PipelineCompilationOptions {
            constants: &constants,
            ..Default::default()
        };
        let pipeline=device.create_render_pipeline(&wgpu::RenderPipelineDescriptor{
            label:Some("deletion instances"),layout:None,
            vertex:wgpu::VertexState{module:&shader,entry_point:Some("vs"),compilation_options:compile.clone(),
                buffers:&[wgpu::VertexBufferLayout{array_stride:size_of::<ParticleVertex>() as u64, step_mode:wgpu::VertexStepMode::Instance,
                attributes:&wgpu::vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4,3=>Float32x4,4=>Uint32,5=>Uint32,6=>Uint32,7=>Float32]}]},
            primitive:wgpu::PrimitiveState{topology:wgpu::PrimitiveTopology::TriangleStrip,..Default::default()}, depth_stencil:None,multisample:Default::default(),
            fragment:Some(wgpu::FragmentState{module:&shader,entry_point:Some("fs"),compilation_options:compile.clone(),
                targets:&[Some(wgpu::ColorTargetState{format,blend:Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask:wgpu::ColorWrites::ALL})]}),
            multiview_mask:None,cache:None,
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("deletion clock and palette"),
            size: size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = bind(device, &pipeline, atlas, sampler, &uniforms);
        Self {
            pipeline,
            bind,
            uniforms,
            vertices: Scene::buffer(device, 256),
            items: vec![],
        }
    }
    pub fn encode(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.items.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.draw(0..4, 0..self.items.len() as u32);
    }
}

impl Scene {
    pub(super) fn prepare_particles(&mut self, m: &Motion, t: u32) -> Result<(), AtlasError> {
        let particles = &mut self.particles;
        particles.items.clear();
        let shift = m.particle_feed_shift();
        for p in m.particles() {
            if p.life <= 1.45 * t.wrapping_sub(p.birth_ms) as f32 * 0.001 {
                continue;
            }
            let scalar = Motion::particle_glyph(p);
            let g = if let Some((ch, bucket)) = scalar {
                let mut scratch = [0; 4];
                self.atlas.glyph(
                    &self.font,
                    &self.queue,
                    ch.encode_utf8(&mut scratch),
                    0,
                    bucket,
                )?
            } else {
                Default::default()
            };
            let [r, gc, b, _] = p.colour;
            let mut y = p.origin[1] + if p.rides_feed() { shift } else { 0. };
            if scalar.is_some() || p.effect & 255 != 12 {
                y += self.font.metrics[2];
            }
            particles.items.push(ParticleVertex {
                trajectory: [p.origin[0], y, p.velocity[0], p.velocity[1]],
                glyph: [g.offset[0], g.offset[1], g.size[0], g.size[1]],
                uv: g.uv,
                fg: linear([r as u8, gc as u8, b as u8]),
                kind: if scalar.is_none() {
                    0
                } else if g.color {
                    3
                } else {
                    2
                },
                effect: p.effect,
                birth: p.birth_ms,
                life: p.life,
            });
        }
        Ok(())
    }

    pub(super) fn upload_particles(&mut self, size: [u32; 2], f: &Frame, m: &Motion, t: u32) {
        if self.particles.items.is_empty() {
            return;
        }
        let mut accent = linear(f.accent);
        accent[3] = m.intensity().min(1.4);
        let uniforms = Uniforms {
            viewport: size.map(|v| v as f32),
            time_ms: t,
            scale: m.device_scale(),
            accent,
            dim: linear(f.dim),
        };
        self.queue
            .write_buffer(&self.particles.uniforms, 0, bytemuck::bytes_of(&uniforms));
        let bytes = bytemuck::cast_slice(&self.particles.items);
        if bytes.len() as u64 > self.particles.vertices.size() {
            self.particles.vertices =
                Scene::buffer(&self.device, (bytes.len() as u64).next_power_of_two());
        }
        self.queue.write_buffer(&self.particles.vertices, 0, bytes);
    }
}
