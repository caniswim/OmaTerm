//! Input and feed motion for the Linux grid. Cursor, scroll, variant definitions and
//! the deterministic particle generator are the original mt-gpu modules (MIT).
//! The platform clock and this view adapter bind them to the same mt-core events.
use crate::model::{Cell, Frame};
use std::collections::{BTreeMap, VecDeque};

// These shared upstream modules include modes and controls for other surfaces.
#[allow(dead_code)]
mod cursor;
#[allow(dead_code)]
mod decay;
mod keypress;
mod prompt;
#[allow(dead_code)]
mod scroll;
#[allow(dead_code)]
mod variants;
pub use decay::Particle;
use decay::{DecayOrigins, DecayPool, DecaySpawn, InputDecayGate};
pub use keypress::Entrance;
pub use variants::CursorMotion;
use variants::{Decay, FeedLift, Keypress};

#[derive(Clone, Copy)]
struct Birth {
    index: usize,
    at: u32,
}

pub struct Motion {
    keypress: Keypress,
    decay: Decay,
    lift: FeedLift,
    speed: f32,
    intensity: f32,
    smooth_scrolling: bool,
    cursor_blink: bool,
    cursor_blink_override: Option<bool>,
    blinking_text: bool,
    settle: Option<(u32, Vec<u16>, Vec<u16>)>,
    device_scale: f32,
    cell: [f32; 2],
    prompt: prompt::PromptEdits,
    typed: InputDecayGate,
    erased: InputDecayGate,
    births: VecDeque<Birth>,
    echo_birth: Option<Birth>,
    pool: DecayPool,
    scroll: scroll::ScrollAnimator,
    caret: cursor::Cursor,
    cursor_motion: CursorMotion,
    has_cursor: bool,
    last_advance: Option<u32>,
    wall_ms: u64,
    feed_top: i64,
    rows: usize,
    view_offset: usize,
    outgoing: BTreeMap<i64, Vec<Cell>>,
}

impl Default for Motion {
    fn default() -> Self {
        let speed = variants::duration_scale(240);
        let mut caret = cursor::Cursor::new();
        caret.set_variant(CursorMotion::Ease, f64::from(speed));
        Self {
            keypress: Keypress::Rise,
            decay: Decay::Shatter,
            lift: FeedLift::Smooth,
            speed,
            intensity: 1.0,
            smooth_scrolling: true,
            cursor_blink: true,
            cursor_blink_override: None,
            blinking_text: false,
            settle: None,
            device_scale: 1.0,
            cell: [1.0; 2],
            prompt: prompt::PromptEdits::default(),
            typed: InputDecayGate::default(),
            erased: InputDecayGate::default(),
            births: VecDeque::with_capacity(8),
            echo_birth: None,
            pool: DecayPool::new(),
            scroll: scroll::ScrollAnimator::new(),
            caret,
            cursor_motion: CursorMotion::Ease,
            has_cursor: false,
            last_advance: None,
            wall_ms: 0,
            feed_top: 0,
            rows: 0,
            view_offset: 0,
            outgoing: BTreeMap::new(),
        }
    }
}

impl Motion {
    pub fn set_device_scale(&mut self, device_scale: f32) {
        self.device_scale = device_scale.max(0.01);
    }

    pub fn set_keypress(&mut self, kind: &str) {
        self.keypress = Keypress::parse(kind);
    }

    pub fn set_decay(&mut self, kind: &str) {
        self.decay = Decay::parse(kind).for_one_glyph();
        self.pool.clear();
    }

    pub fn set_smooth_scrolling(&mut self, enabled: bool) {
        self.smooth_scrolling = enabled;
    }
    pub fn set_cursor_blink(&mut self, enabled: bool) {
        self.cursor_blink = enabled;
    }
    pub fn set_intensity(&mut self, intensity: f32) {
        self.intensity = intensity.clamp(0.0, 1.8);
    }
    pub fn intensity(&self) -> f32 {
        self.intensity
    }

    pub fn set_duration(&mut self, ms: i64) {
        self.speed = variants::duration_scale(ms);
        self.caret
            .set_variant(self.cursor_motion, f64::from(self.speed));
    }

