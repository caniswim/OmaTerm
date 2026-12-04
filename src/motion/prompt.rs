//! Inline TUIs restore the VT caret after each redraw. Other TUIs use a hidden
//! cursor with a reverse-video caret. Both
//! repaint rather than echoing bytes. Match physical edits to the final grid,
//! where unrelated status updates and intermediate clears are already resolved.
use crate::model::Frame;
use mt_core::{Deletion, screen::flags};
use std::collections::VecDeque;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Edit {
    Text(char),
    Backspace,
    Delete,
}

#[derive(Default)]
pub(super) struct PromptEdits {
    pub enabled: bool,
    pending: VecDeque<(Edit, u32)>,
}

#[derive(Default)]
pub(super) struct Feedback {
    pub inserted: Vec<usize>,
    pub deleted: Vec<Deletion>,
}

impl PromptEdits {
    pub fn clear(&mut self) {
        self.pending.clear();
    }

    pub fn note(&mut self, bytes: &[u8], now: u32) {
        match bytes {
            b"\x7f" | b"\x08" => self.push(Edit::Backspace, now),
            b"\x1b[3~" => self.push(Edit::Delete, now),
            _ => {
                if let Ok(text) = std::str::from_utf8(bytes)
                    && !text.chars().any(char::is_control)
                {
                    for ch in text.chars() {
                        self.push(Edit::Text(ch), now);
                    }
                } else {
                    self.clear();
                }
            }
        }
    }

    fn push(&mut self, edit: Edit, now: u32) {
        if self
            .pending
            .back()
            .is_some_and(|(last, _)| std::mem::discriminant(last) != std::mem::discriminant(&edit))
        {
            self.clear();
        }
        if self.pending.len() == 64 {
            self.pending.pop_front();
        }
        self.pending.push_back((edit, now));
    }

    pub fn resolve(
        &mut self,
        old: &Frame,
        new: &Frame,
        before: usize,
        after: usize,
        now: u32,
    ) -> Feedback {
        let mut result = Feedback::default();
        while self
            .pending
            .front()
            .is_some_and(|(_, at)| now.wrapping_sub(*at) >= 400)
        {
            self.pending.pop_front();
        }
        let Some(&(edit, _)) = self.pending.front() else {
            return result;
        };
        match edit {
            Edit::Text(_) => {
                // Find the prefix echoed so far. A single redraw may acknowledge
                // several separate keyboard events or a single IME commit.
                let mut pos = after;
                let mut candidates = Vec::new();
                while candidates.len() < self.pending.len() && pos > 0 {
                    pos -= 1;
                    let cell = &new.cells[pos];
                    if cell.flags & flags::WIDE_TRAIL != 0 {
                        continue;
                    }
                    candidates.push(pos);
                    if before < after && pos <= before {
                        break;
                    }
                    if pos % new.cols == 0 {
                        break;
                    }
                }
                for count in (1..=candidates.len()).rev() {
                    let mut keys = self.pending.iter();
                    let mut consumed = 0;
                    let mut matches = true;
                    for &index in candidates[..count].iter().rev() {
                        let text = &new.cells[index].text;
                        // A combining key can extend the preceding glyph in place.
                        let suffix = if before == after && !old.cells[index].text.is_empty() {
                            text.strip_prefix(&old.cells[index].text).unwrap_or(text)
                        } else {
                            text
                        };
                        let suffix = if text.is_empty() { " " } else { suffix };
                        if suffix.is_empty()
                            || !suffix.chars().all(|ch| {
                                consumed += 1;
                                keys.next().is_some_and(|&(key, _)| key == Edit::Text(ch))
                            })
                        {
                            matches = false;
                            break;
                        }
                    }
                    if matches
                        && (before != after
                            || candidates[..count]
                                .iter()
                                .any(|&i| old.cells[i].text != new.cells[i].text))
                    {
                        self.pending.drain(..consumed);
                        result.inserted.extend(
                            candidates[..count]
                                .iter()
                                .rev()
                                .copied()
                                .filter(|&i| !new.cells[i].text.trim().is_empty()),
                        );
                        break;
                    }
                }
            }
            Edit::Backspace | Edit::Delete => {
                let row = before / old.cols;
                let end = (row + 1) * old.cols;
                let old_tail = &old.cells[before..end];
                let new_tail = &new.cells[before..end];
                let mut columns = match edit {
                    Edit::Backspace if after < before => before - after,
                    Edit::Backspace if after != before => old.cols,
                    Edit::Delete if before == after => {
                        if old_tail.iter().zip(new_tail).all(|(a, b)| a.text == b.text) {
                            return result;
                        }
                        // Key repeat can get ahead of the PTY. Only consume the
                        // width removed in this redraw, including wide glyphs.
                        let used = |cells: &[crate::model::Cell]| {
                            cells
                                .iter()
                                .rposition(|c| {
                                    !c.text.is_empty() || c.flags & flags::WIDE_TRAIL != 0
                                })
                                .map_or(0, |i| i + 1)
                        };
                        used(old_tail).saturating_sub(used(new_tail)).max(1)
                    }
                    _ => return result,
                };
                let mut pos = before;
                while !self.pending.is_empty() && columns > 0 {
                    if edit == Edit::Backspace {
                        if pos == 0 || (after < before && pos <= after) {
                            break;
                        }
                        pos -= 1;
                        if old.cells[pos].flags & flags::WIDE_TRAIL != 0 && pos > 0 {
                            pos -= 1;
                        }
                    }
                    let Some(cell) = old.cells.get(pos) else {
                        break;
                    };
                    if pos / old.cols != row {
                        break;
                    }
                    self.pending.pop_front();
                    if let Some(ch) = cell.text.chars().next().filter(|ch| !ch.is_whitespace()) {
                        // The glyph under the software caret has reversed colours.
                        let [r, g, b] = if pos == before && old.cursor.is_none() {
                            cell.bg
                        } else {
                            cell.fg
                        };
                        result.deleted.push(Deletion {
                            col: (pos % old.cols) as u16,
                            row: row as u16,
                            ch,
                            fg: u32::from_be_bytes([r, g, b, 255]),
                        });
                    }
                    let width = if cell.flags & flags::WIDE != 0 { 2 } else { 1 };
                    columns = columns.saturating_sub(width);
                    if edit == Edit::Delete {
                        pos += width;
                    }
                }
            }
        }
        result
    }
}
