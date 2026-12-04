mod atlas;
#[allow(dead_code)]
mod boxdraw;
mod particles;
use crate::model::{Cell, Frame};
use crate::motion::Motion;
use atlas::{Atlas, AtlasError, Font};
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Quad {
    rect: [f32; 4],
    uv: [f32; 4],
    tint: [f32; 4],
    heat: f32,
    kind: u32,
}
impl Quad {
    fn solid(rect: [f32; 4], rgb: [u8; 3], alpha: f32) -> Self {
        let [r, g, b] = rgb.map(|x| f32::from(x) / 255.0);
        Self {
            rect,
            uv: [0.0; 4],
            tint: [r, g, b, alpha],
            heat: 0.0,
            kind: 0,
        }
    }
}

fn instance() -> wgpu::Instance {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = wgpu::Backends::VULKAN;
    wgpu::Instance::new(descriptor)
}

fn device(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'_>>,
) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), String> {
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: surface,
        ..Default::default()
    }))
    .map_err(|e| format!("Vulkan adapter: {e}"))?;
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .map_err(|e| format!("Vulkan device: {e}"))?;
    Ok((adapter, device, queue))
}

/// Stable rows usually leave only a small suffix (the cursor or current input)
/// to upload. Comparing blocks uses bulk byte comparison and keeps all writes
/// four-byte aligned. Old tail bytes are harmless beyond the new instance count.
fn changed_bytes(old: &[u8], new: &[u8]) -> Option<std::ops::Range<usize>> {
    const BLOCK: usize = 256;
    let common = old.len().min(new.len());
    let prefix = old[..common]
        .chunks(BLOCK)
        .zip(new[..common].chunks(BLOCK))
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len())
        .sum::<usize>();
    if prefix == new.len() {
        return None;
    }
    let mut end = new.len();
    if old.len() >= new.len() {
        let suffix = old[prefix..end]
            .rchunks(BLOCK)
            .zip(new[prefix..end].rchunks(BLOCK))
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len())
            .sum::<usize>();
        end -= suffix;
    }
    Some(prefix..end)
}

fn content_bounds((width, height): (u32, u32), scale: f32) -> (u32, u32, u32, u32) {
    let left = ((16. * scale).round() as u32).min(width.saturating_sub(1) / 2);
    let top = ((10. * scale).round() as u32).min(height.saturating_sub(1) / 2);
    (left, top, width - 2 * left, height - 2 * top)
}

pub struct Gpu {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    view_format: wgpu::TextureFormat,
    scene: Scene,
}

impl Gpu {
    /// # Safety
    /// The display and window in target must remain alive until this object is dropped.
    pub unsafe fn new(
        target: wgpu::SurfaceTargetUnsafe,
        width: u32,
        height: u32,
        font_path: &str,
        font_px: f32,
        background_alpha: f32,
        transparent: bool,
    ) -> Result<Self, String> {
        let instance = instance();
        let surface =
            unsafe { instance.create_surface_unsafe(target) }.map_err(|e| e.to_string())?;
        let (adapter, device, queue) = device(&instance, Some(&surface))?;
        let mut config = surface
            .get_default_config(&adapter, width.max(1), height.max(1))
            .ok_or("no compatible Vulkan swapchain")?;
        let capabilities = surface.get_capabilities(&adapter);
        config.format = capabilities
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
            .ok_or("surface has no sRGB swapchain format")?;
        let view_format = if transparent {
            config.alpha_mode = [
                wgpu::CompositeAlphaMode::PreMultiplied,
                wgpu::CompositeAlphaMode::Inherit,
            ]
            .into_iter()
            .find(|mode| capabilities.alpha_modes.contains(mode))
            .ok_or("Vulkan Wayland surface does not support premultiplied alpha")?;
            let unorm = config.format.remove_srgb_suffix();
            if capabilities.formats.contains(&unorm) {
                config.format = unorm;
            } else {
                config.view_formats.push(unorm);
            }
            unorm
        } else {
            config.format
        };
        config.present_mode = if capabilities
            .present_modes
            .contains(&wgpu::PresentMode::Mailbox)
        {
            wgpu::PresentMode::Mailbox
        } else {
            wgpu::PresentMode::Fifo
        };
        config.desired_maximum_frame_latency = 1;
        surface.configure(&device, &config);
        let mut scene = Scene::new(device, queue, view_format, font_path, font_px)?;
        scene.background_alpha = if transparent {
            background_alpha.clamp(0., 1.)
        } else {
            1.
        };
        Ok(Self {
            surface,
            view_format,
            config,
            scene,
        })
    }