    pub fn set_cursor(&mut self, mode: &str) {
        self.cursor_motion = CursorMotion::parse(mode);
        self.caret
            .set_variant(self.cursor_motion, f64::from(self.speed));
    }

    pub fn caret(&self) -> &cursor::Cursor {
        &self.caret
    }

    pub fn set_feed_lift(&mut self, mode: &str) {
        self.lift = FeedLift::parse(mode);
        if self.lift == FeedLift::Off {
            self.scroll.cancel_feed();
        }
    }

    pub fn particles(&self) -> &[Particle] {
        self.pool.particles()
    }
    /// Linux stores a Unicode scalar and its 1/3-pixel coverage bucket in the
    /// 24-bit slot where the Metal renderer stores a combined atlas index.
    pub fn particle_glyph(p: &Particle) -> Option<(char, u8)> {
        let slot = p.glyph_index();
        let scalar = (slot & 0x1f_ffff).checked_sub(1)?;
        Some((char::from_u32(scalar)?, (slot >> 21) as u8))
    }

    pub fn device_scale(&self) -> f32 {
        self.device_scale
    }
    pub fn particle_feed_shift(&self) -> f32 {
        self.pool.feed_shift(self.feed_origin())
    }

    fn wall_ms_at(&self, now_ms: u32) -> u64 {
        self.last_advance.map_or(u64::from(now_ms), |prev| {
            self.wall_ms + u64::from(now_ms.wrapping_sub(prev))
        })
    }

    pub fn note_input(&mut self, bytes: &[u8], now_ms: u32) {
        self.echo_birth = None;
        let now = self.wall_ms_at(now_ms) as f64 * 0.001;
        self.caret.note_keystroke(now);
        if self.prompt.enabled {
            self.prompt.note(bytes, now_ms);
            return;
        }
        if matches!(bytes, b"\x7f" | b"\x08" | b"\x1b[3~") {
            self.erased.arm(now);
        } else if let Ok(text) = std::str::from_utf8(bytes) {
            let mut chars = text.chars();
            if chars.next().is_some_and(|ch| !ch.is_control()) && chars.next().is_none() {
                self.typed.arm(now);
            }
        }
    }

    pub fn advance(&mut self, now_ms: u32) {
        self.wall_ms = self.wall_ms_at(now_ms);
        let dt = self
            .last_advance
            .replace(now_ms)
            .map_or(0.0, |prev| f64::from(now_ms.wrapping_sub(prev)) * 0.001);
        let dt = dt.min(0.048);
        self.scroll.advance(dt);
        let caret_blinks = self.cursor_blink_override.unwrap_or(self.cursor_blink);
        self.caret.set_blinks(caret_blinks);
        self.caret
            .update(self.wall_ms as f64 * 0.001, dt, caret_blinks);
        if self
            .settle
            .as_ref()
            .is_some_and(|(born, _, _)| now_ms.wrapping_sub(*born) >= 420)
        {
            self.settle = None;
        }
        if !self.scroll.feed_is_animating() && !self.scroll.is_animating() {
            self.outgoing.clear();
        }
    }

    pub fn next_blink_ms(&self, now_ms: u32) -> Option<u32> {
        let now = self.wall_ms_at(now_ms) as f64 * 0.001;
        let caret = self
            .has_cursor
            .then(|| {
                self.caret.next_blink_transition(
                    now,
                    self.cursor_blink_override.unwrap_or(self.cursor_blink),
                )
            })
            .flatten();
        let ink = (self.blinking_text && self.speed > 0.0)
            .then(|| cursor::next_cell_blink_transition(now));
        caret
            .into_iter()
            .chain(ink)
            .reduce(f64::min)
            .map(|next| ((next - now) * 1000.0).ceil().max(1.0) as u32)
    }

    pub fn blink_ink(&self, now_ms: u32) -> bool {
        self.speed <= 0.0 || cursor::cell_blink_on(self.wall_ms_at(now_ms) as f64 * 0.001)
    }

