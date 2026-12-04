use super::*;
use std::{process::Command, sync::mpsc};

pub(super) fn pixels(scene: &Scene, texture: &wgpu::Texture) -> Vec<u8> {
    let width = texture.width();
    let height = texture.height();
    let pitch = (width * 4).next_multiple_of(256);
    let buffer = scene.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("offscreen readback"),
        size: u64::from(pitch * height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = scene.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pitch),
                rows_per_image: None,
            },
        },
        texture.size(),
    );
    scene.queue.submit([encoder.finish()]);
    let (send, recv) = mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            send.send(result).unwrap();
        });
    scene
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    recv.recv().unwrap().unwrap();
    let data = buffer.slice(..).get_mapped_range();
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for row in data.chunks_exact(pitch as usize) {
        rgba.extend_from_slice(&row[..(width * 4) as usize]);
    }
    rgba
}

#[test]
#[ignore = "requires a Vulkan device"]
fn vulkan_scene() {
    let instance = instance();
    let (adapter, device, queue) = device(&instance, None).unwrap();
    let font = Command::new("fc-match")
        .args(["-f", "%{file}", "monospace"])
        .output()
        .unwrap();
    let font = std::str::from_utf8(&font.stdout).unwrap();
    let mut scene = Scene::new(
        device,
        queue,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        font,
        24.,
    )
    .unwrap();
    let size = [64u32, 64];
    let tex = scene.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test frame"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    let bg = [18, 32, 54];
    let fg = [252, 217, 120];
    let blank = Cell {
        bg,
        fg,
        ..Default::default()
    };
    let empty = Frame {
        cells: vec![blank.clone(); 4],
        cursor: Some((0, 0)),
        cols: 2,
        rows: 2,
        bg,
        ..Default::default()
    };
    let mut typed = empty.clone();
    typed.cells[0] = Cell {
        text: "M".into(),
        birth_ms: 100,
        ..blank
    };
    typed.cursor = Some((1, 0));
    let mut motion = Motion::default();
    let [w, h, ..] = scene.font.metrics;
    motion.update(&Frame::default(), &empty, 90, w, h);
    motion.note_input(b"M", 99);
    motion.update(&empty, &typed, 100, w, h);
    // Examine the ink inside the first cell, past the cursor bar.
    let render = |scene: &mut Scene, ms: u32| {
        scene.draw(&view, size, &typed, &motion, ms).unwrap();
        let data = pixels(scene, &tex);
        let right = (w.floor() as usize).min(size[0] as usize);
        let mut coverage = 0usize;
        for y in 0..(h as usize).min(size[1] as usize) {
            for x in 3..right {
                let i = 4 * (y * size[0] as usize + x);
                coverage += data[i].saturating_sub(bg[0]) as usize;
            }
        }
        assert_eq!(
            &data[(size[0] * size[1] * 4 - 4) as usize..],
            &[bg[0], bg[1], bg[2], 255]
        );
        coverage
    };
    let start = render(&mut scene, 100);
    let middle = render(&mut scene, 125);
    let end = render(&mut scene, 600);
    assert!(
        start < middle && middle < end,
        "glyph ink: {start}, {middle}, {end}"
    );
    let echo_pixels = |scene: &mut Scene, shell_input, age: u32| {
        let mut echo = Motion::default();
        echo.set_keypress("echo");
        let mut before = empty.clone();
        before.shell_input = shell_input;
        let mut after = typed.clone();
        after.shell_input = shell_input;
        after.accent = [14, 224, 248];
        echo.update(&Frame::default(), &before, 90, w, h);
        echo.note_input(b"M", 99);
        echo.update(&before, &after, 100, w, h);
        scene.draw(&view, size, &after, &echo, 100 + age).unwrap();
        pixels(scene, &tex)
    };
    let grid = echo_pixels(&mut scene, false, 35);
    let prompt = echo_pixels(&mut scene, true, 35);
    let settled = echo_pixels(&mut scene, true, 500);
    assert_ne!(
        grid, prompt,
        "Echo needs a visible duplicate at the shell prompt"
    );
    assert_eq!(grid, settled, "Settled prompt must match ordinary grid ink");
    let mut deleted = empty.clone();
    deleted.deletions.push(mt_core::Deletion {
        col: 0,
        row: 0,
        ch: 'M',
        fg: u32::from_be_bytes([fg[0], fg[1], fg[2], 255]),
    });
    let mut signatures = std::collections::HashSet::new();
    for mode in [
        "iris", "undertow", "echo", "bleed", "unravel", "recede", "sublime", "shatter",
    ] {
        let mut m = Motion::default();
        m.update(&Frame::default(), &typed, 100, w, h);
        m.set_decay(mode);
        m.note_input(b"\x7f", 200);
        m.update(&typed, &deleted, 200, w, h);
        assert!(!m.particles().is_empty(), "{mode}: missing deletion");
        scene.draw(&view, size, &deleted, &m, 270).unwrap();
        let moving = pixels(&scene, &tex);
        scene.draw(&view, size, &deleted, &m, 1800).unwrap();
        let expired = pixels(&scene, &tex);
        assert_ne!(moving, expired, "{mode}: animated pixels missing");
        assert!(signatures.insert(moving), "{mode}: duplicate animation");
    }
    // The source grid moved a solid block from column 0 to column 2. Its
    // weighted x centre must follow the original cubic resize curve.
    let mut block = empty.clone();
    block.cursor = None;
    block.cells[0].text = "█".into();
    let mut widened = Frame {
        cols: 3,
        rows: 2,
        cells: vec![empty.cells[0].clone(); 6],
        bg,
        reflow: Some((
            vec![u16::MAX, u16::MAX, 0, u16::MAX, u16::MAX, u16::MAX],
            vec![0, 1],
        )),
        ..Default::default()
    };
    widened.cells[2] = block.cells[0].clone();
    let mut resize = Motion::default();
    resize.update(&Frame::default(), &block, 0, w, h);
    resize.update(&block, &widened, 500, w, h);
    let centre = |scene: &mut Scene, t| {
        scene.draw(&view, size, &widened, &resize, t).unwrap();
        let data = pixels(scene, &tex);
        let mut mass = 0.;
        let mut sum = 0.;
        for (i, px) in data.chunks_exact(4).enumerate() {
            let coverage = f64::from(px[0].saturating_sub(bg[0]));
            mass += coverage;
            sum += (i % size[0] as usize) as f64 * coverage;
        }
        assert!(mass > 1000.);
        sum / mass
    };
    let origin = centre(&mut scene, 500);
    let halfway = centre(&mut scene, 710);
    let finish = centre(&mut scene, 920);
    assert!((finish - origin - 2. * f64::from(w)).abs() < 1.0);
    assert!(((halfway - origin) / (finish - origin) - 0.875).abs() < 0.05);
    let mut fill = empty.clone();
    fill.cursor = None;
    for cell in &mut fill.cells {
        cell.bg = fg;
    }
    let inset = content_bounds((size[0], size[1]), 1.0);
    scene
        .draw_in(&view, inset, &fill, &Motion::default(), 0)
        .unwrap();
    let rgba = pixels(&scene, &tex);
    let at = |x: usize, y: usize| &rgba[4 * (y * size[0] as usize + x)..][..3];
    assert_eq!(at(0, 0), bg);
    assert_eq!(at(inset.0 as usize - 1, inset.1 as usize), bg);
    assert_eq!(at(inset.0 as usize, inset.1 as usize - 1), bg);
    assert_eq!(at(inset.0 as usize, inset.1 as usize), fg);

    // Compare emitted vertices exactly, including global pass order. The two
    // snapshots differ only in whether the model supplied trustworthy row IDs.
    let mut versioned = typed.clone();
    versioned.row_versions = vec![31, 32];
    versioned.cells[3] = Cell {
        text: "Z".into(),
        flags: mt_core::flags::UNDERLINE,
        blink: true,
        fg,
        bg: [80, 20, 20],
        ..Default::default()
    };
    let mut uncached = versioned.clone();
    uncached.row_versions.clear();
    let mut cached_motion = Motion::default();
    cached_motion.update(&Frame::default(), &empty, 85, w, h);
    cached_motion.note_input(b"M", 99);
    cached_motion.update(&empty, &versioned, 100, w, h);
    for time in [100, 120, 150, 300, 550, 900, 1200, 1600] {
        cached_motion.advance(time);
        scene.build(&versioned, &cached_motion, time).ok().unwrap();
        let cached_geometry = bytemuck::cast_slice::<Quad, u8>(&scene.quads).to_vec();
        let rebuilt = scene.rebuilt_rows;
        scene.build(&uncached, &cached_motion, time).ok().unwrap();
        assert!(
            cached_geometry == bytemuck::cast_slice::<Quad, u8>(&scene.quads),
            "row-cache geometry at {time} ms"
        );
        if time == 120 {
            assert_eq!(rebuilt, 1, "only the typed row needs rebuilding");
        }
    }
    // Resize/font/atlas compaction must never reuse old UVs.
    scene.reset_atlas(1024);
    scene.build(&versioned, &cached_motion, 1600).ok().unwrap();
    assert_eq!(scene.rebuilt_rows, versioned.rows);
    scene.build(&versioned, &cached_motion, 1600).ok().unwrap();
    assert_eq!(scene.rebuilt_rows, 0);
    versioned.cells[3].text = "Q".into();
    versioned.row_versions[1] = 33;
    scene.build(&versioned, &cached_motion, 1600).ok().unwrap();
    assert_eq!(scene.rebuilt_rows, 1);

    // Fold in high row coordinates, outgoing rows, moving cursor, colored
    // underlines and glyphs at fractional advances over a full-height target.
    let size = [128, 1080];
    let scroll_target = scene.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("full-height scroll reference"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = scroll_target.create_view(&Default::default());
    let mut reference = Frame {
        cols: 8,
        rows: 26,
        bg,
        cursor_color: fg,
        cursor: Some((1, 18)),
        ..Default::default()
    };
    for (i, c) in "gW_█Mf▀ZXeÉ‾Å1│▁"
        .chars()
        .cycle()
        .take(reference.cols * reference.rows)
        .enumerate()
    {
        reference.cells.push(Cell {
            text: c.to_string(),
            fg,
            bg: if i % 3 == 0 { [80, 48, 56] } else { bg },
            flags: if i % 2 == 0 {
                mt_core::flags::UNDERLINE | mt_core::flags::STRIKE
            } else {
                0
            },
            ..Default::default()
        });
    }
    let versions: Vec<_> = (40..40 + reference.rows as u64).collect();
    let mut original_location = reference.clone();
    original_location.row_versions = versions.clone();
    let mut scroll_motion = Motion::default();
    scroll_motion.update(&Frame::default(), &reference, 90, w, h);
    scene
        .draw(&view, size, &original_location, &scroll_motion, 90)
        .unwrap();
    let mut shifted = reference.clone();
    shifted.total_scrolled = 1;
    shifted.cells.rotate_left(shifted.cols);
    shifted.cursor = Some((5, 17));
    scroll_motion.update(&reference, &shifted, 100, w, h);
    let mut optimized = shifted.clone();
    optimized.row_versions = versions;
    optimized.row_versions.rotate_left(1);
    *optimized.row_versions.last_mut().unwrap() = 99;
    assert!(scroll_motion.active(100));
    for t in (100..420).step_by(8) {
        scroll_motion.advance(t);
        scene
            .draw(&view, size, &shifted, &scroll_motion, t)
            .unwrap();
        let original = pixels(&scene, &scroll_target);
        scene
            .draw(&view, size, &optimized, &scroll_motion, t)
            .unwrap();
        if t == 100 {
            assert_eq!(scene.rebuilt_rows, 2, "outgoing plus newly arrived row");
        }
        let actual = pixels(&scene, &scroll_target);
        let mismatches = actual.iter().zip(&original).filter(|(a, b)| a != b).count();
        assert_eq!(
            mismatches,
            0,
            "Vulkan scroll at {t} ms, offset={}",
            scroll_motion.feed_offset(t)
        );
    }
    eprintln!("Distinct GPU readbacks for all eight character-deletion variants");
    eprintln!(
        "Vulkan adapter {:?}; Rise ink at 0/25/500 ms: {start}/{middle}/{end}",
        adapter.get_info().name
    );
}

#[test]
#[ignore = "requires a Vulkan device; release throughput experiment"]
fn vulkan_frame_budget() {
    use std::time::Instant;
    let instance = instance();
    let (adapter, device, queue) = device(&instance, None).unwrap();
    let font = Command::new("fc-match")
        .args(["-f", "%{file}", "monospace"])
        .output()
        .unwrap();
    let mut scene = Scene::new(
        device,
        queue,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        std::str::from_utf8(&font.stdout).unwrap(),
        15.,
    )
    .unwrap();
    let size = [1920u32, 1080];
    let tex = scene.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("1920x1080 benchmark"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    let [w, h, ..] = scene.font.metrics;
    let (cols, rows) = ((size[0] as f32 / w) as usize, (size[1] as f32 / h) as usize);
    let bg = [15, 23, 42];
    let fg = [211, 219, 234];
    let mut frame = Frame {
        cols,
        rows,
        bg,
        cursor_color: fg,
        cursor: Some((0, rows - 1)),
        ..Default::default()
    };
    let line = b"  7419  pts/0  Sl+ 02:47  0.3  hot loop | async task complete  1.30ms     ";
    for y in 0..rows {
        for x in 0..cols {
            let c = line[(x + y) % line.len()] as char;
            frame.cells.push(Cell {
                text: if c == ' ' || y + 1 == rows {
                    String::new()
                } else {
                    c.to_string()
                },
                fg,
                bg,
                ..Default::default()
            });
        }
    }
    let initial = frame;
    for use_cache in [false, true] {
        let mut frame = initial.clone();
        if use_cache {
            frame.row_versions = (1..=rows as u64).collect();
        }
        let mut m = Motion::default();
        m.update(&Frame::default(), &frame, 0, w, h);
        let mut global_tick = 0u32;
        eprintln!(
            "Vulkan fenced benchmark: {} at 1920x1080, {}x{} cells, row_cache={use_cache}",
            adapter.get_info().name,
            cols,
            rows
        );
        for phase in ["type", "delete", "scroll"] {
            let mut samples = Vec::with_capacity(240);
            let mut rebuilt = 0;
            for tick in 0..264u32 {
                let t = global_tick * 1000 / 120;
                global_tick += 1;
                let start = Instant::now();
                // Mutate the terminal snapshot at 20 Hz, sample the resulting motion at 120 Hz.
                // The source is synthetic. The renderer, glyph atlas and device wait are real.
                if tick % 6 == 0 {
                    let mut next = frame.clone();
                    next.deletions.clear();
                    let col = frame.cursor.unwrap().0;
                    let index = (rows - 1) * cols;
                    match phase {
                        "type" => {
                            m.note_input(b"x", t);
                            next.cells[index + col].text = "x".into();
                            next.cells[index + col].birth_ms = t;
                            next.cursor = Some(((col + 1).min(cols - 1), rows - 1));
                        }
                        "delete" => {
                            if col > 0 {
                                m.note_input(b"\x7f", t);
                                next.deletions.push(mt_core::Deletion {
                                    col: (col - 1) as u16,
                                    row: (rows - 1) as u16,
                                    ch: 'x',
                                    fg: 0xd3dbeaff,
                                });
                                next.cells[index + col - 1].text.clear();
                                next.cursor = Some((col - 1, rows - 1));
                            }
                        }
                        _ => {
                            next.total_scrolled += 1;
                            next.cells.rotate_left(cols);
                        }
                    }
                    if use_cache {
                        if phase == "scroll" {
                            next.row_versions.rotate_left(1);
                            next.row_versions[rows - 1] = (global_tick as u64 + 1) * rows as u64;
                        } else {
                            next.row_versions[rows - 1] = (global_tick as u64 + 1) * rows as u64;
                        }
                    }
                    m.update(&frame, &next, t, w, h);
                    frame = next;
                }
                m.advance(t);
                scene.draw(&view, size, &frame, &m, t).unwrap();
                scene
                    .device
                    .poll(wgpu::PollType::wait_indefinitely())
                    .unwrap();
                if tick >= 24 {
                    rebuilt += scene.rebuilt_rows;
                    samples.push(start.elapsed().as_secs_f64() * 1000.);
                }
            }
            samples.sort_by(f64::total_cmp);
            let p50 = samples[119];
            let p95 = samples[227];
            let p99 = samples[237];
            eprintln!(
                "{phase} n={} row_cache={use_cache} rebuilt_rows={rebuilt} p50={p50:.3} ms p95={p95:.3} ms p99={p99:.3} ms max={:.3} ms >8.333ms={}",
                samples.len(),
                samples[239],
                samples.iter().filter(|&&v| v > 1000. / 120.).count()
            );
        }
    }
}

#[test]
fn viewport_insets_follow_device_scale_and_leave_tiny_windows_drawable() {
    assert_eq!(content_bounds((920, 550), 1.), (16, 10, 888, 530));
    assert_eq!(content_bounds((1840, 1100), 2.), (32, 20, 1776, 1060));
    assert_eq!(content_bounds((3, 6), 2.), (1, 2, 1, 2));
    assert_eq!(content_bounds((0, 0), 1.), (0, 0, 0, 0));
}

#[test]
fn vertex_uploads_reconstruct_every_live_instance() {
    let original: Vec<u8> = (0..1024).map(|i| (i * 37) as u8).collect();
    for old_len in [0, 56, 252, 504, 756, 1024] {
        for new_len in [0, 56, 252, 504, 756, 1024] {
            for offset in [None, Some(0), Some(253), Some(511), Some(900)] {
                let old = &original[..old_len];
                let mut new = original[..new_len].to_vec();
                if let Some(i) = offset
                    && i < new.len()
                {
                    new[i] ^= 37;
                }
                let mut gpu = vec![0u8; 1024];
                gpu[..old.len()].copy_from_slice(old);
                if let Some(r) = changed_bytes(old, &new) {
                    assert!(r.start < r.end && r.start % 4 == 0 && r.end % 4 == 0);
                    gpu[r.clone()].copy_from_slice(&new[r]);
                }
                assert_eq!(&gpu[..new_len], new);
            }
        }
    }
}

#[test]
#[ignore = "requires a Vulkan device"]
fn wayland_background_alpha_all() {
    let (_, device, queue) = device(&instance(), None).unwrap();
    let font = Command::new("fc-match")
        .args(["-f", "%{file}", "monospace"])
        .output()
        .unwrap();
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut scene = Scene::new(
        device,
        queue,
        format,
        std::str::from_utf8(&font.stdout).unwrap(),
        32.,
    )
    .unwrap();
    let size = [128, 64];
    let texture = scene.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Wayland premultiplied test buffer"),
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
    let bg = [240, 180, 120];
    let other = [40, 160, 240];
    let fg = [232, 245, 248];
    let frame = Frame {
        cols: 3,
        rows: 1,
        bg,
        cells: vec![
            Cell {
                bg: other,
                ..Default::default()
            },
            Cell {
                bg,
                fg,
                text: "H".into(),
                ..Default::default()
            },
            Cell {
                bg,
                opaque_background: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    for alpha in [0.0, 0.5, 0.85, 1.0] {
        scene.background_alpha = alpha;
        scene
            .draw(&view, size, &frame, &Motion::default(), 50)
            .unwrap();
        let rgba = pixels(&scene, &texture);
        let expected = |c: [u8; 3]| {
            let a = (f64::from(alpha) * 65535.) as u32;
            let [r, g, b] = c.map(|n| (u32::from(n) * 257 * a / 65535 / 256) as u8);
            [r, g, b, (a / 256) as u8]
        };
        assert_eq!(rgba[..4], expected(other), "ANSI background at {alpha}");
        let opaque = (scene.font.metrics[0] * 2.).ceil() as usize * 4;
        assert_eq!(
            rgba[opaque..opaque + 4],
            [bg[0], bg[1], bg[2], 255],
            "selected/reversed background at {alpha}"
        );
        assert_eq!(
            rgba[rgba.len() - 4..],
            expected(bg),
            "window padding at {alpha}"
        );
        assert!(
            rgba.chunks_exact(4)
                .any(|p| p == [fg[0], fg[1], fg[2], 255]),
            "full-strength foreground at {alpha}"
        );
        assert!(
            rgba.chunks_exact(4)
                .all(|p| p[..3].iter().all(|&ch| ch <= p[3])),
            "Wayland premultiplied storage at {alpha}"
        );
    }
    // A focused Foot block covers the full cell and redraws its foreground
    // glyph in the cursor's text color instead of concealing it.
    scene.font = Font::foot("monospace", 16., 96., [0, 0]).unwrap();
    scene.reset_atlas(1024);
    let [cw, ch, ..] = scene.font.metrics;
    let mut under_caret = frame.clone();
    under_caret.cursor = Some((1, 0));
    under_caret.cursor_shape = Some(mt_core::CursorShape::Block);
    under_caret.cursor_color = [30, 50, 70];
    under_caret.cursor_blink = Some(false);
    let mut motion = Motion::default();
    motion.update(&Frame::default(), &under_caret, 0, cw, ch);
    for now in (0..=800).step_by(8) {
        motion.advance(now);
    }
    scene.draw(&view, size, &under_caret, &motion, 800).unwrap();
    let rgba = pixels(&scene, &texture);
    let samples: Vec<_> = (0..ch as usize)
        .flat_map(|y| {
            (cw as usize..(cw * 2.) as usize).map(move |x| (y * size[0] as usize + x) * 4)
        })
        .map(|index| &rgba[index..index + 4])
        .collect();
    assert!(samples.contains(&&[30, 50, 70, 255][..]));
    assert!(
        samples.contains(&&[240, 180, 120, 255][..]),
        "cursor must leave the full-coverage glyph legible"
    );
    assert_eq!(
        samples.last().unwrap(),
        &&[30, 50, 70, 255][..],
        "cursor reaches cell bottom"
    );
}
