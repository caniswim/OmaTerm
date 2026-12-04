mod drop;
mod foot;
mod gpu;
mod keys;
mod measure;
mod model;
mod motion;
mod theme;
mod window;

use gpu::Gpu;
use model::{Frame, Terminal};
use motion::Motion;
use std::{
    env,
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};
use window::{Event, Window};

fn font(family: &str) -> Result<String, String> {
    let output = Command::new("fc-match")
        .args(["-f", "%{file}", family])
        .output()
        .map_err(|e| e.to_string())?;
    let path = String::from_utf8(output.stdout).map_err(|e| e.to_string())?;
    if !output.status.success() || !std::path::Path::new(&path).is_file() {
        return Err("Fontconfig could not resolve the system monospace font".into());
    }
    Ok(path)
}

fn dimensions(gpu: &Gpu, pixels: (u32, u32)) -> (usize, usize) {
    let (_, _, width, height) = gpu.content_bounds(pixels);
    let (w, h) = gpu.cell_size();
    (
        (width as f32 / w).floor().max(1.) as usize,
        (height as f32 / h).floor().max(1.) as usize,
    )
}

fn write_key(term: &mut Terminal, motion: &mut Motion, data: &[u8], now: u32) -> bool {
    let sent = term.send(data);
    if sent {
        motion.note_input(data, now);
    }
    sent
}

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    let mut measure = false;
    let mut child = None;
    let mut app_id = "omaterm";
    let mut title = "OmaTerm";
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        match arg {
            "--measurement-child" => return measure::child(),
            "--measure" => {
                measure = true;
                child = Some(vec![
                    env::current_exe()
                        .map_err(|e| e.to_string())?
                        .to_string_lossy()
                        .into_owned(),
                    "--measurement-child".into(),
                ]);
                break;
            }
            "-e" | "--" => {
                let cmd: Vec<String> = args.map(str::to_string).collect();
                if cmd.is_empty() {
                    return Err("-e requires a command".into());
                }
                child = Some(cmd);
                break;
            }
            "-h" | "--help" => {
                println!(
                    "omaterm [--dir=PATH] [--app-id=ID] [--title=TITLE] [-e COMMAND [ARG...]]\nomaterm --measure"
                );
                return Ok(());
            }
            _ if arg.starts_with("--dir=") => {
                env::set_current_dir(&arg[6..]).map_err(|e| e.to_string())?
            }
            _ if arg.starts_with("--app-id=") => app_id = &arg[9..],
            _ if arg.starts_with("--title=") => title = &arg[8..],
            _ => return Err(format!("unknown option {arg}; see omaterm --help")),
        }
    }
    let path = theme::active_path()?;
    let profile_path = foot::config_dir().join("foot.ini");
    let profile = foot::Profile::load(&profile_path)
        .map_err(|e| format!("{}: {e}", profile_path.display()))?;
    let mut palette = theme::read(&path)?;
    if let Some(p) = &profile {
        p.apply_colors(&mut palette);
    }
    let settings = mt_core::Settings::load();
    let mut alpha = profile.as_ref().map_or(1., foot::Profile::opacity);
    let base_size = profile.as_ref().map_or_else(
        || {
            settings
                .get(mt_core::Field::FontSize)
                .as_float()
                .unwrap_or(14.)
                .clamp(6., 96.) as f32
        },
        |p| p.font().1,
    );
    let mut size = base_size;
    let family = settings.get(mt_core::Field::FontFamily);
    let font_path = font(
        family
            .as_text()
            .filter(|s| !s.is_empty())
            .unwrap_or("monospace"),
    )?;
    let line_height = settings
        .get(mt_core::Field::LineHeight)
        .as_float()
        .unwrap_or(1.2) as f32;
    let window = Window::open(profile.is_some(), app_id, title)?;
    let mut blur_enabled = profile.as_ref().is_some_and(|p| p.blur());
    let mut fullscreen = window.fullscreen();
    let mut requested_blur = blur_enabled && alpha < 1. && !fullscreen;
    if requested_blur {
        window.set_blur(true);
    }
    let mut current_title = title.to_string();
    let mut scale = window.scale();
    let pixels = window.size();
    // SDL owns both Wayland pointers. gpu is dropped before window on every exit.
    let mut gpu = unsafe {
        Gpu::new(
            window.target()?,
            pixels.0,
            pixels.1,
            &font_path,
            size * scale,
            if fullscreen { 1. } else { alpha },
            profile.is_some(),
        )
    }?;
    gpu.set_scale(scale);
    if let Some(p) = &profile {
        gpu.set_foot_font(p.font().0, size, 96., p.padding())?;
    } else {
        gpu.set_line_height(line_height);
    }
    let (cols, rows) = dimensions(&gpu, pixels);
    let setting = |section: &str, key: &str| profile.as_ref().and_then(|p| p.get(section, key));
    let mut term = Terminal::with_profile(
        cols,
        rows,
        child.as_deref(),
        setting("main", "term"),
        setting("scrollback", "lines").and_then(|n| n.parse().ok()),
    )?;
    let cursor_shape = profile.as_ref().map(|p| match p.get("cursor", "style") {
        Some("beam") => mt_core::CursorShape::Bar,
        Some("underline") => mt_core::CursorShape::Underline,
        _ => mt_core::CursorShape::Block,
    });
    let shifted_return = profile
        .as_ref()
        .and_then(|p| p.return_bytes("Shift+Return"));
    let alt_shifted_return = profile
        .as_ref()
        .and_then(|p| p.return_bytes("Mod1+Shift+Return"));
    let wheel = setting("scrollback", "multiplier")
        .and_then(|n| n.parse::<f32>().ok())
        .unwrap_or(3.);
    let mut wheel_remainder = 0.;
    let (w, h) = gpu.cell_size();
    term.set_cell_size(w.round() as u16, h.round() as u16);
    term.set_waker(Arc::new(window::wake));
    term.apply_palette(&palette);
    let mut motion = Motion::default();
    motion.set_device_scale(scale);
    use mt_core::Field;
    motion.set_keypress(settings.get(Field::Keypress).as_text().unwrap_or("rise"));
    motion.set_cursor_blink(profile.as_ref().map_or_else(
        || settings.get(Field::CursorBlink).as_bool().unwrap_or(true),
        |p| matches!(p.get("cursor", "blink"), Some("yes" | "true" | "on")),
    ));
    motion.set_smooth_scrolling(
        settings
            .get(Field::SmoothScrolling)
            .as_bool()
            .unwrap_or(true),
    );
    motion.set_intensity(settings.get(Field::Intensity).as_float().unwrap_or(1.) as f32);
    motion.set_cursor(
        settings
            .get(Field::CursorMotion)
            .as_text()
            .unwrap_or("ease"),
    );
    motion.set_decay(
        settings
            .get(Field::DecayMode)
            .as_text()
            .unwrap_or("shatter"),
    );
    motion.set_feed_lift(settings.get(Field::FeedLift).as_text().unwrap_or("smooth"));
    let reduce = settings.get(Field::ReduceMotion);
    let duration = settings.get(Field::Duration).as_int().unwrap_or(240);
    motion.set_duration(if reduce.as_text() == Some("on") {
        0
    } else {
        duration
    });
    let mut frame = Frame::default();
    let mut suppress_commit = None::<Vec<u8>>;
    let mut dirty = true;
    let mut wait = 0;
    let mut blink_deadline = None;
    let mut replaced_pending = false;
    let mut next_input = 0;
    let mut measured_surface = false;
    let mut probe = measure::Probe::default();
    let theme_watch = theme::Watch::start(&path, window::theme_wake).ok();
    let foot_watch = profile_path.canonicalize().ok().and_then(|p| {
        p.parent()
            .and_then(|dir| theme::Watch::start_levels(dir, window::theme_wake, 1).ok())
    });
    let poll_theme = theme_watch.is_none() || (profile.is_some() && foot_watch.is_none());
    // Re-read after installing the watch to close the startup race.
    let mut reload_theme = true;
    let mut next_theme = Instant::now() + Duration::from_secs(1);
    if measure {
        if !window.measure() {
            return Err("Could not initialize the compositor's presentation clock".into());
        }
    }
    let start = Instant::now();
    let mut deferred_input = None;
    'app: loop {
        let previous_size = size;
        let mut resize = false;
        let mut font_changed = false;
        let mut sent_key = false;
        let mut event = deferred_input.take().or_else(|| window.event(wait));
        while let Some(ev) = event {
            // Coalesce successive zoom steps, but publish the new PTY geometry
            // before forwarding any following input to the application.
            if resize || size != previous_size {
                let needs_geometry = match &ev {
                    Event::Key(key, mods, _, shifted) => {
                        keys::font_zoom(*key, *shifted, *mods).is_none()
                    }
                    Event::Text(_) | Event::Drop(..) | Event::Pointer(..) => true,
                    _ => false,
                };
                if needs_geometry {
                    deferred_input = Some(ev);
                    break;
                }
            }
            let now = start.elapsed().as_millis() as u32;
            match ev {
                Event::Quit => break 'app,
                Event::Resize => resize = true,
                Event::Paint => dirty = true,
                Event::Theme => reload_theme = true,
                Event::Drop(data, uris) if !measure => {
                    let paste = drop::paste(&data, uris, term.alternate(), term.bracketed_paste());
                    if !term.send(&paste) {
                        eprintln!("OmaTerm: PTY could not accept the drop");
                    }
                }
                Event::Clipboard(data) if !measure => {
                    term.send(&keys::paste(&data, term.bracketed_paste()));
                }
                Event::Text(data) if !measure => {
                    if suppress_commit.take().as_ref() != Some(&data) {
                        sent_key |= write_key(&mut term, &mut motion, &data, now);
                    }
                }
                Event::Key(key, mods, scan, shifted) if !measure => {
                    suppress_commit = None;
                    if let Some(zoom) = keys::font_zoom(key, shifted, mods) {
                        size = match zoom {
                            0 => base_size,
                            step => (size + f32::from(step) * 0.5).clamp(6., 96.),
                        };
                        suppress_commit =
                            char::from_u32(shifted).map(|c| c.to_string().into_bytes());
                    } else if let Some(action) = keys::clipboard_shortcut(key, mods, scan)
                        .filter(|_| profile.is_some() || !matches!(scan, 124 | 125))
                    {
                        match action {
                            keys::Clipboard::Copy => {
                                if let Some(text) = term.selected_text() {
                                    window::copy(&text);
                                }
                            }
                            keys::Clipboard::Paste => {
                                let text = window::clipboard();
                                if !text.is_empty() {
                                    term.send(&keys::paste(&text, term.bracketed_paste()));
                                }
                            }
                        }
                    } else if let Some(bytes) = keys::foot_return(
                        mods,
                        key,
                        shifted_return.as_deref(),
                        alt_shifted_return.as_deref(),
                    )
                    .map(<[u8]>::to_vec)
                    .or_else(|| keys::encode(key, mods, scan, shifted, term.key_modes()))
                    {
                        if let Some(ch) = char::from_u32(shifted).filter(|ch| !ch.is_control()) {
                            suppress_commit = Some(ch.to_string().into_bytes());
                        }
                        if term.send(&bytes) {
                            let physical_input = if scan == 76 {
                                b"\x1b[3~".as_slice()
                            } else if scan == 42 {
                                b"\x7f".as_slice()
                            } else {
                                &bytes
                            };
                            motion.note_input(physical_input, now);
                            sent_key = true;
                        }
                    }
                }
                Event::Pointer(kind, x, y, mods) if !measure => {
                    let local_wheel = match kind {
                        model::Pointer::Wheel(lines) => lines,
                        _ => 0,
                    };
                    let (left, top, _, _) = gpu.content_bounds(window.size());
                    if !term.pointer(
                        kind,
                        (x - left as f32).max(0.),
                        (y - top as f32).max(0.),
                        gpu.cell_size(),
                        mods,
                    ) && local_wheel != 0
                    {
                        wheel_remainder += local_wheel as f32 * wheel;
                        let lines = wheel_remainder.trunc() as i32;
                        wheel_remainder -= lines as f32;
                        if lines != 0 {
                            term.scroll(lines);
                        }
                    }
                }
                Event::Focus(focused) if !measure => term.focus(focused),
                _ => {}
            }
            event = window.event(0);
        }
        if resize || size != previous_size {
            let pixels = window.size();
            if pixels.0 > 0 && pixels.1 > 0 {
                if fullscreen != window.fullscreen() {
                    fullscreen = window.fullscreen();
                    gpu.set_background_alpha(if fullscreen { 1. } else { alpha });
                    let blur = blur_enabled && alpha < 1. && !fullscreen;
                    if blur != requested_blur {
                        requested_blur = blur;
                        window.set_blur(blur);
                    }
                }
                let next_scale = window.scale();
                if (next_scale - scale).abs() > 0.001 || size != previous_size {
                    scale = next_scale;
                    gpu.set_scale(scale);
                    if let Some(p) = &profile {
                        gpu.set_foot_font(p.font().0, size, 96., p.padding())?;
                    } else {
                        gpu.set_font_size(size * scale)?;
                    }
                    font_changed = true;
                    motion.set_device_scale(scale);
                }
                gpu.resize(pixels.0, pixels.1);
                let grid = dimensions(&gpu, pixels);
                if grid != (frame.cols, frame.rows) {
                    term.resize(grid.0, grid.1);
                }
                let (w, h) = gpu.cell_size();
                term.set_cell_size(w.round() as u16, h.round() as u16);
                dirty = true;
            }
        }
        let sampled_at = Instant::now();
        let now = sampled_at.duration_since(start).as_millis() as u32;
        let (phase, period, bytes) = measure::workload(now);
        if measure && now >= next_input {
            if !bytes.is_empty() {
                if !measured_surface {
                    let (width, height) = window.size();
                    let presentation = if gpu.can_replace_frame() {
                        "mailbox"
                    } else {
                        "fifo"
                    };
                    println!(
                        "surface={width}x{height} grid={}x{} scale={scale} present_mode={presentation}",
                        frame.cols, frame.rows
                    );
                    measured_surface = true;
                }
                probe.sent(phase);
                sent_key |= write_key(&mut term, &mut motion, bytes, now);
            }
            next_input = now + period;
        }
        if reload_theme || (poll_theme && Instant::now() >= next_theme) {
            reload_theme = false;
            if let Ok(mut next_palette) = theme::read(&path) {
                if profile.is_some() {
                    if let Ok(Some(p)) = foot::Profile::load(&profile_path) {
                        p.apply_colors(&mut next_palette);
                        let opacity = p.opacity();
                        if opacity != alpha {
                            alpha = opacity;
                            gpu.set_background_alpha(if fullscreen { 1. } else { alpha });
                            dirty = true;
                        }
                        blur_enabled = p.blur();
                        let blur = blur_enabled && alpha < 1. && !fullscreen;
                        if blur != requested_blur {
                            requested_blur = blur;
                            window.set_blur(blur);
                            dirty = true;
                        }
                    } else {
                        if let Some(p) = &profile {
                            p.apply_colors(&mut next_palette);
                        }
                    }
                }
                if next_palette != palette {
                    palette = next_palette;
                    term.apply_palette(&palette);
                }
            }
            next_theme = Instant::now() + Duration::from_secs(1);
        }
        let (cw, ch) = gpu.cell_size();
        let updated = term.poll_at(now);
        if updated || font_changed {
            let mut next = term.next_frame(&palette, &mut frame);
            next.cursor_shape = next.cursor_shape.or(cursor_shape);
            motion.update(&frame, &next, now, cw, ch);
            term.recycle_frame(&mut frame);
            frame = next;
            dirty = true;
        }
        if !measure {
            let child_title = if term.title().is_empty() {
                title
            } else {
                term.title()
            };
            if child_title != current_title {
                window.set_title(child_title);
                current_title.clear();
                current_title.push_str(child_title);
            }
        }
        let active = motion.active(now);
        let mut retry_ms = None;
        let pending = window.awaiting_frame();
        if !pending {
            replaced_pending = false;
        }
        if sent_key {
            // Input also restarts the caret in programs with PTY echo disabled.
            dirty |= frame.cursor.is_some() && !motion.caret().visible();
            blink_deadline = motion
                .next_blink_ms(now)
                .map(|delay| sampled_at + Duration::from_millis(u64::from(delay)));
        }
        if blink_deadline.is_some_and(|d| Instant::now() >= d) {
            dirty = true;
            blink_deadline = None;
        }
        // Mailbox can replace one queued animation sample with fresh PTY output.
        // Limit this to one per callback so a flooded PTY cannot spin on acquisition.
        let replace = pending && !replaced_pending && updated && gpu.can_replace_frame();
        if (dirty || active) && (!pending || replace) {
            motion.advance(now);
            if let Some((first, end)) = motion.missing_history() {
                motion.supply_history(term.history_rows(first, end));
            }
            let presented = gpu.render(&frame, &motion, now, || {
                if measure {
                    window.feedback(probe.frame(phase, term.title()));
                }
                window.request_frame();
            })?;
            if presented {
                replaced_pending = replace;
                blink_deadline = motion
                    .next_blink_ms(now)
                    .map(|delay| sampled_at + Duration::from_millis(u64::from(delay)));
            } else {
                retry_ms = Some(16);
            }
            dirty = !presented || active; // present the settled position once after an animation expires
        }
        if term.exited() || (measure && now >= 7900) {
            break;
        }
        wait = if term.pending() {
            0
        } else if let Some(retry) = retry_ms {
            retry
        } else if dirty && !window.awaiting_frame() {
            0
        } else {
            let timer = term.sync_timeout(now).unwrap_or(i32::MAX as u32) as i32;
            if poll_theme { timer.min(1000) } else { timer }
        };
        if let Some(deadline) = blink_deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            wait = wait.min(remaining.as_micros().div_ceil(1000) as i32);
        }
        if measure {
            wait = wait.min(next_input.saturating_sub(now) as i32);
        }
    }
    if measure {
        measure::report(&probe)?;
    }
    Ok(())
}