    pub fn reflow(&self, now_ms: u32) -> Option<(&[u16], &[u16], f32)> {
        let (born, cols, rows) = self.settle.as_ref()?;
        let p = f64::from(now_ms.wrapping_sub(*born)) / 420.;
        (p < 1.0).then(|| {
            (
                cols.as_slice(),
                rows.as_slice(),
                (1.0 - (1.0 - p).powi(3)) as f32,
            )
        })
    }

    pub fn cursor(&self, _now_ms: u32) -> Option<[f32; 2]> {
        (self.has_cursor && self.caret.visible()).then(|| self.caret.position().map(|x| x as f32))
    }

    pub fn feed_offset(&self, _now_ms: u32) -> f32 {
        self.offset_lines() as f32 * self.cell[1]
    }

    fn offset_lines(&self) -> f64 {
        self.scroll.feed_offset() + self.scroll.position() - self.view_offset as f64
    }

    // The final grid is submitted at its new location. During the journey, the
    // region before/after that snapshot is filled from the same absolute line IDs.
    fn uncovered_range(&self) -> std::ops::Range<i64> {
        let offset = self.offset_lines();
        let top = self.feed_top;
        let bottom = top + self.rows as i64;
        if offset > 0.0 {
            let from = top - offset.ceil() as i64;
            from.max(0)..(bottom - offset.floor() as i64).min(top)
        } else {
            (top - offset.ceil() as i64).max(bottom)..bottom - offset.floor() as i64
        }
    }

    pub fn missing_history(&self) -> Option<(i64, i64)> {
        let mut missing = self
            .uncovered_range()
            .filter(|row| !self.outgoing.contains_key(row));
        let from = missing.next()?;
        Some((from, missing.last().unwrap_or(from) + 1))
    }

    pub fn supply_history(&mut self, rows: Vec<(i64, Vec<Cell>)>) {
        self.outgoing.extend(rows);
    }

    pub fn outgoing_rows(&self) -> impl Iterator<Item = (isize, &[Cell])> {
        let range = self.uncovered_range();
        self.outgoing
            .range(range.start..range.end.max(range.start))
            .map(|(k, v)| ((k - self.feed_top) as isize, v.as_slice()))
    }

    /// Rows outside the small, physically credited input run keep stable glyph geometry.
    pub fn animates_row(&self, row: usize, cols: usize, now_ms: u32) -> bool {
        let cells = row * cols..(row + 1) * cols;
        self.births
            .iter()
            .any(|b| cells.contains(&b.index) && self.birth_live(*b, now_ms))
            || self
                .echo(now_ms)
                .is_some_and(|(i, _, _)| cells.contains(&i))
    }

    pub fn glyph(&self, index: usize, now_ms: u32) -> Entrance {
        let Some(birth) = self.births.iter().find(|b| b.index == index) else {
            return Entrance::default();
        };
        keypress::entrance(
            self.keypress,
            now_ms.wrapping_sub(birth.at) as f32 * 0.001,
            self.speed,
            self.cell,
        )
    }

    /// The optional shell-input Echo duplicates only the last printable nonspace.
    pub fn echo(&self, now_ms: u32) -> Option<(usize, f32, f32)> {
        let birth = self.echo_birth?;
        if self.keypress != Keypress::Echo || self.speed <= 0.0 {
            return None;
        }
        let t = now_ms.wrapping_sub(birth.at) as f32 / (220.0 * self.speed);
        if t >= 1.0 {
            return None;
        }
        let ease = 1.0 - (1.0 - t) * (1.0 - t);
        Some((birth.index, 1.0 + (2.3 - 1.0) * ease, 0.85 * (1.0 - ease)))
    }

    fn feed_origin(&self) -> f64 {
        (self.offset_lines() - self.feed_top as f64) * f64::from(self.cell[1])
    }

    pub fn active(&self, now_ms: u32) -> bool {
        self.reflow(now_ms).is_some()
            || self.scroll.feed_is_animating()
            || self.scroll.is_animating()
            || (self.has_cursor && self.caret.is_animating())
            || self.births.iter().any(|b| self.birth_live(*b, now_ms))
            || (self.wall_ms_at(now_ms) as f64 * 0.001) < self.pool.live_until
    }