    pub fn set_background_alpha(&mut self, alpha: f32) {
        if self.scene.backgrounds.is_some() {
            self.scene.background_alpha = alpha.clamp(0.0, 1.0);
        }
    }

    pub fn can_replace_frame(&self) -> bool {
        self.config.present_mode == wgpu::PresentMode::Mailbox
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 || (width, height) == (self.config.width, self.config.height) {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.scene.device, &self.config);
    }
    pub fn content_bounds(&self, size: (u32, u32)) -> (u32, u32, u32, u32) {
        if let Some([x, y]) = self.scene.font.foot_padding {
            let scale = self.scene.scale;
            let (w, h) = size;
            let (cw, ch) = self.cell_size();
            let min_w = (scale * (cw / scale).ceil()).round() as u32;
            let min_h = (scale * (ch / scale).ceil()).round() as u32;
            let left = ((x as f32 * scale) as u32).min(w.saturating_sub(min_w) / 2);
            let top = ((y as f32 * scale) as u32).min(h.saturating_sub(min_h) / 2);
            return (left, top, w - 2 * left, h - 2 * top);
        }
        content_bounds(size, self.scene.scale)
    }

    pub fn cell_size(&self) -> (f32, f32) {
        (self.scene.font.metrics[0], self.scene.font.metrics[1])
    }

    pub fn set_line_height(&mut self, factor: f32) {
        if self.scene.line_height == factor {
            return;
        }
        self.scene.line_height = factor;
        self.scene.font.set_line_height(factor);
        self.scene.reset_atlas(1024);
    }
    pub fn set_scale(&mut self, scale: f32) {
        self.scene.scale = scale.max(0.25);
    }
    pub fn set_foot_font(
        &mut self,
        family: &str,
        points: f32,
        dpi: f32,
        pad: [u32; 2],
    ) -> Result<(), String> {
        self.scene.font = Font::foot(family, points * self.scene.scale, dpi, pad)?;
        self.scene.reset_atlas(1024);
        Ok(())
    }
    pub fn set_font_size(&mut self, px: f32) -> Result<(), String> {
        self.scene.font = Font::open(&self.scene.font_path, px)?;
        self.scene.font.set_line_height(self.scene.line_height);
        self.scene.reset_atlas(1024);
        Ok(())
    }

    pub fn render(
        &mut self,
        frame: &Frame,
        motion: &Motion,
        now_ms: u32,
        before_present: impl FnOnce(),
    ) -> Result<bool, String> {
        use wgpu::CurrentSurfaceTexture::*;
        let mut acquisition = self.surface.get_current_texture();
        if matches!(acquisition, Outdated) {
            self.surface.configure(&self.scene.device, &self.config);
            acquisition = self.surface.get_current_texture();
        }
        let (image, suboptimal) = match acquisition {
            Success(t) => (t, false),
            Suboptimal(t) => (t, true),
            Timeout | Occluded | Outdated => return Ok(false),
            Lost | Validation => return Err(format!("Vulkan surface: {acquisition:?}")),
        };
        let bounds = self.content_bounds((image.texture.width(), image.texture.height()));
        self.scene.draw_in(
            &image.texture.create_view(&wgpu::TextureViewDescriptor {
                format: Some(self.view_format),
                ..Default::default()
            }),
            bounds,
            frame,
            motion,
            now_ms,
        )?;
        before_present();
        image.present();
        if suboptimal {
            self.surface.configure(&self.scene.device, &self.config);
        }
        Ok(true)
    }
}