fn main() {
    if let Err(err) = run() {
        eprintln!("omaterm: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod reference {
    #[test]
    #[ignore = "requires the upstream keypress table from verification/check-keypress.sh"]
    fn compare_original_keypress() {
        let input =
            std::fs::read_to_string(std::env::var("MT_KEYPRESS_REFERENCE").unwrap()).unwrap();
        let kinds = [
            "off", "fade", "rise", "pop", "extrude", "heat", "echo", "drop", "ink", "squeeze",
        ];
        let mut count = 0;
        let mut worst = 0.0f32;
        for (index, line) in input.lines().enumerate() {
            let row: Vec<f32> = line
                .split_whitespace()
                .map(|v| v.parse().unwrap())
                .collect();
            assert_eq!(row.len(), 11);
            assert_eq!(row[0], (index / 580) as f32);
            let e =
                crate::motion::reference_keypress(kinds[index / 580], row[2], row[1], [12.5, 27.0]);
            let rust = [
                e.alpha,
                e.offset[0],
                e.offset[1],
                e.scale[0],
                e.scale[1],
                e.anchor[0],
                e.anchor[1],
                e.warm,
            ];
            for (a, b) in rust.iter().zip(&row[3..]) {
                let err = (a - b).abs();
                assert!(
                    err <= 0.00005,
                    "sample {index}, {}: {a} vs {b}",
                    kinds[index / 580]
                );
                worst = worst.max(err);
            }
            count += 1;
        }
        assert_eq!(count, 5800);
        println!(
            "{} samples, {} scalar comparisons, max absolute error {worst}",
            count,
            count * 8
        );
    }
}