    fn birth_live(&self, b: Birth, now_ms: u32) -> bool {
        f64::from(now_ms.wrapping_sub(b.at)) * 0.001
            < self.keypress.longest_seconds() * f64::from(self.speed)
    }

    pub fn update(&mut self, old: &Frame, new: &Frame, now_ms: u32, cell_w: f32, cell_h: f32) {
        // After an idle wait the elapsed wall time precedes this PTY event.
        // Do not charge it to the trajectory that starts with the current batch.
        if !self.active(now_ms) {
            self.wall_ms = self.wall_ms_at(now_ms);
            self.last_advance = Some(now_ms);
        }
        self.cell = [cell_w, cell_h];
        if new.software_cursor.is_none()
            && (!new.shell_input
                || new.view_offset != 0
                || new.cursor != old.cursor
                || new.alternate
                || old.cols != new.cols
                || old.rows != new.rows
                || self
                    .echo_birth
                    .is_some_and(|b| new.cells.get(b.index).is_none_or(|c| c.birth_ms != b.at)))
        {
            self.echo_birth = None;
        }
        self.has_cursor = new.cursor.is_some();
        self.cursor_blink_override = new.cursor_blink;
        self.blinking_text = new.cells.iter().any(|c| c.blink);
        if let Some((col, row)) = new.cursor {
            self.caret.move_to(col as u16, row as u16);
        }

        let old_top = old.total_scrolled as i64 - old.view_offset as i64;
        let top = new.total_scrolled as i64 - new.view_offset as i64;
        self.feed_top = top;
        self.rows = new.rows;
        self.view_offset = new.view_offset;
        self.prompt.enabled = new.software_cursor.is_some();
        if old.cols != new.cols || old.rows != new.rows || old.alternate != new.alternate {
            self.settle = if old.cols != new.cols && !new.alternate && self.speed > 0.0 {
                new.reflow
                    .as_ref()
                    .map(|(cols, rows)| (now_ms, cols.clone(), rows.clone()))
            } else {
                None
            };
            self.scroll.cancel_feed();
            self.scroll
                .snap_to(new.view_offset as f64, new.view_offset as f64);
            self.outgoing.clear();
            self.births.clear();
            self.pool.clear();
            self.erased.clear();
            self.typed.clear();
            self.prompt.clear();
            self.echo_birth = None;
            return;
        }
        if (top != old_top || old.view_offset != new.view_offset) && !new.alternate {
            self.scroll_rows(old, new, old_top, top);
        }
        if let (Some(before), Some(after)) = (old.software_cursor, new.software_cursor) {
            self.births.retain(|b| {
                now_ms.wrapping_sub(b.at) < 600
                    && old.cells[b.index].text == new.cells[b.index].text
            });
            if self
                .echo_birth
                .is_some_and(|echo| !self.births.iter().any(|b| b.index == echo.index))
            {
                self.echo_birth = None;
            }
            let edits = self.prompt.resolve(old, new, before, after, now_ms);
            for index in edits.inserted {
                let birth = Birth { index, at: now_ms };
                self.births.retain(|b| b.index != index);
                self.births.push_back(birth);
                if self.births.len() > 64 {
                    self.births.pop_front();
                }
                if self.keypress == Keypress::Echo {
                    self.echo_birth = Some(birth);
                }
            }
            for deletion in edits.deleted {
                self.spawn_deletion(deletion, now_ms);
            }
            return;
        }
        self.prompt.clear();
        if new.alternate || new.view_offset != 0 {
            self.births.clear();
            self.typed.clear();
            self.erased.clear();
            return;
        }
        let Some((col, row)) = new.cursor else {
            return;
        };
        let now = self.wall_ms_at(now_ms) as f64 * 0.001;

        // A typed run is at most eight adjoining cells on the caret's own row.
        // A copied, moved or subsequently repainted cell no longer has that birth.
        self.births.retain(|b| {
            new.cells.get(b.index).is_some_and(|c| c.birth_ms == b.at)
                && now_ms.wrapping_sub(b.at) < 600
        });
        if col > 0 && row < new.rows && col <= new.cols {
            let index = row * new.cols + col - 1;
            if let Some(cell) = new.cells.get(index)
                && cell.birth_ms == now_ms
                && self.typed.take(now, 1) > 0
            {
                self.births.retain(|b| {
                    b.index / new.cols == row && b.index.abs_diff(index) < 8 && b.index != index
                });
                if self.births.len() == 8 {
                    self.births.pop_front();
                }
                self.births.push_back(Birth {
                    index,
                    at: cell.birth_ms,
                });
                if self.keypress == Keypress::Echo
                    && new.shell_input
                    && !cell.text.trim().is_empty()
                {
                    self.echo_birth = Some(Birth {
                        index,
                        at: cell.birth_ms,
                    });
                }
            }
        }
        for d in new
            .deletions
            .iter()
            .filter(|d| usize::from(d.row) == row && usize::from(d.col) < new.cols)
        {
            if self.decay == Decay::Off || self.erased.take(now, 1) == 0 {
                break;
            }
            self.spawn_deletion(*d, now_ms);
        }
    }

