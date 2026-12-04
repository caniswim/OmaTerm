use crate::theme::Palette;
use mt_core::{Deletion, GridSource, Session, WinSize, default_theme, ext_flags};
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    pub fg: [u8; 3],
    pub bg: [u8; 3],
    pub flags: u16,
    pub birth_ms: u32,
    pub blink: bool,
    pub opaque_background: bool,
    pub underline_color: Option<[u8; 3]>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    pub cols: usize,
    pub rows: usize,
    pub cells: Vec<Cell>,
    /// Nonzero serial per row. Stable while every cell in the row is identical.
    pub row_versions: Vec<u64>,
    pub(crate) parser_batch: u64,
    /// (column, row) in the visible grid.
    pub cursor: Option<(usize, usize)>,
    /// Input anchor of a TUI prompt that redraws its own text.
    pub prompt_cursor: Option<usize>,
    pub bg: [u8; 3],
    pub accent: [u8; 3],
    pub dim: [u8; 3],
    pub cursor_color: [u8; 3],
    pub cursor_shape: Option<mt_core::CursorShape>,
    pub cursor_blink: Option<bool>,
    pub total_scrolled: u64,
    pub view_offset: usize,
    pub alternate: bool,
    pub shell_input: bool,
    pub repaint: bool,
    pub reflow: Option<(Vec<u16>, Vec<u16>)>,
    pub deletions: Vec<Deletion>,
}

#[derive(Clone, Copy, Debug)]
pub enum Pointer {
    Down(u8),
    Up(u8),
    Move,
    Wheel(i32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Selection {
    anchor: (u64, u16),
    head: (u64, u16),
}

impl Selection {
    fn endpoints(self) -> ((u64, u16), (u64, u16)) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }
}

pub struct Terminal {
    selection: Option<Selection>,
    held_button: Option<u8>,
    session: Session,
    repaint: bool,
    dirty: bool,
    sync_since: Option<u32>,
    dirty_rows: Vec<u16>,
    spare: Frame,
    next_row_version: u64,
    last_selection: Option<Selection>,
    refresh_all: bool,
}

fn size(cols: usize, rows: usize, cell_pixels: (u16, u16)) -> WinSize {
    let cols = cols.clamp(1, u16::MAX as usize) as u16;
    let rows = rows.clamp(1, u16::MAX as usize) as u16;
    WinSize {
        cols,
        rows,
        width_px: cols.saturating_mul(cell_pixels.0),
        height_px: rows.saturating_mul(cell_pixels.1),
    }
}

fn packed(rgb: [u8; 3]) -> u32 {
    u32::from_be_bytes([rgb[0], rgb[1], rgb[2], 255])
}

fn unpacked(color: u32) -> [u8; 3] {
    let [r, g, b, _] = color.to_be_bytes();
    [r, g, b]
}

impl Cell {
    fn refresh(
        &mut self,
        session: &Session,
        source: Option<mt_core::SourceCell>,
        fg: [u8; 3],
        bg: [u8; 3],
    ) {
        // Reuse the per-cell allocation when either grid receives another glyph.
        self.text.clear();
        let Some(cell) = source else {
            self.fg = fg;
            self.bg = bg;
            self.flags = 0;
            self.birth_ms = 0;
            self.blink = false;
            self.opaque_background = false;
            self.underline_color = None;
            return;
        };
        if !cell.is_wide_trail() && cell.ext & ext_flags::HIDDEN == 0 {
            if cell.cluster != mt_core::NO_CLUSTER {
                self.text.extend(session.cluster(cell.cluster));
            } else if cell.ch != '\0' && (cell.ch != ' ' || cell.marks[0] != '\0') {
                self.text.push(cell.ch);
                self.text
                    .extend(cell.marks.into_iter().take_while(|&ch| ch != '\0'));
            }
        }
        self.fg = unpacked(cell.fg);
        self.bg = if cell.bg & 255 == 0 {
            bg
        } else {
            unpacked(cell.bg)
        };
        self.flags = cell.flags;
        self.birth_ms = cell.birth_ms;
        self.blink = cell.ext & ext_flags::BLINK != 0;
        self.opaque_background = cell.ext & ext_flags::INVERSE != 0;
        self.underline_color =
            (cell.ul_colour != mt_core::screen::NO_UL_COLOUR).then(|| unpacked(cell.ul_colour));
    }
}

impl Terminal {
    pub fn new(cols: usize, rows: usize, command: Option<&[String]>) -> Result<Self, String> {
        Self::with_profile(cols, rows, command, None, None)
    }

    pub fn with_profile(
        cols: usize,
        rows: usize,
        command: Option<&[String]>,
        term_name: Option<&str>,
        history: Option<usize>,
    ) -> Result<Self, String> {
        let size = size(cols, rows, (0, 0));
        mt_core::set_shell_settings(mt_core::ShellSettings::UserConfig);
        let identity = mt_core::pty::ChildTerminal {
            term: term_name,
            program: "OmaTerm",
            version: env!("CARGO_PKG_VERSION"),
        };
        let mut session = Session::spawn_profile(size, default_theme(), command, identity)
            .map_err(|e| format!("could not start PTY: {e}"))?;
        if let Some(lines) = history {
            session.set_history_limit(lines);
        }
        Ok(Self {
            session,
            dirty: true,
            selection: None,
            held_button: None,
            repaint: false,
            sync_since: None,
            dirty_rows: Vec::new(),
            spare: Frame::default(),
            next_row_version: 1,
            last_selection: None,
            refresh_all: true,
        })
    }

