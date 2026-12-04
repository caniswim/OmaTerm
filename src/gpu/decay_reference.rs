//! Capture the production Vulkan particle pipeline and a backend-neutral input
//! bundle that can be replayed unchanged by the original Metal shader on macOS.
use super::*;
use crate::motion::Motion;
use std::{fs, path::Path, process::Command};

fn push_f32(bytes: &mut Vec<u8>, values: &[f32]) {
    for n in values {
        bytes.extend(n.to_le_bytes());
    }
}
fn linear(bytes: [u8; 3]) -> [f32; 4] {
    let [r, g, b] = bytes.map(|v| {
        let s = v as f32 / 255.;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    });
    [r, g, b, 1.]
}

// Input layout comes from the Metal source and does not use Vulkan's vertex
// attributes. iOS/macOS MSL and these files use little-endian data.
fn write_original_particles(path: &Path, m: &Motion, baseline: f32) {
    let mut data = Vec::new();
    for p in m.particles() {
        let textured = p.glyph_index() != 0;
        let mut pos = p.origin;
        if textured || p.effect & 255 != 12 {
            pos[1] += baseline;
        }
        push_f32(&mut data, &pos);
        push_f32(&mut data, &p.velocity);
        data.extend(p.birth_ms.to_le_bytes());
        push_f32(&mut data, &[p.life]);
        data.extend(u32::from(textured).to_le_bytes());
        data.extend(p.effect.to_le_bytes());
        let [r, g, b, _] = p.colour;
        push_f32(&mut data, &linear([r as u8, g as u8, b as u8]));
    }
    assert_eq!(data.len(), 48 * m.particles().len());
    fs::write(path, data).unwrap();
}

#[test]
#[ignore = "explicit fixture export requires an output directory and a Vulkan GPU"]
fn export_decay_frames() {
    let dir = std::env::var_os("MT_DECAY_REFERENCE_DIR")
        .expect("Set MT_DECAY_REFERENCE_DIR to an empty output directory");
    let root = Path::new(&dir);
    fs::create_dir_all(root).unwrap();
    let vulkan = root.join("vulkan");
    fs::create_dir(&vulkan).expect("Choose a fresh export directory");
    let input = root.join("input");
    fs::create_dir(&input).unwrap();

    let instance = instance();
    let (adapter, device, queue) = device(&instance, None).unwrap();
    let info = adapter.get_info();
    assert_eq!(info.backend, wgpu::Backend::Vulkan);
    let font = Command::new("fc-match")
        .args(["-f", "%{file}", "monospace"])
        .output()
        .unwrap();
    let font = std::str::from_utf8(&font.stdout).unwrap();
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut scene = Scene::new(device, queue, format, font, 24.).unwrap();
    let size = [128, 96];
    let texture = scene.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Vulkan deletion reference"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let [cw, ch, baseline, ..] = scene.font.metrics;
    let bucket = (3.0 * cw * 3.0).round() as u32 % 3;
    let glyph = scene
        .atlas
        .glyph(&scene.font, &scene.queue, "R", 0, bucket as u8)
        .ok()
        .unwrap();
    assert!(!glyph.color && glyph.size[0] > 0.);
    let rgba = super::tests::pixels(&scene, &scene.atlas.texture);
    let mask: Vec<_> = rgba.chunks_exact(4).map(|pixel| pixel[3]).collect();
    assert!(mask.iter().any(|&v| v > 0 && v < 255));
    fs::write(input.join("coverage.r8"), mask).unwrap();
    // index 0 is blank; our only textured particle references index 1.
    let mut entries = vec![0; 32];
    push_f32(&mut entries, &glyph.offset);
    push_f32(&mut entries, &glyph.size);
    push_f32(&mut entries, &glyph.uv);
    fs::write(input.join("glyphs.bin"), entries).unwrap();

    let frame = Frame {
        cols: 8,
        rows: 3,
        cells: vec![Cell::default(); 24],
        cursor: Some((3, 1)),
        accent: [255, 164, 64],
        dim: [94, 105, 135],
        ..Default::default()
    };
    let modes = [
        "shatter", "iris", "undertow", "echo", "bleed", "unravel", "recede", "sublime",
    ];
    let times = [0, 8, 16, 33, 67, 101, 159, 231, 315, 483, 611, 799];
    let scale = 1.5;
    let birth = 1000u32;
    fs::write(
        input.join("scene.txt"),
        format!("{} {} {} {}\n", size[0], size[1], scene.atlas.edge, birth),
    )
    .unwrap();
    let mut listing = String::new();
    for age in times {
        let mut u = Vec::new();
        push_f32(&mut u, &[size[0] as f32, size[1] as f32]);
        u.extend((birth + age).to_le_bytes());
        push_f32(&mut u, &[1.0]);
        u.extend(1u32.to_le_bytes());
        push_f32(&mut u, &[52. * scale, 0., 0.]);
        push_f32(&mut u, &linear(frame.accent));
        push_f32(&mut u, &linear(frame.dim));
        assert_eq!(u.len(), 64);
        fs::write(input.join(format!("clock-{age}.bin")), u).unwrap();
    }
    for kind in modes {
        let mut m = Motion::default();
        m.set_decay(kind);
        m.set_device_scale(scale);
        m.update(&Frame::default(), &frame, birth - 2, cw, ch);
        m.note_input(b"\x7f", birth - 1);
        let mut deleted = frame.clone();
        deleted.deletions.push(mt_core::Deletion {
            row: 1,
            col: 3,
            ch: 'R',
            fg: 0xedd483ff,
        });
        m.update(&frame, &deleted, birth, cw, ch);
        let hidden = Frame {
            cursor: None,
            ..frame.clone()
        };
        m.update(&deleted, &hidden, birth, cw, ch);
        assert!(!m.particles().is_empty());
        write_original_particles(&input.join(format!("{kind}.bin")), &m, baseline);
        for age in times {
            scene.draw(&view, size, &hidden, &m, birth + age).unwrap();
            let bytes = super::tests::pixels(&scene, &texture);
            let nonblack = bytes
                .chunks_exact(4)
                .filter(|p| p[0] != 0 || p[1] != 0 || p[2] != 0)
                .count();
            if age == 0 {
                assert!(nonblack > 30, "{kind}: invisible initial glyph");
            }
            if age == 799 {
                assert_eq!(nonblack, 0, "{kind}: debris after expiry");
            }
            let file = format!("{kind}-{age:03}.rgba");
            fs::write(vulkan.join(&file), bytes).unwrap();
            listing.push_str(&format!("{kind} {age} {file}\n"));
        }
    }
    fs::write(input.join("frames.txt"), listing).unwrap();
    fs::write(vulkan.join("device.txt"), format!("{info:?}\n{font}\n")).unwrap();
    eprintln!(
        "Captured {} Vulkan deletion frames on {} in {}",
        modes.len() * times.len(),
        info.name,
        root.display()
    );
}