    fn spawn_deletion(&mut self, d: mt_core::Deletion, now_ms: u32) {
        if self.decay == Decay::Off {
            return;
        }
        let [cell_w, cell_h] = self.cell;
        let now = self.wall_ms_at(now_ms) as f64 * 0.001;
        let feed_origin = self.feed_origin();
        let x = f32::from(d.col) * cell_w;
        let thirds = (x * 3.).round() as u32;
        let pen = (thirds / 3) as f32;
        let bucket = thirds % 3;
        let y = f32::from(d.row) * cell_h + self.feed_offset(now_ms);
        let [r, g, b, _] = d.fg.to_be_bytes();
        let duration = self.pool.spawn_mode(
            DecaySpawn {
                origins: DecayOrigins {
                    glyph: [pen, y],
                    fragments: [x, y],
                },
                cell: self.cell,
                display_scale: self.device_scale,
                glyph: (d.ch as u32 + 1) | (bucket << 21),
                birth_ms: now_ms,
                colour: [f32::from(r), f32::from(g), f32::from(b), 255.0],
                motion_scale: self.speed,
                feed_origin,
                pinned: false,
            },
            self.decay,
        );
        self.pool.live_until = self.pool.live_until.max(now + f64::from(duration));
    }

    fn scroll_rows(&mut self, old: &Frame, new: &Frame, old_top: i64, top: i64) {
        let delta = top - old_top;
        // Keep the old and new pictures overlapping even when the lift immediately
        // retargets. Only rows outside the new viewport need a separate buffer.
        if new.view_offset != old.view_offset {
            if !self.smooth_scrolling || self.speed <= 0.0 {
                self.scroll.cancel_feed();
                self.scroll
                    .snap_to(new.view_offset as f64, new.view_offset as f64);
            } else if old.view_offset > 0
                && top == old_top
                && new.total_scrolled >= old.total_scrolled
            {
                self.scroll.follow_history(
                    (new.total_scrolled - old.total_scrolled) as f64,
                    new.view_offset as f64,
                );
            } else {
                self.scroll.cancel_feed();
                self.scroll
                    .glide_to(new.view_offset as f64, new.view_offset as f64);
            }
        } else if new.view_offset == 0
            && self.lift != FeedLift::Off
            && (delta as f64).abs() <= scroll::FEED_SMOOTH_LINES
        {
            self.scroll.note_feed(
                delta as f64,
                f64::from(self.speed),
                self.lift == FeedLift::Spring,
            );
        }
        let end = top + new.rows as i64;
        for (row, cells) in old.cells.chunks(old.cols.max(1)).enumerate() {
            let id = old_top + row as i64;
            if id < top || id >= end {
                self.outgoing.entry(id).or_insert_with(|| cells.to_vec());
            }
        }
        // Beyond the current journey all rows can be looked up by line ID again.
        let offset = self.offset_lines();
        let min = top - offset.max(0.0).ceil() as i64;
        let max = end - offset.min(0.0).floor() as i64;
        self.outgoing
            .retain(|id, _| (*id < top || *id >= end) && *id >= min && *id < max);
    }
}

