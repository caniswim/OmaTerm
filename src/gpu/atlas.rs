use std::collections::HashMap;
use std::ffi::{CString, c_char, c_void};
use std::ptr::NonNull;

#[repr(C)]
#[derive(Default)]
struct Raster {
    width: i32,
    height: i32,
    x: i32,
    y: i32,
    color: i32,
    rgba: *mut u8,
}

unsafe extern "C" {
    fn mt_font_open(path: *const c_char, px: f64, metrics: *mut f32) -> *mut c_void;
    fn mt_foot_open(family: *const c_char, points: f64, dpi: f64, metrics: *mut f32)
    -> *mut c_void;
    fn mt_font_close(font: *mut c_void);
    fn mt_raster(
        font: *mut c_void,
        text: *const c_char,
        len: i32,
        style: i32,
        bucket: i32,
        out: *mut Raster,
    ) -> i32;
    fn mt_raster_free(raster: *mut Raster);
}

impl Drop for Raster {
    fn drop(&mut self) {
        unsafe { mt_raster_free(self) }
    }
}

pub(super) struct Font {
    handle: NonNull<c_void>,
    pub metrics: [f32; 9],
    pub foot_padding: Option<[u32; 2]>,
}

impl Font {
    pub fn open(path: &str, px: f32) -> Result<Self, String> {
        if !px.is_finite() || !(1.0..=512.0).contains(&px) {
            return Err("invalid font size".into());
        }
        let path = CString::new(path).map_err(|e| e.to_string())?;
        let mut metrics = [0.0; 9];
        let handle =
            NonNull::new(unsafe { mt_font_open(path.as_ptr(), px.into(), metrics.as_mut_ptr()) })
                .ok_or_else(|| format!("could not load font {path:?}"))?;
        let mut font = Self {
            handle,
            metrics,
            foot_padding: None,
        };
        font.set_line_height(1.2);
        Ok(font)
    }
    pub fn foot(family: &str, points: f32, dpi: f32, padding: [u32; 2]) -> Result<Self, String> {
        if !points.is_finite() || !dpi.is_finite() || points <= 0. || dpi <= 0. {
            return Err("invalid Foot font size or DPI".into());
        }
        let family = CString::new(family).map_err(|e| e.to_string())?;
        let mut metrics = [0.; 9];
        let handle = NonNull::new(unsafe {
            mt_foot_open(
                family.as_ptr(),
                points.into(),
                dpi.into(),
                metrics.as_mut_ptr(),
            )
        })
        .ok_or_else(|| format!("could not load Foot font {family:?}"))?;
        Ok(Self {
            handle,
            metrics,
            foot_padding: Some(padding),
        })
    }
    pub fn set_line_height(&mut self, factor: f32) {
        let [_, _, _, _, _, _, ascent, descent, leading] = self.metrics;
        let natural = ascent + descent + leading;
        let base = natural.round().max(1.);
        let factor = if factor.is_finite() {
            factor.max(1.)
        } else {
            1.
        };
        let height = (natural * factor).round().max(1.);
        let from_bottom = (leading * 0.5 + descent - (base - natural) * 0.5)
            .round()
            .clamp(0., base);
        self.metrics[1] = height;
        self.metrics[2] = (base - from_bottom + (height - base) * 0.5)
            .round()
            .clamp(0., height);
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        unsafe { mt_font_close(self.handle.as_ptr()) }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Glyph {
    pub offset: [f32; 2],
    pub size: [f32; 2],
    pub uv: [f32; 4],
    pub color: bool,
}

pub(super) enum AtlasError {
    Full,
    Raster(String),
}

pub(super) struct Atlas {
    pub texture: wgpu::Texture,
    pub edge: u32,
    // Separate style/subpixel maps allow borrowed str lookup on every frame.
    cache: [HashMap<Box<str>, Glyph>; 12],
    x: u32,
    y: u32,
    shelf: u32,
}

impl Atlas {
    pub fn new(device: &wgpu::Device, edge: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glyph atlas"),
            size: wgpu::Extent3d {
                width: edge,
                height: edge,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::TEXTURE_BINDING
                | if cfg!(test) {
                    wgpu::TextureUsages::COPY_SRC
                } else {
                    wgpu::TextureUsages::empty()
                },
            view_formats: &[],
        });
        Self {
            texture,
            edge,
            cache: Default::default(),
            x: 1,
            y: 1,
            shelf: 0,
        }
    }

    pub fn glyph(
        &mut self,
        font: &Font,
        queue: &wgpu::Queue,
        text: &str,
        style: u8,
        bucket: u8,
    ) -> Result<Glyph, AtlasError> {
        let map_index = usize::from(style) * 3 + usize::from(bucket);
        if let Some(glyph) = self.cache[map_index].get(text) {
            return Ok(*glyph);
        }
        let mut raster = Raster::default();
        let mut synthetic = Vec::new();
        let (w, h, offset, color, rgba);
        if let Some(ch) = text
            .chars()
            .next()
            .filter(|ch| super::boxdraw::is_synthesised(*ch))
        {
            let (width, height) =
                super::boxdraw::cell_size(ch, font.metrics[0].into(), font.metrics[1].into());
            let coverage = super::boxdraw::render(ch, width, height).unwrap_or_default();
            w = width + 2;
            h = height + 2;
            synthetic.resize((w * h * 4) as usize, 0);
            for (i, alpha) in coverage.into_iter().enumerate() {
                let x = (i as u32) % width + 1;
                let y = (i as u32) / width + 1;
                synthetic[((y * w + x) * 4 + 3) as usize] = alpha;
            }
            rgba = synthetic.as_slice();
            offset = [-1., -font.metrics[2] - 1.];
            color = false;
        } else {
            let len = i32::try_from(text.len())
                .map_err(|_| AtlasError::Raster("grapheme too large".into()))?;
            let ok = unsafe {
                mt_raster(
                    font.handle.as_ptr(),
                    text.as_ptr().cast(),
                    len,
                    style.into(),
                    bucket.into(),
                    &mut raster,
                )
            };
            if ok == 0 {
                return Err(AtlasError::Raster(
                    "font rasterizer failed to produce a glyph".into(),
                ));
            }
            w = raster.width as u32;
            h = raster.height as u32;
            rgba = if w == 0 || h == 0 {
                &[][..]
            } else {
                unsafe { std::slice::from_raw_parts(raster.rgba, (w * h * 4) as usize) }
            };
            // fcft gives an integer hinted mask. Move that bitmap on the GPU
            // when a reflow places the pen between physical pixels.
            let subpixel = if font.foot_padding.is_some() {
                f32::from(bucket) / 3.
            } else {
                0.
            };
            offset = [raster.x as f32 + subpixel, raster.y as f32];
            color = raster.color != 0;
        }
        let mut g = Glyph::default();
        if w > 0 && h > 0 {
            if w + 2 > self.edge || h + 2 > self.edge {
                return Err(AtlasError::Full);
            }
            if self.x + w + 1 > self.edge {
                self.x = 1;
                self.y += self.shelf + 2;
                self.shelf = 0;
            }
            if self.y + h + 1 > self.edge {
                return Err(AtlasError::Full);
            }
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: self.x,
                        y: self.y,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w * 4),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            let edge = self.edge as f32;
            g = Glyph {
                offset,
                size: [w as f32, h as f32],
                uv: [
                    self.x as f32 / edge,
                    self.y as f32 / edge,
                    w as f32 / edge,
                    h as f32 / edge,
                ],
                color,
            };
            self.x += w + 2;
            self.shelf = self.shelf.max(h);
        }
        self.cache[map_index].insert(text.into(), g);
        Ok(g)
    }
}