    pub fn apply_palette(&mut self, palette: &Palette) {
        let theme = mt_core::Theme {
            fg: packed(palette.fg),
            bg: packed(palette.bg),
            accent: packed(palette.accent),
            dim: packed(palette.ansi[8]),
            link: packed(palette.ansi[4]),
            warn: packed(palette.ansi[3]),
            err: packed(palette.ansi[1]),
            ok: packed(palette.ansi[2]),
            material: None,
            ..default_theme()
        };
        let was_dark = self.session.term().theme().is_dark();
        self.session.set_theme(theme);
        self.session.set_ansi_palette(palette.ansi.map(packed));
        self.session.set_color_scheme(theme.is_dark());
        if was_dark != theme.is_dark()
            && let Some(report) = self.session.color_scheme_report()
        {
            self.session.write(report);
        }
        self.session.set_shell_theme(theme);
        self.refresh_all = true;
        self.dirty = true;
    }

    pub fn title(&self) -> &str {
        self.session.title()
    }

    pub fn set_waker(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.session.set_output_waker(wake);
    }

    pub fn sync_timeout(&self, now_ms: u32) -> Option<u32> {
        self.sync_since
            .map(|started| 150_u32.saturating_sub(now_ms.wrapping_sub(started)))
    }

    pub fn pending(&self) -> bool {
        self.session.has_pending()
    }

    pub fn send(&mut self, bytes: &[u8]) -> bool {
        if self.selection.take().is_some() {
            self.dirty = true;
        }
        if !self.session.is_at_bottom() {
            self.session.scroll_to_bottom();
            self.dirty = true;
        }
        self.session.write(bytes)
    }

    pub fn poll_at(&mut self, now_ms: u32) -> bool {
        let old_screen = self.session.is_alternate_screen();
        let cursor_style = (self.session.cursor_shape(), self.session.cursor_blink());
        let colors_before = (
            self.session.term().theme().fg,
            self.session.term().theme().bg,
        );
        let update = self.session.pump(now_ms);
        if colors_before
            != (
                self.session.term().theme().fg,
                self.session.term().theme().bg,
            )
        {
            self.refresh_all = true;
            self.dirty = true;
        }
        if old_screen != self.session.is_alternate_screen() || update.reset {
            self.selection = None;
            self.refresh_all = true;
            self.dirty = true;
        }
        self.dirty |= cursor_style != (self.session.cursor_shape(), self.session.cursor_blink());
        self.dirty |= update.changed || update.reset || update.semantic_changed;
        self.repaint |= update.repainted;
        if self.session.synchronized_output() {
            let start = self.sync_since.get_or_insert(now_ms);
            if now_ms.wrapping_sub(*start) < 150 && !self.session.child_exited {
                return false;
            }
            self.session.end_synchronized_output();
            self.dirty = true;
        }
        self.sync_since = None;
        std::mem::take(&mut self.dirty)
    }

    pub fn exited(&self) -> bool {
        self.session.output_finished()
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        self.session
            .resize(size(cols, rows, self.session.cell_size()), false);
        if self.session.wants_in_band_size_reports() {
            let mut report = Vec::new();
            if self.session.in_band_size_report(&mut report) {
                self.session.write(&report);
            }
        }
        self.dirty = true;
    }

    pub fn set_cell_size(&mut self, width_px: u16, height_px: u16) {
        self.session.set_cell_size(width_px, height_px);
        self.session.notify_resize(size(
            self.session.cols() as usize,
            self.session.rows() as usize,
            (width_px, height_px),
        ));
    }

    pub fn key_modes(&self) -> crate::keys::KeyModes {
        let protocol = self.session.keyboard_protocol();
        crate::keys::KeyModes {
            cursor: self.session.application_cursor(),
            keypad: self.session.application_keypad(),
            newline: self.session.newline_mode(),
            kitty: protocol.kitty_flags(),
            modify_other_keys: protocol.modify_other_keys(),
        }
    }
    pub fn alternate(&self) -> bool {
        self.session.is_alternate_screen()
    }
    pub fn bracketed_paste(&self) -> bool {
        self.session.bracketed_paste()
    }

    pub fn focus(&self, focused: bool) {
        if let Some(bytes) = self.session.focus_report(focused) {
            self.session.write(bytes);
        }
    }