/// Same entry point as the original keypress.h function, including unscaled age in seconds.
#[cfg(test)]
pub fn reference_keypress(kind: &str, age: f32, speed: f32, cell: [f32; 2]) -> Entrance {
    keypress::entrance(Keypress::parse(kind), age, speed, cell)
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use mt_core::Deletion;

    fn frame() -> Frame {
        Frame {
            cols: 4,
            rows: 2,
            cells: vec![Cell::default(); 8],
            cursor: Some((0, 0)),
            ..Default::default()
        }
    }

    #[test]
    fn physical_key_and_current_model_birth_must_match() {
        let old = frame();
        let mut new = old.clone();
        let mut m = Motion::default();
        new.cells[1].birth_ms = 100;
        new.cells[1].text = String::from("X");
        new.cursor = Some((2, 0));
        m.update(&old, &new, 100, 10., 24.);
        assert_eq!(m.glyph(1, 100).alpha, 1.0);
        m.note_input(b"X", 100);
        m.update(&old, &new, 100, 10., 24.);
        assert_eq!(m.glyph(1, 100).alpha, 0.0);
        assert_eq!(m.glyph(1, 100).offset, [0., 5.]);
        assert_eq!(m.glyph(1, 240).alpha, 1.0);
        assert_eq!(m.glyph(0, 100).alpha, 1.0);
        m.note_input(b"Pasted text", 200);
        new.cells[2].birth_ms = 200;
        new.cursor = Some((3, 0));
        m.update(&old, &new, 200, 10., 24.);
        assert_eq!(m.glyph(2, 200).alpha, 1.0);
        m.note_input(b"Y", 201);
        new.cells[3].birth_ms = 602;
        new.cursor = Some((4, 0));
        m.update(&old, &new, 602, 10., 24.);
        assert_eq!(m.glyph(3, 602).alpha, 1.0);
    }

    #[test]
    fn echo_only_repeats_the_most_recent_shell_glyph() {
        let mut m = Motion::default();
        m.set_keypress("echo");
        let mut old = frame();
        old.shell_input = true;
        let mut typed = old.clone();
        typed.cells[0].birth_ms = 100;
        typed.cells[0].text = "é".into();
        typed.cursor = Some((1, 0));
        m.note_input("é".as_bytes(), 99);
        m.update(&old, &typed, 100, 10., 24.);
        assert_eq!(m.echo(100), Some((0, 1., 0.85)));
        let (_, s, a) = m.echo(200).unwrap();
        assert!(s > 1. && a < 0.85);
        assert_eq!(m.echo(400), None);
        m.note_input(b" ", 210);
        assert_eq!(m.echo(210), None);
        let mut space = typed.clone();
        space.cells[1].text = " ".into();
        space.cells[1].birth_ms = 211;
        space.cursor = Some((2, 0));
        m.update(&typed, &space, 211, 10., 24.);
        assert_eq!(m.echo(211), None);
        let mut tui = space.clone();
        tui.shell_input = false;
        tui.cells[2].text = "X".into();
        tui.cells[2].birth_ms = 240;
        tui.cursor = Some((3, 0));
        m.note_input(b"X", 239);
        m.update(&space, &tui, 240, 10., 24.);
        assert_eq!(m.echo(240), None);
    }

    #[test]
    fn resize_settle_and_blink_have_independent_deadlines() {
        let old = frame();
        let mut new = old.clone();
        new.cols = 2;
        new.cells.truncate(4);
        new.cursor = None;
        new.reflow = Some((vec![2, 3, 0, 1], vec![0, 1]));
        new.cells[0].blink = true;
        let mut m = Motion::default();
        m.update(&old, &new, 100, 10., 24.);
        let (cols, _, p) = m.reflow(100).unwrap();
        assert_eq!(cols, [2, 3, 0, 1]);
        assert_eq!(p, 0.);
        assert_eq!(m.reflow(310).unwrap().2, 0.875);
        assert!(m.reflow(520).is_none());
        m.advance(100);
        let delay = m.next_blink_ms(100).unwrap();
        assert!(m.blink_ink(100));
        assert!(!m.blink_ink(100 + delay));
        let still = Frame {
            reflow: None,
            ..new.clone()
        };
        m.update(&new, &still, 120, 10., 24.);
        assert!(m.reflow(120).is_some());
    }

    #[test]
    fn deletion_draws_recorded_original_glyph_and_fourteen_ballistic_fragments() {
        let old = frame();
        let mut new = old.clone();
        new.deletions = vec![
            Deletion {
                col: 1,
                row: 1,
                ch: 'Z',
                fg: 0xffffffff,
            },
            Deletion {
                col: 1,
                row: 0,
                ch: 'é',
                fg: 0x010203ff,
            },
        ];
        let mut m = Motion::default();
        m.note_input(b"\x7f", 40);
        m.update(&old, &new, 45, 10., 24.);
        assert_eq!(m.particles().len(), 15);
        let ghost = &m.particles()[0];
        assert_eq!(ghost.glyph_index(), 'é' as u32 + 1);
        assert_eq!(ghost.origin, [10., 0.]);
        assert_eq!(ghost.velocity, [0., -6.]);
        assert_eq!(ghost.colour, [1., 2., 3., 255.]);
        assert!(
            m.particles()[1..]
                .iter()
                .all(|p| p.glyph == 0 && p.birth_ms == 45)
        );
        m.update(&old, &new, 49, 10., 24.);
        assert_eq!(m.particles().len(), 15);
        m.note_input(b"\x7f", 100);
        new.alternate = true;
        m.update(&old, &new, 102, 10., 24.);
        assert!(m.particles().is_empty());
    }

    #[test]
    fn fractional_pen_stays_in_the_same_third_pixel_bucket_when_deleted() {
        let old = frame();
        let mut new = old.clone();
        new.deletions.push(Deletion {
            col: 1,
            row: 0,
            ch: 'R',
            fg: 0xffffffff,
        });
        for (width, pen, bucket) in [(12.2, 12., 1), (12.6, 12., 2), (12.9, 13., 0)] {
            let mut m = Motion::default();
            m.note_input(b"\x7f", 0);
            m.update(&old, &new, 1, width, 24.);
            let particle = &m.particles()[0];
            assert_eq!(particle.origin[0], pen);
            assert_eq!(Motion::particle_glyph(particle), Some(('R', bucket)));
        }
    }

    #[test]
    fn feed_composes_on_retarget_and_preserves_the_visible_old_rows() {
        let mut m = Motion::default();
        let old = frame();
        let mut new = old.clone();
        new.total_scrolled = 1;
        m.update(&old, &new, 8, 10., 24.);
        assert_eq!(m.feed_offset(8), 24.);
        assert_eq!(m.outgoing_rows().map(|(r, _)| r).collect::<Vec<_>>(), [-1]);
        assert_eq!(m.missing_history(), None);
        m.advance(8);
        m.advance(30);
        let before = m.feed_offset(30);
        assert!(before > 0. && before < 24.);
        let mut next = new.clone();
        next.total_scrolled = 2;
        m.update(&new, &next, 30, 10., 24.);
        assert!((m.feed_offset(30) - before - 24.).abs() < 1e-4);
        for now in (40..450).step_by(8) {
            m.advance(now);
        }
        assert_eq!(m.feed_offset(450), 0.);
        assert_eq!(m.outgoing_rows().count(), 0);
    }

    #[test]
    fn scrolling_into_history_fills_the_incoming_gap_in_both_directions() {
        let mut m = Motion::default();
        let mut old = frame();
        old.total_scrolled = 100;
        let mut new = old.clone();
        new.view_offset = 10;
        m.update(&old, &new, 0, 10., 24.);
        assert_eq!(m.feed_offset(0), -240.);
        assert_eq!(m.missing_history(), None);
        m.advance(8);
        m.advance(16);
        let (a, b) = m.missing_history().unwrap();
        assert!(a >= 90 && b <= 100);
        m.supply_history((a..b).map(|id| (id, vec![Cell::default(); 4])).collect());
        assert_eq!(m.missing_history(), None);
    }
}