/// Independent GPU reference. Only MSL interface semantics are adapted by the
/// fixture compiler; the shader arithmetic comes straight from original.metal.
#[test]
#[ignore = "requires Vulkan and glslangValidator; writes local reference frames"]
fn replay_original_expressions() {
    use std::borrow::Cow;
    use wgpu::util::DeviceExt;
    use wgpu::{
        BindGroupLayoutEntry as LayoutEntry, BindingType as Binding, ShaderStages as Stage,
    };
    let root = std::path::PathBuf::from(
        std::env::var_os("MT_DECAY_REFERENCE_DIR").expect("set MT_DECAY_REFERENCE_DIR"),
    );
    let mode = std::env::var("MT_DECAY_COMPILER_MODE").unwrap_or_else(|_| "optimized".into());
    assert!(matches!(mode.as_str(), "optimized" | "literal"));
    let name = if mode == "literal" {
        "vulkan-original-literal"
    } else {
        "vulkan-original"
    };
    let output = root.join(name);
    fs::create_dir(&output).expect("choose a capture without vulkan-original/");
    let input = root.join("input");
    let build = output.join("compiler");
    let compile = Command::new("python3")
        .args([
            "verification/deletion/build-reference.py",
            build.to_str().unwrap(),
            &mode,
        ])
        .status()
        .unwrap();
    assert!(compile.success());
    let instance = instance();
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (dev, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: wgpu::Features::PASSTHROUGH_SHADERS,
        ..Default::default()
    }))
    .unwrap();
    let module = |stage: &str| {
        let bytes = fs::read(build.join(format!("{stage}.spv"))).unwrap();
        assert_eq!(bytes.len() % 4, 0);
        let words = bytes
            .chunks_exact(4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
            .collect();
        // Compiled from the checked-in original and validated with spirv-val in
        // this invocation. The layout below provides exactly those descriptors.
        unsafe {
            dev.create_shader_module_passthrough(wgpu::ShaderModuleDescriptorPassthrough {
                label: Some("validated upstream MSL expressions"),
                spirv: Some(Cow::Owned(words)),
                ..Default::default()
            })
        }
    };
    let vs = module("vert");
    let fs_mod = module("frag");
    let buffer_layout = |binding, ty| LayoutEntry {
        binding,
        visibility: Stage::VERTEX,
        ty: Binding::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let texture_layout = |binding| LayoutEntry {
        binding,
        visibility: Stage::FRAGMENT,
        ty: Binding::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };
    let storage = wgpu::BufferBindingType::Storage { read_only: true };
    let group_layout = dev.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[
            buffer_layout(0, storage),
            buffer_layout(1, storage),
            buffer_layout(2, wgpu::BufferBindingType::Uniform),
            texture_layout(3),
            texture_layout(4),
            LayoutEntry {
                binding: 5,
                visibility: Stage::FRAGMENT,
                ty: Binding::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let layout = dev.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&group_layout)],
        immediate_size: 0,
    });
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let pipeline = dev.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &vs,
            entry_point: Some("decay_vertex"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &fs_mod,
            entry_point: Some("decay_fragment"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let read = |name: &str| fs::read(input.join(name)).unwrap();
    let header = String::from_utf8(read("scene.txt")).unwrap();
    let dimensions: Vec<u32> = header
        .split_ascii_whitespace()
        .map(|v| v.parse().unwrap())
        .collect();
    let [width, height, edge, _]: [u32; 4] = dimensions.try_into().unwrap();
    let texture = |width, height, format, usage| {
        dev.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            format,
            usage,
            dimension: wgpu::TextureDimension::D2,
            mip_level_count: 1,
            sample_count: 1,
            view_formats: &[],
        })
    };
    let mask = texture(
        edge,
        edge,
        wgpu::TextureFormat::R8Unorm,
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
    );
    let mask_bytes = read("coverage.r8");
    assert_eq!(mask_bytes.len(), (edge * edge) as usize);
    queue.write_texture(
        mask.as_image_copy(),
        &mask_bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(edge),
            rows_per_image: None,
        },
        mask.size(),
    );
    let atlas = mask.create_view(&Default::default());
    let sampler = dev.create_sampler(&wgpu::SamplerDescriptor {
        min_filter: wgpu::FilterMode::Linear,
        mag_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let target = texture(
        width,
        height,
        format,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    );
    let view = target.create_view(&Default::default());
    let glyphs = read("glyphs.bin");
    assert_eq!(glyphs.len(), 64);
    let buffer = |data: &[u8], usage| {
        dev.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: data,
            usage,
        })
    };
    let glyphs = buffer(&glyphs, wgpu::BufferUsages::STORAGE);
    // Reuse the same readback implementation that writes the application's frames.
    let font = Command::new("fc-match")
        .args(["-f", "%{file}", "monospace"])
        .output()
        .unwrap();
    let scene = Scene::new(
        dev.clone(),
        queue.clone(),
        format,
        std::str::from_utf8(&font.stdout).unwrap(),
        24.,
    )
    .unwrap();
    let rows = String::from_utf8(read("frames.txt")).unwrap();
    for row in rows.lines() {
        let mut parts = row.split_ascii_whitespace();
        let mode = parts.next().unwrap();
        let age = parts.next().unwrap();
        let filename = parts.next().unwrap();
        let input_particles = read(&format!("{mode}.bin"));
        assert_eq!(input_particles.len() % 48, 0);
        for record in input_particles.chunks_exact(48) {
            assert!(u32::from_le_bytes(record[24..28].try_into().unwrap()) <= 1);
        }
        let count = (input_particles.len() / 48) as u32;
        let particles = buffer(&input_particles, wgpu::BufferUsages::STORAGE);
        let clock = read(&format!("clock-{age}.bin"));
        assert_eq!(clock.len(), 64);
        let uniforms = buffer(&clock, wgpu::BufferUsages::UNIFORM);
        let group = dev.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: particles.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: glyphs.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&atlas),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&atlas),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let mut encoder = dev.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..4, 0..count);
        }
        queue.submit([encoder.finish()]);
        fs::write(output.join(filename), super::tests::pixels(&scene, &target)).unwrap();
    }
    fs::write(
        output.join("device.txt"),
        format!("{:?}\n", adapter.get_info()),
    )
    .unwrap();
}