/// One row's stationary background, glyph and rule quads in pass order. These
/// offsets refer to this row's own vector, independently of neighbouring rows.
#[derive(Default)]
struct CachedRow {
    version: Option<u64>,
    blinks: bool,
    ink_on: bool,
    background_end: usize,
    glyph_end: usize,
    quads: Vec<Quad>,
    local_y: Vec<f32>,
    positioned_at: Option<usize>,
}

impl CachedRow {
    fn store(&mut self, background: &[Quad], glyphs: &[Quad], rules: &[Quad]) {
        self.quads.clear();
        self.quads.extend_from_slice(background);
        self.background_end = self.quads.len();
        self.quads.extend_from_slice(glyphs);
        self.glyph_end = self.quads.len();
        self.quads.extend_from_slice(rules);
        self.local_y.clear();
        self.local_y.extend(self.quads.iter().map(|q| q.rect[1]));
        self.positioned_at = None;
    }
    fn position_at(&mut self, row: usize, cell_height: f32) {
        if self.positioned_at != Some(row) {
            let y = row as f32 * cell_height;
            // Rebase from local coordinates, so repeated scrolls cannot
            // accumulate rounding on font-derived underline positions.
            for (quad, local) in self.quads.iter_mut().zip(&self.local_y) {
                quad.rect[1] = y + local;
            }
            self.positioned_at = Some(row);
        }
    }
}

struct Scene {
    device: wgpu::Device,
    queue: wgpu::Queue,
    atlas: Atlas,
    font: Font,
    font_path: String,
    scale: f32,
    line_height: f32,
    cursor_start: u32,
    grid_scroll: f32,
    background_alpha: f32,
    background_end: u32,
    backgrounds: Option<(wgpu::RenderPipeline, wgpu::BindGroup)>,
    particles: particles::Particles,
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    sampler: wgpu::Sampler,
    viewport: wgpu::Buffer,
    vertices: wgpu::Buffer,
    quads: Vec<Quad>,
    previous_quads: Vec<Quad>,
    cached_layout: Option<(usize, usize, [u8; 3])>,
    cached_first_line: i128,
    cached_rows: Vec<CachedRow>,
    #[cfg(test)]
    rebuilt_rows: usize,
    echo: Option<Quad>,
    glyphs: Vec<Quad>,
    rules: Vec<Quad>,
}

fn bind(
    device: &wgpu::Device,
    pipeline: &wgpu::RenderPipeline,
    atlas: &Atlas,
    sampler: &wgpu::Sampler,
    viewport: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("terminal text resources"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &atlas.texture.create_view(&Default::default()),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: viewport.as_entire_binding(),
            },
        ],
    })
}