    pub fn pointer(
        &mut self,
        action: Pointer,
        x_px: f32,
        y_px: f32,
        cell_size: (f32, f32),
        mods: u32,
    ) -> bool {
        use mt_core::{Button, MouseEvent, MouseModifiers};
        let col = ((x_px / cell_size.0).floor() as u16).min(self.session.cols() - 1);
        let row = ((y_px / cell_size.1).floor() as u16).min(self.session.rows() - 1);
        let (kind, code, count) = match action {
            Pointer::Down(button) => {
                self.held_button = Some(button);
                (MouseEvent::Press, button, 1)
            }
            Pointer::Up(button) => {
                self.held_button = None;
                (MouseEvent::Release, button, 1)
            }
            Pointer::Move => {
                if let Some(button) = self.held_button {
                    (MouseEvent::Drag, button, 1)
                } else {
                    (MouseEvent::Motion, 1, 1)
                }
            }
            Pointer::Wheel(n) => (
                MouseEvent::Wheel,
                if n > 0 { 4 } else { 5 },
                n.unsigned_abs().min(128),
            ),
        };
        let tracking = self.session.mouse_tracking();
        if tracking.active() && mods & 1 == 0 {
            let button = match code {
                1 => Button::Left,
                2 => Button::Middle,
                3 => Button::Right,
                4 => Button::WheelUp,
                5 => Button::WheelDown,
                _ => return true,
            };
            let modifiers = MouseModifiers {
                shift: false,
                alt: mods & 2 != 0,
                control: mods & 4 != 0,
            };
            let mut bytes = Vec::new();
            if tracking.sgr_pixels() {
                mt_core::mouse::encode_pixels(
                    tracking,
                    kind,
                    button,
                    x_px.round() as u32,
                    y_px.round() as u32,
                    modifiers,
                    &mut bytes,
                );
            } else {
                mt_core::mouse::encode(tracking, kind, button, col, row, modifiers, &mut bytes);
            }
            if !bytes.is_empty() {
                for _ in 0..count {
                    self.session.write(&bytes);
                }
            }
            return true;
        }
        let line = self.session.line_at_row(row);
        let col = if self
            .session
            .absolute_line(line)
            .is_some_and(|r| r.is_wide_trail(col))
        {
            col.saturating_sub(1)
        } else {
            col
        };
        match (kind, code) {
            (MouseEvent::Press, 1) => {
                self.selection = Some(Selection {
                    anchor: (line, col),
                    head: (line, col),
                });
                self.dirty = true;
            }
            (MouseEvent::Drag | MouseEvent::Release, 1) => {
                if let Some(selection) = &mut self.selection {
                    selection.head = (line, col);
                    self.dirty = true;
                }
            }
            _ => return false,
        }
        true
    }

    pub fn selected_text(&self) -> Option<String> {
        let (start, end) = self.selection?.endpoints();
        if start == end {
            return None;
        }
        let retained = self.session.line_range();
        let first = start.0.max(retained.start);
        let last = end.0.min(retained.end.saturating_sub(1));
        let mut text = String::new();
        for n in first..=last {
            let Some(line) = self.session.absolute_line(n) else {
                break;
            };
            if n > first {
                text.push('\n');
            }
            let from = if n == start.0 { start.1 } else { 0 };
            let to = if n == end.0 {
                end.1.saturating_add(1)
            } else {
                self.session.cols()
            };
            line.write_text(from, to, &mut text);
        }
        Some(text)
    }

    pub fn scroll(&mut self, lines: i32) {
        if let Some(key) = self.session.alternate_scroll_keys(lines > 0) {
            for _ in 0..lines.unsigned_abs().min(128) {
                self.session.write(key);
            }
        } else {
            self.session.scroll_view(lines as isize);
            self.dirty = true;
        }
    }

    /// Retained terminal rows between two absolute locations, including cells that
    /// entered and left the viewport in a single PTY read.
    pub fn history_rows(&self, start_absolute: i64, end_absolute: i64) -> Vec<(i64, Vec<Cell>)> {
        let retained = self.session.line_range();
        let start = (start_absolute.max(0) as u64).max(retained.start);
        let end = (end_absolute.max(0) as u64).min(retained.end);
        let fg = unpacked(self.session.term().theme().fg);
        let bg = unpacked(self.session.term().theme().bg);
        (start..end)
            .filter_map(|line| {
                let source = self.session.absolute_line(line)?;
                let cells = (0..self.session.cols())
                    .map(|col| {
                        let mut cell = Cell::default();
                        cell.refresh(&self.session, source.settled_cell(col), fg, bg);
                        cell
                    })
                    .collect();
                Some((line as i64, cells))
            })
            .collect()
    }

    #[cfg(test)]
    pub fn frame(&mut self, palette: &Palette) -> Frame {
        self.next_frame(palette, &mut Frame::default())
    }