impl Scene {
    fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        font_path: &str,
        font_px: f32,
    ) -> Result<Self, String> {
        let font = Font::open(font_path, font_px)?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("terminal cells"),
            source: wgpu::ShaderSource::Wgsl(include_str!("gpu/cell.wgsl").into()),
        });
        let encoded = !format.is_srgb();
        // A native Wayland ARGB buffer stores premultiplied sRGB bytes. Blend
        // directly into its UNORM view. Opaque Metal scenes retain linear blend.
        let pipeline_for = |entry: &str, blend| {
            let constants = [("encoded_output", if encoded { 1. } else { 0. })];
            let compile = wgpu::PipelineCompilationOptions {
                constants: &constants,
                ..Default::default()
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry), layout: None,
                vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"),
                    compilation_options: compile.clone(),
                    buffers: &[wgpu::VertexBufferLayout {array_stride:size_of::<Quad>() as u64,
                        step_mode:wgpu::VertexStepMode::Instance, attributes:&wgpu::vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4,3=>Float32,4=>Uint32]}]},
                primitive: wgpu::PrimitiveState {topology: wgpu::PrimitiveTopology::TriangleStrip,..Default::default()},
                depth_stencil:None, multisample:Default::default(),
                fragment: Some(wgpu::FragmentState {module:&shader,entry_point:Some(entry),
                    compilation_options:compile,targets:&[Some(wgpu::ColorTargetState {format,blend,write_mask:wgpu::ColorWrites::ALL})]}),
                multiview_mask:None,cache:None,
            })
        };
        let pipeline = pipeline_for("fs", Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING));
        let atlas = Atlas::new(&device, 1024);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let viewport = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("viewport pixels"),
            contents: &[0; 16],
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let backgrounds = encoded.then(|| {
            // Cell backgrounds replace the clear pixel. Source-over here would
            // apply alpha a second time to cells with an ANSI background.
            let pipeline = pipeline_for("background", None);
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Wayland cell background alpha"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 2,
                    resource: viewport.as_entire_binding(),
                }],
            });
            (pipeline, bind)
        });
        let bind = bind(&device, &pipeline, &atlas, &sampler, &viewport);
        let vertices = Self::buffer(&device, 256);
        let particles = particles::Particles::new(&device, format, &atlas, &sampler);
        Ok(Self {
            cursor_start: 0,
            grid_scroll: 0.0,
            background_alpha: 1.0,
            background_end: 0,
            backgrounds,
            particles,
            device,
            queue,
            pipeline,
            font,
            font_path: font_path.into(),
            scale: 1.,
            line_height: 1.2,
            atlas,
            sampler,
            viewport,
            bind,
            vertices,
            echo: None,
            previous_quads: Vec::new(),
            cached_layout: None,
            cached_first_line: 0,
            cached_rows: Vec::new(),
            #[cfg(test)]
            rebuilt_rows: 0,
            quads: Vec::new(),
            glyphs: Vec::new(),
            rules: Vec::new(),
        })
    }
    fn buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("instanced terminal quads"),
            size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }
    fn reset_atlas(&mut self, edge: u32) {
        self.cached_rows.clear();
        self.atlas = Atlas::new(&self.device, edge);
        self.bind = bind(
            &self.device,
            &self.pipeline,
            &self.atlas,
            &self.sampler,
            &self.viewport,
        );
        self.particles.bind = bind(
            &self.device,
            &self.particles.pipeline,
            &self.atlas,
            &self.sampler,
            &self.particles.uniforms,
        );
    }

    fn row(
        &mut self,
        row: isize,
        cells: &[Cell],
        frame: &Frame,
        motion: &Motion,
        t: u32,
        scroll: f32,
        live: bool,
    ) -> Result<(), AtlasError> {
        use mt_core::flags;
        #[cfg(test)]
        {
            self.rebuilt_rows += 1;
        }
        let [cw, ch, baseline, underline, strike, thickness, ..] = self.font.metrics;
        let reflow = if live { motion.reflow(t) } else { None };
        let grid_index = |col: usize| row as usize * frame.cols + col;
        // The reference stores one old row per new row, and one old column
        // per new cell. Screen coordinates are eased before subpixel snapping.
        let interpolate = |new: f32, old: Option<&u16>, progress: f32| match old {
            Some(&old) if old != u16::MAX => (old as f32) * (1.0 - progress) + new * progress,
            _ => new,
        };
        let row_pos = reflow.map_or(row as f32, |(_, rows, p)| {
            interpolate(row as f32, rows.get(row as usize), p)
        });
        let y = row_pos * ch + scroll;
        let x_pos = |col| {
            reflow.map_or(col as f32, |(cols, _, p)| {
                interpolate(col as f32, cols.get(grid_index(col)), p)
            }) * cw
        };
        let mut col = 0;
        // While cells settle after a resize their old columns can come from
        // different lines. At rest, batch flat runs into one background rect.
        while col < cells.len() {
            let start = col;
            let bg = cells[col].bg;
            let opaque = self.backgrounds.is_some() && cells[col].opaque_background;
            col += 1;
            if reflow.is_none() {
                while col < cells.len()
                    && cells[col].bg == bg
                    && (self.backgrounds.is_none() || cells[col].opaque_background == opaque)
                {
                    col += 1;
                }
            }
            if bg != frame.bg || opaque {
                let mut background =
                    Quad::solid([x_pos(start), y, (col - start) as f32 * cw, ch], bg, 1.);
                // UVs are unused on solid quads. The background-only shader
                // uses this flag for opaque selections and reversed cells.
                background.uv[0] = f32::from(opaque);
                self.quads.push(background);
            }
        }
        let echo = if live {
            motion
                .echo(t)
                .filter(|(index, _, _)| *index / frame.cols == row as usize)
        } else {
            None
        };
        for (col, cell) in cells.iter().enumerate() {
            let x = x_pos(col);
            if cell.blink && !motion.blink_ink(t) {
                continue;
            }
            let flags = cell.flags;
            let alpha = if flags & flags::DIM != 0 { 0.55 } else { 1.0 };
            if !cell.text.is_empty() && cell.text != " " && flags & flags::WIDE_TRAIL == 0 {
                let third = (x * 3.0).round() as u32;
                let style = ((flags & flags::BOLD != 0) as u8)
                    | (((flags & flags::ITALIC != 0) as u8) << 1);
                let glyph = self.atlas.glyph(
                    &self.font,
                    &self.queue,
                    &cell.text,
                    style,
                    (third % 3) as u8,
                )?;
                let [gw, gh] = glyph.size;
                if gw > 0. && gh > 0. {
                    let mut q = Quad::solid(
                        [
                            (third / 3) as f32 + glyph.offset[0],
                            y + baseline + glyph.offset[1],
                            gw,
                            gh,
                        ],
                        cell.fg,
                        alpha,
                    );
                    q.kind = if glyph.color { 3 } else { 1 };
                    q.uv = glyph.uv;
                    if live {
                        let e = motion.glyph(row as usize * frame.cols + col, t);
                        q.rect[0] += gw * e.anchor[0] * (1. - e.scale[0]) + e.offset[0];
                        q.rect[1] += gh * e.anchor[1] * (1. - e.scale[1]) + e.offset[1];
                        q.rect[2] *= e.scale[0];
                        q.rect[3] *= e.scale[1];
                        q.tint[3] *= e.alpha;
                        q.heat = e.warm;
                    }
                    if let Some((index, scale, alpha)) = echo
                        && index % frame.cols == col
                    {
                        // The frameless shell prompt takes the dock's UI_ANIM_ECHO:
                        // the real glyph stays put while one accent duplicate expands.
                        let mut ghost = q;
                        let [x, y, w, h] = q.rect;
                        ghost.rect = [
                            x + w * (1. - scale) * 0.5,
                            y + h * (1. - scale) * 0.5,
                            w * scale,
                            h * scale,
                        ];
                        ghost.tint = Quad::solid(ghost.rect, frame.accent, alpha).tint;
                        self.echo = Some(ghost);
                    }
                    self.glyphs.push(q);
                }
            }
            if flags & flags::UNDERLINE != 0 {
                let style = (flags & flags::UNDERLINE_STYLE_MASK) >> flags::UNDERLINE_STYLE_SHIFT;
                let kind = match style {
                    2 => 4,
                    3 => 5,
                    4 => 6,
                    5 => 7,
                    _ => 0,
                };
                let h = if matches!(kind, 4 | 5) {
                    3. * thickness
                } else {
                    thickness
                };
                let row_y = (baseline - underline).clamp(0., (ch - h).max(0.));
                let mut q = Quad::solid(
                    [x, y + row_y, cw, h],
                    cell.underline_color.unwrap_or(cell.fg),
                    alpha,
                );
                q.kind = kind;
                q.uv[0] = thickness;
                self.rules.push(q);
            }
            if flags & flags::STRIKE != 0 {
                self.rules.push(Quad::solid(
                    [x, y + baseline - strike, cw, thickness],
                    cell.fg,
                    alpha,
                ));
            }
            if flags & flags::OVERLINE != 0 {
                self.rules.push(Quad::solid(
                    [x, y + thickness, cw, thickness],
                    cell.fg,
                    alpha,
                ));
            }
        }
        Ok(())
    }

    fn build(&mut self, f: &Frame, m: &Motion, t: u32) -> Result<(), AtlasError> {
        #[cfg(test)]
        {
            self.rebuilt_rows = 0;
        }
        self.quads.clear();
        self.glyphs.clear();
        self.echo = None;
        self.rules.clear();
        let [cw, ch, baseline, ..] = self.font.metrics;
        let can_cache = f.cols > 0
            && m.reflow(t).is_none()
            && f.row_versions.len() == f.rows
            && !f.row_versions.is_empty();
        // Every grid pass (including outgoing rows, decorations, and caret)
        // rides this one translation. Particle positions have their own feed
        // epoch and their original shader applies its independent offset.
        let (scroll, uniform_scroll) = if can_cache {
            (0.0, m.feed_offset(t))
        } else {
            (m.feed_offset(t), 0.0)
        };
        self.grid_scroll = uniform_scroll;
        for (r, row) in m.outgoing_rows() {
            self.row(r, row, f, m, t, scroll, false)?;
        }
        if can_cache {
            let layout = (f.cols, f.rows, f.bg);
            let first_line = i128::from(f.total_scrolled) - f.view_offset as i128;
            if self.cached_layout != Some(layout) {
                self.cached_rows.clear();
                self.cached_layout = Some(layout);
            } else if !self.cached_rows.is_empty() {
                let delta = first_line - self.cached_first_line;
                if delta.unsigned_abs() < self.cached_rows.len() as u128 {
                    if delta > 0 {
                        self.cached_rows.rotate_left(delta as usize);
                    }
                    if delta < 0 {
                        self.cached_rows.rotate_right((-delta) as usize);
                    }
                }
            }
            self.cached_first_line = first_line;
            self.cached_rows.resize_with(f.rows, CachedRow::default);
        }
        let ink = m.blink_ink(t);
        for (r, row) in f.cells.chunks(f.cols.max(1)).enumerate() {
            // Reflow changes per-cell screen coordinates; active input can
            // change ink, alpha or geometry without touching the source cell.
            if !can_cache || r >= f.rows || f.row_versions[r] == 0 || m.animates_row(r, f.cols, t) {
                self.row(r as isize, row, f, m, t, scroll, true)?;
                continue;
            }
            let version = f.row_versions[r];
            let cached = &self.cached_rows[r];
            if cached.version != Some(version) || (cached.blinks && cached.ink_on != ink) {
                let bg_start = self.quads.len();
                let fg_start = self.glyphs.len();
                let rule_start = self.rules.len();
                // Cache in row-local space, independent of where the history
                // line landed this frame.
                self.row(r as isize, row, f, m, t, -(r as f32 * ch), true)?;
                let cached = &mut self.cached_rows[r];
                cached.store(
                    &self.quads[bg_start..],
                    &self.glyphs[fg_start..],
                    &self.rules[rule_start..],
                );
                self.quads.truncate(bg_start);
                self.glyphs.truncate(fg_start);
                self.rules.truncate(rule_start);
                cached.version = Some(version);
                cached.blinks = row.iter().any(|cell| cell.blink);
                cached.ink_on = ink;
            }
            let cached = &mut self.cached_rows[r];
            cached.position_at(r, ch);
            self.quads
                .extend_from_slice(&cached.quads[..cached.background_end]);
            self.glyphs
                .extend_from_slice(&cached.quads[cached.background_end..cached.glyph_end]);
            self.rules
                .extend_from_slice(&cached.quads[cached.glyph_end..]);
        }
        self.background_end = self.quads.len() as u32;
        self.quads.append(&mut self.glyphs);
        let glyph_end = self.quads.len();
        self.quads.extend(self.echo.take());
        self.quads.append(&mut self.rules);
        self.prepare_particles(m, t)?;
        self.cursor_start = self.quads.len() as u32;
        if let Some([mut x, y]) = m.cursor(t) {
            let top = (baseline - self.font.metrics[6]).max(0.);
            let thickness = (2. * self.scale).min(cw);
            let h = (self.font.metrics[6] + self.font.metrics[7])
                .min(ch - top)
                .max(thickness);
            let shape = f.cursor_shape.unwrap_or(mt_core::CursorShape::Bar);
            let foot_block =
                self.font.foot_padding.is_some() && shape == mt_core::CursorShape::Block;
            let target_cell = f
                .cursor
                .and_then(|(col, row)| f.cells.get(row * f.cols + col));
            let wide_block = foot_block
                && target_cell.is_some_and(|cell| {
                    cell.flags & (mt_core::flags::WIDE | mt_core::flags::WIDE_TRAIL) != 0
                });
            if wide_block
                && target_cell.is_some_and(|cell| cell.flags & mt_core::flags::WIDE_TRAIL != 0)
            {
                x -= 1.;
            }
            let (top, mut w, mut height) = match shape {
                mt_core::CursorShape::Block if wide_block => (0., 2. * cw, ch),
                mt_core::CursorShape::Block if foot_block => (0., cw, ch),
                mt_core::CursorShape::Bar => (top, thickness, h),
                mt_core::CursorShape::Block => (top, cw, h),
                mt_core::CursorShape::Underline => (top + h - thickness, cw, thickness),
            };
            let caret = m.caret();
            let (along, across) = caret.squash(shape != mt_core::CursorShape::Block);
            w *= along as f32;
            height *= across as f32;
            if let Some((left, span)) = caret.warp_span() {
                x = left as f32;
                w += span as f32 * cw;
            }
            let row_y = y * ch + top + scroll;
            if let Some((left, span, alpha)) = caret.beam() {
                self.quads.push(Quad::solid(
                    [left as f32 * cw, row_y, span as f32 * cw + w, height],
                    f.cursor_color,
                    alpha,
                ));
            }
            for (pos, alpha) in caret.trail() {
                self.quads.push(Quad::solid(
                    [pos[0] as f32 * cw, row_y, w, height],
                    f.cursor_color,
                    *alpha,
                ));
            }
            let rect = [x * cw, row_y, w, height];
            self.quads
                .push(Quad::solid(rect, f.cursor_color, caret.caret_alpha()));
            if foot_block && caret.caret_alpha() > 0. && f.cols > 0 {
                // A settled caret over an empty cell needs no ink pass.
                // During a slide, clip any intersecting glyph to the block.
                let occupied = target_cell.is_some_and(|cell| {
                    (!cell.text.is_empty() && cell.text != " ")
                        || cell.flags & mt_core::flags::WIDE_TRAIL != 0
                });
                if occupied
                    || f.cursor
                        .is_some_and(|(col, row)| x != col as f32 || y != row as f32)
                {
                    for index in self.background_end as usize..glyph_end {
                        let mut q = self.quads[index];
                        let [gx, gy, gw, gh] = q.rect;
                        let [left, top, right, bottom] = [
                            gx.max(rect[0]),
                            gy.max(rect[1]),
                            (gx + gw).min(rect[0] + w),
                            (gy + gh).min(rect[1] + height),
                        ];
                        if right <= left || bottom <= top {
                            continue;
                        }
                        let [u, v, du, dv] = q.uv;
                        q.rect = [left, top, right - left, bottom - top];
                        q.uv = [
                            u + (left - gx) * du / gw,
                            v + (top - gy) * dv / gh,
                            (right - left) * du / gw,
                            (bottom - top) * dv / gh,
                        ];
                        q.tint[..3].copy_from_slice(&f.bg.map(|n| f32::from(n) / 255.));
                        q.tint[3] *= caret.caret_alpha();
                        q.heat = 0.;
                        self.quads.push(q);
                    }
                }
            }
        }
        Ok(())
    }

    #[cfg(test)]
    fn draw(
        &mut self,
        view: &wgpu::TextureView,
        size: [u32; 2],
        frame: &Frame,
        motion: &Motion,
        now: u32,
    ) -> Result<(), String> {
        self.draw_in(view, (0, 0, size[0], size[1]), frame, motion, now)
    }

    fn draw_in(
        &mut self,
        view: &wgpu::TextureView,
        (x, y, width, height): (u32, u32, u32, u32),
        f: &Frame,
        m: &Motion,
        t: u32,
    ) -> Result<(), String> {
        let size = [width, height];
        // Keep the previous GPU buffer image until this frame has finished
        // building, including any retry after glyph-atlas compaction.
        std::mem::swap(&mut self.quads, &mut self.previous_quads);
        let mut compacted = false;
        loop {
            match self.build(f, m, t) {
                Ok(()) => break,
                Err(AtlasError::Raster(e)) => return Err(e),
                Err(AtlasError::Full) => {
                    // Discard old, scrolled-away entries before sizing for a larger live frame.
                    let edge = if compacted {
                        self.atlas.edge.saturating_mul(2)
                    } else {
                        self.atlas.edge
                    };
                    if edge > self.device.limits().max_texture_dimension_2d {
                        return Err("visible glyphs exceed Vulkan atlas limit".into());
                    }
                    self.reset_atlas(edge);
                    compacted = true;
                }
            }
        }
        self.upload_particles(size, f, m, t);
        // Foot stores the configuration in 16 bits. Pixman premultiplies
        // there, then takes the high bytes for the Wayland ARGB8888 image.
        let alpha16 = (f64::from(self.background_alpha) * 65535.) as u32;
        self.queue.write_buffer(
            &self.viewport,
            0,
            bytemuck::cast_slice(&[
                width as f32,
                height as f32,
                self.grid_scroll,
                alpha16 as f32,
            ]),
        );
        let bytes = bytemuck::cast_slice(&self.quads);
        if bytes.len() as u64 > self.vertices.size() {
            self.vertices = Self::buffer(&self.device, (bytes.len() as u64).next_power_of_two());
            self.queue.write_buffer(&self.vertices, 0, bytes);
        } else if let Some(range) = changed_bytes(bytemuck::cast_slice(&self.previous_quads), bytes)
        {
            self.queue
                .write_buffer(&self.vertices, range.start as u64, &bytes[range]);
        }
        let lin = |n: u8| {
            let s = f64::from(n) / 255.;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        let a = f64::from(alpha16 >> 8) / 255.;
        let [r, g, b] = if self.backgrounds.is_some() {
            f.bg.map(|byte| f64::from(((u32::from(byte) * 257 * alpha16) / 65535) >> 8) / 255.0)
        } else {
            f.bg.map(lin)
        };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("metalterm grid"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_viewport(x as f32, y as f32, width as f32, height as f32, 0.0, 1.0);
            pass.set_scissor_rect(x, y, width, height);
            if !self.quads.is_empty() {
                pass.set_vertex_buffer(0, self.vertices.slice(..));
                let start = if let Some((pipeline, bind)) = &self.backgrounds {
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, bind, &[]);
                    pass.draw(0..4, 0..self.background_end);
                    self.background_end
                } else {
                    0
                };
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.bind, &[]);
                pass.draw(0..4, start..self.cursor_start);
            }
            self.particles.encode(&mut pass);
            if self.cursor_start < self.quads.len() as u32 {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.bind, &[]);
                pass.set_vertex_buffer(0, self.vertices.slice(..));
                pass.draw(0..4, self.cursor_start..self.quads.len() as u32);
            }
        }
        self.queue.submit([encoder.finish()]);
        Ok(())
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod decay_reference;