    /// The previous snapshot remains intact until motion has consumed both grids.
    pub fn next_frame(&mut self, palette: &Palette, old: &mut Frame) -> Frame {
        let session = &mut self.session;
        let bg = unpacked(session.term().theme().bg);
        let fg = unpacked(session.term().theme().fg);
        let cols = usize::from(session.cols());
        let rows = usize::from(session.rows());
        let view_offset = session.view_offset();
        let total_scrolled = session.line_at_row(0) + view_offset as u64;
        let alternate = session.is_alternate_screen();
        let same_shape = old.cols == cols && old.rows == rows && old.row_versions.len() == rows;
        let full = std::mem::take(&mut self.refresh_all)
            || !same_shape
            || alternate != old.alternate
            || self.last_selection != self.selection;
        let batch = session.counters().batches;
        let old_top = old.total_scrolled.saturating_sub(old.view_offset as u64);
        let top = session.line_at_row(0);
        let shifted = old.total_scrolled != total_scrolled || old.view_offset != view_offset;
        // A wheel operation changes the view without touching the underlying rows.
        // If the parser advanced as well, only an actual cell comparison can prove
        // that a row survived the scroll (writes and line feeds share a PTY batch).
        let view_only =
            shifted && old.total_scrolled == total_scrolled && batch == old.parser_batch;
        self.last_selection = self.selection;
        session.take_dirty_rows_into(&mut self.dirty_rows);
        let mut damaged = self.dirty_rows.iter().copied().peekable();
        let mut next = std::mem::take(&mut self.spare);
        if next.cols != cols || next.rows != rows {
            next.row_versions.clear();
        }
        if same_shape
            && next.cols == cols
            && next.rows == rows
            && next.row_versions.len() == rows
            && !full
        {
            let spare_top = next.total_scrolled.saturating_sub(next.view_offset as u64);
            let shift = usize::try_from(top.abs_diff(spare_top)).unwrap_or(usize::MAX);
            if shift > 0 && shift < rows {
                let left = if top > spare_top { shift } else { rows - shift };
                next.cells.rotate_left(left * cols);
                next.row_versions.rotate_left(left);
                // Invalidate only the rows wrapped around from the other edge.
                if top > spare_top {
                    next.row_versions[rows - shift..].fill(0);
                } else {
                    next.row_versions[..shift].fill(0);
                }
            }
        }
        next.cells.resize_with(cols * rows, Cell::default);
        next.row_versions.resize(rows, 0);
        let selected = self.selection.map(Selection::endpoints);
        for row in 0..rows {
            let changed = damaged.next_if_eq(&(row as u16)).is_some();
            let line = top + row as u64;
            let old_row = line
                .checked_sub(old_top)
                .and_then(|n| usize::try_from(n).ok())
                .filter(|&n| same_shape && n < rows);
            let old_version = old_row.map_or(0, |n| old.row_versions[n]);
            let settled = !full && (view_only || !shifted && !changed);
            // The spare usually predates the live frame by one update. Unchanged
            // rows with matching serials already contain every cell we would read.
            if settled && next.row_versions[row] == old_version && old_version != 0 {
                continue;
            }
            let range = row * cols..(row + 1) * cols;
            let target = &mut next.cells[range.clone()];
            for (col, cell) in target.iter_mut().enumerate() {
                let col = col as u16;
                cell.refresh(session, session.cell(col, row as u16), fg, bg);
                if selected.is_some_and(|(a, b)| a != b && (a..=b).contains(&(line, col))) {
                    cell.fg = palette.selection_fg;
                    cell.bg = palette.selection_bg;
                    cell.opaque_background = true;
                }
            }
            next.row_versions[row] = if old_version != 0
                && (settled
                    || old_row.is_some_and(|n| target == &old.cells[n * cols..(n + 1) * cols]))
            {
                old_version
            } else {
                let id = self.next_row_version;
                self.next_row_version += 1;
                id
            };
        }
        let (cursor_col, _) = session.cursor();
        let position = session
            .viewport_row(session.cursor_line())
            .map(|row| (usize::from(cursor_col).min(cols - 1), usize::from(row)));
        let cursor = position.filter(|_| session.cursor_visible());
        // A TUI can use the VT caret in either screen buffer, or park a hidden
        // caret on a reverse-video cell. Match physical edits in both cases.
        let interactive_prompt = session.bracketed_paste() && session.focus_report(true).is_some();
        let prompt_cursor = position
            .filter(|&(col, row)| {
                view_offset == 0
                    && if cursor.is_some() {
                        interactive_prompt
                    } else {
                        session
                            .cell(col as u16, row as u16)
                            .is_some_and(|cell| cell.ext & ext_flags::INVERSE != 0)
                    }
            })
            .map(|(col, row)| row * cols + col);
        session.take_deletions_into(&mut next.deletions);
        Frame {
            cols,
            rows,
            cells: next.cells,
            row_versions: next.row_versions,
            parser_batch: batch,
            cursor,
            prompt_cursor,
            bg,
            accent: palette.accent,
            dim: unpacked(session.term().theme().dim),
            cursor_color: session
                .cursor_colour()
                .map(unpacked)
                .unwrap_or(palette.cursor),
            cursor_shape: session.cursor_shape(),
            cursor_blink: session.cursor_blink(),
            total_scrolled: session.line_at_row(0) + session.view_offset() as u64,
            view_offset: session.view_offset(),
            alternate: session.is_alternate_screen(),
            shell_input: !session.is_alternate_screen()
                && session.semantic_phase() == mt_core::SemanticPhase::Input,
            repaint: std::mem::take(&mut self.repaint),
            reflow: session.take_settle().map(|s| (s.prev_col, s.prev_row)),
            deletions: next.deletions,
        }
    }
    pub fn recycle_frame(&mut self, old: &mut Frame) {
        self.spare = std::mem::take(old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    fn palette() -> Palette {
        let mut ansi = [[23, 25, 26]; 16];
        ansi[1] = [234, 67, 89];
        Palette {
            fg: [239, 238, 237],
            bg: [23, 25, 26],
            cursor: [230, 231, 232],
            selection_fg: [21, 22, 23],
            selection_bg: [250, 210, 140],
            accent: ansi[1],
            ansi,
        }
    }

    fn run_shell(script: &str, args: &[&str]) -> Terminal {
        let mut argv = vec![
            "sh".to_owned(),
            "-c".to_owned(),
            script.to_owned(),
            "sh".to_owned(),
        ];
        argv.extend(args.iter().map(|s| (*s).to_owned()));
        Terminal::new(42, 12, Some(&argv)).unwrap()
    }

    #[test]
    fn claude_prompt_credits_only_edited_glyphs_across_repaints() {
        let mut term = run_shell("sleep 10", &[]);
        let palette = palette();
        term.apply_palette(&palette);
        let mut motion = crate::motion::Motion::default();
        let mut frame = Frame::default();
        let mut step = |bytes: &[u8], input: &[&[u8]], now, motion: &mut crate::motion::Motion| {
            for key in input {
                motion.note_input(key, now);
            }
            term.session.feed_bytes(bytes);
            term.poll_at(now);
            let next = term.next_frame(&palette, &mut frame);
            motion.update(&frame, &next, now, 10., 24.);
            term.recycle_frame(&mut frame);
            frame = next;
        };
        // DEC alternate screen, cursor hidden; the application parks it on
        // a reverse-video cell at the end of each redraw.
        step(
            b"\x1b[?1049h\x1b[?25l\x1b[8;3H\x1b[7m \x1b[27m\x1b[8;3H",
            &[],
            100,
            &mut motion,
        );
        let first = 7 * 42 + 2;
        step(
            b"\x1b[1;1Hstatus\x1b[8;3Hab\x1b[7m \x1b[27m\x1b[8;5H",
            &[b"a", b"b"],
            110,
            &mut motion,
        );
        assert_eq!(motion.glyph(first, 110).alpha, 0.);
        assert_eq!(motion.glyph(first + 1, 110).alpha, 0.);
        assert_eq!(motion.glyph(0, 110).alpha, 1.);
        step(
            b"\x1b[8;3Hab\x1b[7m \x1b[27m\x1b[8;5H",
            &[],
            130,
            &mut motion,
        );
        let alpha = motion.glyph(first, 130).alpha;
        assert!(alpha > 0. && alpha < 1.);
        step(
            b"\x1b[8;4H\x1b[7m \x1b[27m\x1b[K\x1b[8;4H",
            &[b"\x7f"],
            140,
            &mut motion,
        );
        assert_eq!(
            crate::motion::Motion::particle_glyph(&motion.particles()[0])
                .unwrap()
                .0,
            'b'
        );
        step(
            "\x1b[8;4H雪\x1b[7m \x1b[27m\x1b[8;6H".as_bytes(),
            &["雪".as_bytes()],
            160,
            &mut motion,
        );
        assert_eq!(motion.glyph(first + 1, 160).alpha, 0.);
        step(
            "\x1b[8;4H\x1b[7m雪\x1b[27m\x1b[K\x1b[8;4H".as_bytes(),
            &[b"\x1b[D"],
            200,
            &mut motion,
        );
        step(
            b"\x1b[8;4H\x1b[7m \x1b[27m\x1b[K\x1b[8;4H",
            &[b"\x1b[3~"],
            210,
            &mut motion,
        );
        assert!(motion.particles().iter().any(|p| crate::motion::Motion::particle_glyph(p).is_some_and(|(ch,_)| ch == '雪')));
    }

    #[test]
    fn tui_visible_cursor_edits_survive_inline_and_fullscreen_redraws() {
        for alternate in [false, true] {
            check_visible_prompt_edits(alternate);
        }
    }

    fn check_visible_prompt_edits(alternate: bool) {
        let mut term = run_shell("sleep 10", &[]);
        let palette = palette();
        let mut motion = crate::motion::Motion::default();
        let mut frame = Frame::default();
        if alternate {
            term.session.feed_bytes(b"\x1b[?1049h");
        }
        // Both the inline and alternate-screen clients use synchronized redraws:
        // hide the VT caret, paint the prompt and footer, then restore the caret.
        let mut redraw = |data: &[u8], now: u32, motion: &mut crate::motion::Motion| {
            term.session.feed_bytes(data);
            term.poll_at(now);
            let next = term.next_frame(&palette, &mut frame);
            assert_eq!(
                next.prompt_cursor,
                next.cursor.map(|(x, y)| y * next.cols + x)
            );
            assert!(next.cursor.is_some());
            assert_eq!(next.alternate, alternate);
            motion.update(&frame, &next, now, 10., 24.);
            term.recycle_frame(&mut frame);
            frame = next;
        };
        redraw(
            b"\x1b[?1004h\x1b[?2004h\x1b[2;3H\x1b[2mTry something\x1b[22m\x1b[2;3H",
            100,
            &mut motion,
        );
        motion.note_input(b"Z", 109);
        redraw(
            b"\x1b[?2026h\x1b[?25lZ\x1b[K\x1b[4;6Hstatus\x1b[2;4H\x1b[?25h\x1b[?2026l",
            110,
            &mut motion,
        );
        assert_eq!(motion.glyph(42 + 2, 110).alpha, 0.);
        assert_eq!(motion.glyph(42 * 3 + 5, 110).alpha, 1.);
        motion.note_input(b"\x7f", 319);
        redraw(b"\x1b[?2026h\x1b[?25l\x1b[2;3H\x1b[2mTry something\x1b[22m\x1b[2;3H\x1b[?25h\x1b[?2026l", 320, &mut motion);
        let ghost = &motion.particles()[0];
        assert_eq!(crate::motion::Motion::particle_glyph(ghost).unwrap().0, 'Z');
        assert_eq!(ghost.origin, [20., 24.]);
    }

    fn await_frame(
        term: &mut Terminal,
        palette: &Palette,
        predicate: impl Fn(&Frame) -> bool,
    ) -> Frame {
        let start = Instant::now();
        loop {
            term.poll_at(100 + start.elapsed().as_millis() as u32);
            let frame = term.frame(palette);
            if predicate(&frame) {
                return frame;
            }
            assert!(
                start.elapsed() < Duration::from_secs(4),
                "PTY timed out with {:?}",
                visible(&frame)
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn visible(frame: &Frame) -> String {
        frame
            .cells
            .chunks(frame.cols)
            .map(|line| {
                line.iter()
                    .map(|c| {
                        if c.text.is_empty() {
                            " "
                        } else {
                            c.text.as_str()
                        }
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn foot_profile_reaches_child_and_preserves_enter_bindings_and_history() {
        let script = r#"
            stty raw -echo
            seq 1 10024
            printf '\r\nprofile=%s/%s/%s\r\nREADY' "$TERM" "$TERM_PROGRAM" "$COLORTERM"
            printf '\r\nKEYS='
            dd bs=1 count=14 status=none | od -An -v -tx1 | tr -d ' \n'
        "#;
        let argv = ["sh".to_owned(), "-c".to_owned(), script.to_owned()];
        let mut term =
            Terminal::with_profile(72, 4, Some(&argv), Some("xterm-256color"), Some(10_000))
                .unwrap();
        let palette = palette();
        term.apply_palette(&palette);
        await_frame(&mut term, &palette, |f| visible(f).contains("READY"));
        assert_eq!(term.session.scrollback_len(), 10_000);
        assert!(
            visible(&term.frame(&palette)).contains("profile=xterm-256color/OmaTerm/truecolor")
        );
        for mods in [1, 3] {
            let bytes =
                crate::keys::foot_return(mods, 13, Some(b"\x1b[13;2u"), Some(b"\x1b[13;4u"))
                    .unwrap();
            assert!(term.send(bytes));
        }
        await_frame(&mut term, &palette, |f| {
            visible(f).contains("KEYS=1b5b31333b32751b5b31333b3475")
        });
        // A small custom limit must take effect before the child produces output.
        let argv = [
            "sh".to_owned(),
            "-c".to_owned(),
            "seq 100; echo done".to_owned(),
        ];
        let mut short = Terminal::with_profile(30, 4, Some(&argv), None, Some(7)).unwrap();
        await_frame(&mut short, &palette, |f| visible(f).contains("done"));
        assert_eq!(short.session.scrollback_len(), 7);
    }

    #[test]
    fn linux_pty_argument_boundaries_input_resize_and_theme() {
        let mut term = run_shell(
            r#"printf '\033[31m%s\033[0m\r\n' "$1"; read -r line; printf '<%s>' "$line"; stty size"#,
            &["argc one"],
        );
        let palette = palette();
        term.apply_palette(&palette);
        let (tx, rx) = mpsc::channel();
        term.set_waker(Arc::new(move || {
            let _ = tx.send(());
        }));
        rx.recv_timeout(Duration::from_secs(3))
            .expect("output wakes the event loop");
        let first = await_frame(&mut term, &palette, |f| visible(f).contains("argc one"));
        assert_eq!(first.cells[0].fg, palette.ansi[1]);
        assert_eq!(first.bg, palette.bg);
        term.pointer(Pointer::Down(1), 0.0, 0.0, (10.0, 20.0), 0);
        term.pointer(Pointer::Move, 74.0, 1.0, (10.0, 20.0), 0);
        term.pointer(Pointer::Up(1), 74.0, 1.0, (10.0, 20.0), 0);
        assert_eq!(term.selected_text().as_deref(), Some("argc one"));
        let selected = term.frame(&palette);
        assert_eq!(selected.cells[0].bg, palette.selection_bg);
        assert!(selected.cells[0].opaque_background);
        assert!(!selected.cells[11].opaque_background);
        assert_eq!(first.cursor_color, palette.cursor);
        term.resize(51, 14);
        assert!(term.send(b"typed input\r"));
        let last = await_frame(&mut term, &palette, |f| {
            visible(f).contains("<typed input>14 51")
        });
        assert_eq!((last.cols, last.rows), (51, 14));
    }

    #[test]
    fn linux_pty_preserves_deletion_events_and_real_scroll_history() {
        let mut term = run_shell(
            "stty -echo; printf 'abc'; read -r x; printf '\\b \\b'; read -r x; seq 40; read -r x",
            &[],
        );
        let palette = palette();
        term.apply_palette(&palette);
        await_frame(&mut term, &palette, |f| visible(f).starts_with("abc"));
        assert!(term.send(b"\r"));
        let erased = await_frame(&mut term, &palette, |f| !f.deletions.is_empty());
        assert!(
            erased
                .deletions
                .iter()
                .any(|d| d.col == 2 && d.row == 0 && d.ch == 'c')
        );
        assert!(term.frame(&palette).deletions.is_empty());
        assert!(term.send(b"\r"));
        let live = await_frame(&mut term, &palette, |f| {
            visible(f).contains("40") && f.total_scrolled > 0
        });
        term.scroll(4);
        let history = term.frame(&palette);
        let top = (live.total_scrolled - 4) as i64;
        let rows = term.history_rows(top, top + 1);
        assert_eq!(&rows[0].1, &history.cells[..history.cols]);
        assert_eq!(history.view_offset, 4);
        assert_eq!(history.total_scrolled, live.total_scrolled);
        assert_ne!(visible(&history), visible(&live));
    }
    #[test]
    fn mouse_reporting_alternate_screen_and_palette_reset_round_trip() {
        let palette = palette();
        let mut term = run_shell(
            r#"
            stty raw -echo
            printf '\033]4;1;#ffffff\007\033]104;1\007\033[31mprimary\033[0m'
            printf '\033[?1049h\033[?1000h\033[?1006h\033[5 qALT'
            bytes=$(dd bs=1 count=9 status=none | od -An -v -tu1)
            printf '\033[?1000l\033[?1006l\033[?1049l\r\nMOUSE: %s' "$bytes"
            read -r keep_alive
        "#,
            &[],
        );
        term.apply_palette(&palette);
        let alt = await_frame(&mut term, &palette, |f| {
            f.alternate && visible(f).contains("ALT")
        });
        assert_eq!(alt.cursor_shape, Some(mt_core::CursorShape::Bar));
        assert_eq!(alt.cursor_blink, Some(true));
        term.resize(46, 13);
        assert!(term.pointer(Pointer::Down(1), 39.0, 42.0, (10.0, 20.0), 0));
        let primary = await_frame(&mut term, &palette, |f| {
            !f.alternate && visible(f).contains("MOUSE:")
        });
        assert_eq!(primary.cols, 46);
        assert_eq!(primary.cells[0].fg, palette.ansi[1]);
        let text = visible(&primary)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            text.contains("27 91 60 48 59 52 59 51 77"),
            "expected SGR report for column 4 and row 3: {text}"
        );
    }

    #[test]
    fn snapshot_recycling_keeps_previous_cells_and_versions_for_unchanged_rows() {
        let palette = palette();
        let mut term = run_shell("sleep 15", &[]);
        term.apply_palette(&palette);
        term.session.feed_bytes(b"old\r\nbase\r\nthird");
        term.poll_at(100);
        let mut first = term.next_frame(&palette, &mut Frame::default());
        let pointer = first.cells.as_ptr();
        let text_pointer = first.cells[0].text.as_ptr();
        let versions = first.row_versions.clone();
        term.session.feed_bytes(b"\x1b[2;1Hnext");
        term.poll_at(120);
        let mut second = term.next_frame(&palette, &mut first);
        assert!(visible(&first).lines().nth(1).unwrap().starts_with("base"));
        assert!(visible(&second).lines().nth(1).unwrap().starts_with("next"));
        assert_eq!(versions[0], second.row_versions[0]);
        assert_ne!(versions[1], second.row_versions[1]);
        assert_eq!(&versions[2..], &second.row_versions[2..]);
        term.recycle_frame(&mut first);
        term.session.feed_bytes(b"\x1b[3;1Hlast");
        term.poll_at(140);
        let mut third = term.next_frame(&palette, &mut second);
        assert_eq!(third.cells.as_ptr(), pointer, "reuses the returned grid");
        assert_eq!(
            third.cells[0].text.as_ptr(),
            text_pointer,
            "keeps original String storage"
        );
        assert_eq!(
            third.row_versions[1], second.row_versions[1],
            "spare catches up to last change"
        );
        assert!(visible(&third).lines().nth(1).unwrap().starts_with("next"));
        assert!(visible(&third).lines().nth(2).unwrap().starts_with("last"));
        term.recycle_frame(&mut second);
        // Switch buffers with equal geometry. Query the expected colours/content
        // via the full path to catch stale rows left in either cached frame.
        term.session.feed_bytes(b"\x1b[?1049hALT");
        term.poll_at(160);
        let mut alternate = term.next_frame(&palette, &mut third);
        assert!(alternate.alternate);
        assert_eq!(alternate.cells, term.frame(&palette).cells);
        term.recycle_frame(&mut third);
        term.session.feed_bytes(b"\x1b[?1049l\x1b[H");
        term.poll_at(180);
        let mut restored = term.next_frame(&palette, &mut alternate);
        assert!(
            visible(&restored)
                .lines()
                .nth(2)
                .unwrap()
                .starts_with("last")
        );
        term.recycle_frame(&mut alternate);
        term.resize(20, 8);
        let mut resized = term.next_frame(&palette, &mut restored);
        assert_eq!(resized.cells, term.frame(&palette).cells);
        term.recycle_frame(&mut restored);
        let mut recolored = palette.clone();
        recolored.bg = [12, 34, 57];
        term.apply_palette(&recolored);
        let colored = term.next_frame(&recolored, &mut resized);
        assert!(colored.cells.iter().all(|cell| cell.bg == recolored.bg));
    }
    #[test]
    fn scroll_moves_row_versions_and_invalidates_changed_rows_in_same_pty_batch() {
        let palette = palette();
        let mut term = run_shell("sleep 15", &[]);
        term.resize(16, 4);
        term.apply_palette(&palette);
        term.session.feed_bytes(b"one\r\ntwo\r\nthree\r\nfour");
        term.poll_at(100);
        let mut a = term.next_frame(&palette, &mut Frame::default());
        term.session.feed_bytes(b"\r\nfive\x1b[2;1HCHANGED");
        term.poll_at(120);
        let mut b = term.next_frame(&palette, &mut a);
        assert_eq!(b.row_versions[0], a.row_versions[1]);
        assert_ne!(b.row_versions[1], a.row_versions[2]);
        assert!(visible(&b).lines().nth(1).unwrap().starts_with("CHANGED"));
        assert_eq!(b.row_versions[2], a.row_versions[3]);
        term.recycle_frame(&mut a);
        term.scroll(1);
        let mut c = term.next_frame(&palette, &mut b);
        assert_eq!(&c.row_versions[1..], &b.row_versions[..3]);
        assert_eq!(c.cells, term.frame(&palette).cells);
        term.recycle_frame(&mut b);
        term.scroll(-1);
        let mut live = term.next_frame(&palette, &mut c);
        assert_eq!(&live.row_versions[..3], &c.row_versions[1..]);
        term.recycle_frame(&mut c);
        term.session
            .feed_bytes(b"\x1b]11;#345678\x07\x1b[2;1H\x1b[7mink\x1b[0m");
        term.poll_at(200);
        let themed = term.next_frame(&palette, &mut live);
        assert_eq!(themed.bg, [0x34, 0x56, 0x78]);
        assert_eq!(themed.cells, term.frame(&palette).cells);
        let ink = &themed.cells[themed.cols];
        assert!(ink.opaque_background);
        assert!(!themed.cells[0].opaque_background);
        assert_eq!(ink.fg, themed.bg);
        assert_eq!(ink.bg, palette.fg);
    }

    #[test]
    fn inverse_keeps_opacity_across_history_and_matches_pen_restore() {
        let command = ["sleep".into(), "10".into()];
        let mut term = Terminal::new(12, 3, Some(&command)).unwrap();
        let p = palette();
        term.apply_palette(&p);
        // Two visibly identical colors still have distinct opacity in foot's
        // alpha-mode=all. Save/restore the pen and scroll the row into history.
        term.session
            .feed_bytes(b"\x1b[31;41mA\x1b[7mB\x1b7\x1b[27mC\x1b8D\x1b[0mE\r\n2\r\n3\r\n4");
        term.poll_at(100);
        term.scroll(1);
        let frame = term.frame(&p);
        assert_eq!(&frame.cells[0].fg, &frame.cells[1].fg);
        assert_eq!(&frame.cells[0].bg, &frame.cells[1].bg);
        assert_eq!(&frame.cells[2].text, "D");
        let opaque: Vec<_> = frame.cells[..4]
            .iter()
            .map(|c| c.opaque_background)
            .collect();
        assert_eq!(opaque, [false, true, true, false]);
        assert_eq!(term.history_rows(0, 1)[0].1, frame.cells[..12]);
    }

    /// Times CPU snapshot work separately from the VT parser, GPU, and compositor.
    #[test]
    #[ignore = "release timing benchmark"]
    fn benchmark_incremental_snapshots() {
        let palette = palette();
        for (workload, wheel) in [("single-character edit", false), ("two-line wheel", true)] {
            for incremental in [true, false] {
                let mut term =
                    Terminal::new(160, 50, Some(&["sleep".into(), "60".into()])).unwrap();
                term.apply_palette(&palette);
                let text = format!("{}\r\n", "T".repeat(159)).repeat(80);
                term.session.feed_bytes(text.as_bytes());
                while term.pending() {
                    term.poll_at(500);
                }
                let mut frame = term.next_frame(&palette, &mut Frame::default());
                assert!(
                    frame
                        .cells
                        .iter()
                        .filter(|cell| !cell.text.is_empty())
                        .count()
                        > 7400
                );
                let mut samples = Vec::new();
                for sample in 0..1550 {
                    if wheel {
                        term.scroll(if sample % 2 == 0 { 2 } else { -2 });
                    } else {
                        let edited = if sample % 2 == 0 {
                            b"\x1b[25;15HX"
                        } else {
                            b"\x1b[25;15HY"
                        };
                        term.session.feed_bytes(edited);
                    }
                    term.poll_at(501 + sample);
                    let start = Instant::now();
                    if incremental {
                        let next = term.next_frame(&palette, &mut frame);
                        term.recycle_frame(&mut frame);
                        frame = next;
                    } else {
                        frame = term.next_frame(&palette, &mut Frame::default());
                    }
                    let elapsed = start.elapsed();
                    std::hint::black_box(&frame);
                    if sample >= 50 {
                        samples.push(elapsed);
                    }
                }
                samples.sort_unstable();
                println!(
                    "{workload}, incremental={incremental}, n={}, p50={:?}, p95={:?}",
                    samples.len(),
                    samples[750],
                    samples[1425]
                );
            }
        }
    }
}
