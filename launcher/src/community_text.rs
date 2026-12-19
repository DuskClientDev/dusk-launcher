//! Multi-line text editors for Dusk Community: posts, comments, reports and appeals. The state
//! (text, selection, undo) and keyboard follow `line_edit.rs`; the drawing is a canvas that shapes
//! the text at its laid-out width, wraps it, scrolls to keep the caret in view and paints the
//! selection and caret itself. Positions count characters, not bytes.

use super::*;
use crate::line_edit::Key;
use gpui::{
    canvas, div, fill, point, prelude::*, px, size, Bounds, ContentMask, Div, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, SharedString, TextAlign, TextRun, WrappedLine,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
enum Run {
    None,
    Typing,
    Deleting,
    Other,
}

struct Snap {
    text: String,
    caret: usize,
}

/// Where the text was drawn last frame: what turns a mouse position into a character and back.
struct Area {
    bounds: Bounds<Pixels>,
    /// One shaped paragraph per hard line (`shape_text` splits on `\n`).
    lines: Vec<WrappedLine>,
    line_height: Pixels,
    /// Character offset of each paragraph's first character in the full text.
    para_char: Vec<usize>,
}

impl Area {
    fn rows(&self, p: usize) -> usize {
        self.lines[p].wrap_boundaries().len() + 1
    }

    fn para_height(&self, p: usize) -> Pixels {
        self.line_height * self.rows(p) as f32
    }

    fn para_top(&self, p: usize) -> Pixels {
        (0..p).fold(px(0.), |top, i| top + self.para_height(i))
    }

    fn content_height(&self) -> Pixels {
        (0..self.lines.len()).fold(px(0.), |top, i| top + self.para_height(i))
    }
}

const HISTORY: usize = 100;

pub(crate) struct TextArea {
    text: String,
    caret: usize,
    /// The other end of the selection; equal to `caret` when nothing is selected.
    anchor: usize,
    max: usize,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    run: Run,
    area: Rc<RefCell<Option<Area>>>,
    scroll: Rc<Cell<f32>>,
    dragging: bool,
}

impl TextArea {
    pub(crate) fn new(text: String, max: usize) -> Self {
        let caret = text.chars().count().min(max);
        TextArea {
            text,
            caret,
            anchor: caret,
            max,
            undo: Vec::new(),
            redo: Vec::new(),
            run: Run::None,
            area: Rc::new(RefCell::new(None)),
            scroll: Rc::new(Cell::new(0.)),
            dragging: false,
        }
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Replaces the text from outside (not an edit: no undo), the caret at its end.
    pub(crate) fn set(&mut self, text: String) {
        *self = TextArea {
            area: self.area.clone(),
            scroll: self.scroll.clone(),
            ..TextArea::new(text, self.max)
        };
        self.scroll.set(0.);
    }

    pub(crate) fn take(&mut self) -> String {
        let text = self.text.clone();
        self.set(String::new());
        text
    }

    pub(crate) fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.len();
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    fn byte(&self, at: usize) -> usize {
        char_to_byte(&self.text, at)
    }

    fn range(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    fn selected(&self) -> String {
        let (lo, hi) = self.range();
        self.text.chars().skip(lo).take(hi - lo).collect()
    }

    fn snap(&self) -> Snap {
        Snap {
            text: self.text.clone(),
            caret: self.caret,
        }
    }

    fn edit(&mut self, run: Run, split: bool, f: impl FnOnce(&mut Self)) {
        let prev = self.snap();
        let prev_run = self.run;
        f(self);
        if self.text == prev.text {
            self.run = prev_run;
            return;
        }
        if run == Run::Other || run != prev_run || split {
            if self.undo.len() == HISTORY {
                self.undo.remove(0);
            }
            self.undo.push(prev);
        }
        self.redo.clear();
        self.run = run;
    }

    fn restore(&mut self, s: Snap) {
        self.text = s.text;
        self.caret = s.caret.min(self.text.chars().count());
        self.anchor = self.caret;
        self.run = Run::None;
    }

    fn undo(&mut self) {
        if let Some(s) = self.undo.pop() {
            self.redo.push(self.snap());
            self.restore(s);
        }
    }

    fn redo(&mut self) {
        if let Some(s) = self.redo.pop() {
            self.undo.push(self.snap());
            self.restore(s);
        }
    }

    fn delete_selection(&mut self) -> bool {
        let (lo, hi) = self.range();
        if lo == hi {
            return false;
        }
        self.text.replace_range(self.byte(lo)..self.byte(hi), "");
        self.caret = lo;
        self.anchor = lo;
        true
    }

    /// Normalises line endings to `\n` and drops other control characters.
    fn clean(s: &str) -> String {
        let s = s.replace("\r\n", "\n").replace('\r', "\n");
        s.chars()
            .filter(|c| *c == '\n' || !c.is_control())
            .collect()
    }

    fn put(&mut self, s: &str) {
        self.delete_selection();
        let room = self.max.saturating_sub(self.len());
        let s: String = Self::clean(s).chars().take(room).collect();
        if s.is_empty() {
            return;
        }
        self.text.insert_str(self.byte(self.caret), &s);
        self.caret += s.chars().count();
        self.anchor = self.caret;
    }

    /// Replaces the selection with `s` (pasted text may hold newlines), up to the length limit.
    pub(crate) fn insert(&mut self, s: &str) {
        self.edit(Run::Other, false, |e| e.put(s));
    }

    fn move_to(&mut self, at: usize, extend: bool) {
        self.caret = at.min(self.len());
        if !extend {
            self.anchor = self.caret;
        }
        self.run = Run::None;
    }

    fn word(&self, from: usize, forward: bool) -> usize {
        let chars: Vec<char> = self.text.chars().collect();
        let mut i = from.min(chars.len());
        if forward {
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            while i < chars.len() && !chars[i].is_whitespace() {
                i += 1;
            }
        } else {
            while i > 0 && chars[i - 1].is_whitespace() {
                i -= 1;
            }
            while i > 0 && !chars[i - 1].is_whitespace() {
                i -= 1;
            }
        }
        i
    }

    fn select_word(&mut self, at: usize) {
        self.anchor = self.word(at, false);
        self.caret = self.word(at, true).max(self.anchor);
        self.run = Run::None;
    }

    /// The start and end of the hard line (paragraph) holding the caret.
    fn para_bounds(&self) -> (usize, usize) {
        let chars: Vec<char> = self.text.chars().collect();
        let c = self.caret.min(chars.len());
        let mut start = c;
        while start > 0 && chars[start - 1] != '\n' {
            start -= 1;
        }
        let mut end = c;
        while end < chars.len() && chars[end] != '\n' {
            end += 1;
        }
        (start, end)
    }

    fn move_vertical(&mut self, up: bool, shift: bool) {
        let target = {
            let area = self.area.borrow();
            match area.as_ref() {
                Some(area) => {
                    let (x, y) = caret_xy(area, self.caret);
                    let target_y = if up {
                        y - area.line_height * 0.5
                    } else {
                        y + area.line_height * 1.5
                    };
                    index_in(area, x, target_y)
                }
                None => {
                    let (start, end) = self.para_bounds();
                    if up {
                        if start == 0 {
                            0
                        } else {
                            let mut prev = start - 1;
                            let chars: Vec<char> = self.text.chars().collect();
                            while prev > 0 && chars[prev - 1] != '\n' {
                                prev -= 1;
                            }
                            (prev + (self.caret - start)).min(start - 1)
                        }
                    } else if end >= self.len() {
                        self.len()
                    } else {
                        let chars: Vec<char> = self.text.chars().collect();
                        let mut next_end = end + 1;
                        while next_end < chars.len() && chars[next_end] != '\n' {
                            next_end += 1;
                        }
                        (end + 1 + (self.caret - start)).min(next_end)
                    }
                }
            }
        };
        self.move_to(target, shift);
    }

    /// Applies a key press. `command` is Ctrl, or Cmd on macOS.
    pub(crate) fn key(
        &mut self,
        key: &str,
        key_char: Option<&str>,
        command: bool,
        shift: bool,
    ) -> Key {
        let (lo, hi) = self.range();
        let out = match key {
            "enter" => {
                let run = if lo == hi { Run::Typing } else { Run::Other };
                self.edit(run, false, |e| e.put("\n"));
                Key::Edited
            }
            "escape" => Key::Escape,
            "left" if !shift && lo != hi && !command => {
                self.move_to(lo, false);
                Key::Moved
            }
            "right" if !shift && lo != hi && !command => {
                self.move_to(hi, false);
                Key::Moved
            }
            "left" => {
                let to = if command {
                    self.word(self.caret, false)
                } else {
                    self.caret.saturating_sub(1)
                };
                self.move_to(to, shift);
                Key::Moved
            }
            "right" => {
                let to = if command {
                    self.word(self.caret, true)
                } else {
                    self.caret + 1
                };
                self.move_to(to, shift);
                Key::Moved
            }
            "up" => {
                self.move_vertical(true, shift);
                Key::Moved
            }
            "down" => {
                self.move_vertical(false, shift);
                Key::Moved
            }
            "home" => {
                let to = if command { 0 } else { self.para_bounds().0 };
                self.move_to(to, shift);
                Key::Moved
            }
            "end" => {
                let to = if command { self.len() } else { self.para_bounds().1 };
                self.move_to(to, shift);
                Key::Moved
            }
            "backspace" | "delete" => {
                let run = if lo == hi { Run::Deleting } else { Run::Other };
                self.edit(run, false, |e| {
                    if !e.delete_selection() {
                        let (from, to) = match (key, command) {
                            ("backspace", false) => (e.caret.saturating_sub(1), e.caret),
                            ("backspace", true) => (e.word(e.caret, false), e.caret),
                            (_, false) => (e.caret, (e.caret + 1).min(e.len())),
                            (_, true) => (e.caret, e.word(e.caret, true)),
                        };
                        e.anchor = from;
                        e.caret = to;
                        e.delete_selection();
                    }
                });
                Key::Edited
            }
            "a" if command => {
                self.select_all();
                self.run = Run::None;
                Key::Moved
            }
            "z" if command && shift => {
                self.redo();
                Key::Edited
            }
            "z" if command => {
                self.undo();
                Key::Edited
            }
            "y" if command => {
                self.redo();
                Key::Edited
            }
            "c" | "x" if command && lo == hi => Key::Moved,
            "c" if command => Key::Copy(self.selected()),
            "x" if command => {
                let cut = self.selected();
                self.edit(Run::Other, false, |e| {
                    e.delete_selection();
                });
                Key::Cut(cut)
            }
            "v" if command => Key::Paste,
            _ if command => Key::Pass,
            "space" => {
                let ch = key_char
                    .filter(|c| !c.is_empty() && !c.chars().any(char::is_control))
                    .unwrap_or(" ");
                let run = if lo == hi { Run::Typing } else { Run::Other };
                self.edit(run, false, |e| e.put(ch));
                Key::Edited
            }
            _ => match key_char {
                Some(ch) if !ch.is_empty() && !ch.chars().any(char::is_control) => {
                    let starts_word = !ch.starts_with(char::is_whitespace)
                        && self
                            .text
                            .chars()
                            .nth(self.caret.wrapping_sub(1))
                            .is_some_and(char::is_whitespace);
                    let run = if lo == hi { Run::Typing } else { Run::Other };
                    self.edit(run, starts_word, |e| e.put(ch));
                    Key::Edited
                }
                _ => Key::Pass,
            },
        };
        if matches!(out, Key::Edited | Key::Moved) && matches!(key, "up" | "down" | "home" | "end") {
            // keep the caret's preferred column out of the run grouping
            self.run = Run::None;
        }
        out
    }

    fn index_at(&self, pos: Point<Pixels>) -> Option<usize> {
        let area = self.area.borrow();
        let area = area.as_ref()?;
        let x = pos.x - area.bounds.origin.x;
        let y = pos.y - area.bounds.origin.y + px(self.scroll.get());
        Some(index_in(area, x, y))
    }

    /// A click: puts the caret in, extends the selection with Shift, or picks a word / all.
    pub(crate) fn click(&mut self, pos: Point<Pixels>, click_count: usize, shift: bool) {
        if let Some(at) = self.index_at(pos) {
            match click_count {
                2 => self.select_word(at),
                3 => {
                    self.select_all();
                    self.caret = self.len();
                }
                _ => self.move_to(at, shift),
            }
            self.dragging = true;
            self.run = Run::None;
        }
    }

    pub(crate) fn drag(&mut self, pos: Point<Pixels>) {
        if self.dragging {
            if let Some(at) = self.index_at(pos) {
                self.move_to(at, true);
            }
        }
    }

    pub(crate) fn release(&mut self) {
        self.dragging = false;
    }

    /// What the area draws: the shaped text, its selection and caret, or the placeholder while
    /// empty.
    pub(crate) fn content(&self, t: &Theme, focused: bool, placeholder: &'static str) -> Div {
        let empty = self.text.is_empty();
        let placeholder_color = if t.glass {
            crate::glass_ui::white(dusk_theme::glass::ink::PLACEHOLDER)
        } else {
            t.muted
        };
        let (lo, hi) = self.range();
        let caret = self.caret;
        let ink = t.ink;
        let selection = t.accent.opacity(theme::SELECTION);

        let shape_area = self.area.clone();
        let shape_scroll = self.scroll.clone();
        let shape_text = self.text.clone();

        let paint_area = self.area.clone();
        let paint_scroll = self.scroll.clone();
        let paint_text = self.text.clone();

        let canvas = canvas(
            move |bounds, window, _| {
                let style = window.text_style();
                let font_size = style.font_size.to_pixels(window.rem_size());
                let line_height = window.line_height();
                let run = TextRun {
                    len: shape_text.len(),
                    font: style.font(),
                    color: ink,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let runs: Vec<TextRun> = if shape_text.is_empty() {
                    Vec::new()
                } else {
                    vec![run]
                };
                let width = bounds.size.width.max(px(24.));
                let lines: Vec<WrappedLine> = window
                    .text_system()
                    .shape_text(
                        SharedString::from(shape_text.clone()),
                        font_size,
                        &runs,
                        Some(width),
                        None,
                    )
                    .map(|lines| lines.into_iter().collect())
                    .unwrap_or_default();
                let mut para_char = Vec::with_capacity(lines.len());
                let mut c = 0usize;
                for line in &lines {
                    para_char.push(c);
                    c += line.text.chars().count() + 1;
                }
                let area = Area {
                    bounds,
                    lines,
                    line_height,
                    para_char,
                };
                // Keep the caret's line inside the box.
                let view_h = bounds.size.height.as_f32();
                let content_h = area.content_height().as_f32();
                let (_, caret_y) = caret_xy(&area, caret.min(shape_text.chars().count()));
                let cy = caret_y.as_f32();
                let lh = line_height.as_f32();
                let mut y = shape_scroll.get();
                if cy < y {
                    y = cy;
                }
                if cy + lh > y + view_h {
                    y = cy + lh - view_h;
                }
                y = y.clamp(0., (content_h - view_h).max(0.));
                shape_scroll.set(y);
                *shape_area.borrow_mut() = Some(area);
            },
            move |bounds, _, window, cx| {
                let area = paint_area.borrow();
                let Some(area) = area.as_ref() else {
                    return;
                };
                let scroll_y = px(paint_scroll.get());
                let lh = area.line_height;
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    let mut top = px(0.);
                    for (p, line) in area.lines.iter().enumerate() {
                        let pc = area.para_char[p];
                        let pchars = line.text.chars().count();
                        let h = area.para_height(p);
                        if lo < hi {
                            let segs = segments(line);
                            for (k, (s, e)) in segs.iter().enumerate() {
                                let ls = pc + byte_to_char(&line.text, *s);
                                let le = pc + byte_to_char(&line.text, *e);
                                let row_top = bounds.origin.y + top + lh * k as f32 - scroll_y;
                                let (x1, x2) = if le > ls {
                                    if hi <= ls || lo >= le {
                                        continue;
                                    }
                                    let a = lo.max(ls) - pc;
                                    let b = hi.min(le) - pc;
                                    let sx = line.unwrapped_layout.x_for_index(*s);
                                    let xa = (x_for_char(line, a) - sx).max(px(0.));
                                    let xb = (x_for_char(line, b) - sx).max(xa);
                                    (xa, xb)
                                } else {
                                    // A blank visual line: highlight the newline while selected.
                                    if pc + pchars < lo || pc + pchars >= hi {
                                        continue;
                                    }
                                    (px(0.), px(6.))
                                };
                                let origin = point(bounds.origin.x + x1, row_top);
                                window.paint_quad(fill(
                                    Bounds {
                                        origin,
                                        size: size((x2 - x1).max(px(1.)), lh),
                                    },
                                    selection,
                                ));
                            }
                        }
                        let origin = point(bounds.origin.x, bounds.origin.y + top - scroll_y);
                        let _ = line.paint(origin, lh, TextAlign::Left, None, window, cx);
                        top += h;
                    }
                    if focused {
                        let (x, y) = caret_xy(area, caret.min(paint_text.chars().count()));
                        let x = x.min((bounds.size.width - px(1.5)).max(px(0.))).max(px(0.));
                        window.paint_quad(fill(
                            Bounds {
                                origin: point(bounds.origin.x + x, bounds.origin.y + y - scroll_y + px(2.)),
                                size: size(px(1.5), (lh - px(4.)).max(px(4.))),
                            },
                            ink,
                        ));
                    }
                });
            },
        )
        .size_full();

        let mut out = div().relative().size_full().min_w_0().text_color(ink);
        if empty && !placeholder.is_empty() {
            out = out.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .text_color(placeholder_color)
                    .child(placeholder),
            );
        }
        out.child(canvas)
    }
}

/// `s` up to `n` characters; the byte offset of character `n`.
fn char_to_byte(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map_or(s.len(), |(i, _)| i)
}

/// `s[..byte]` as a character count, rounding `byte` down to a character boundary.
fn byte_to_char(s: &str, byte: usize) -> usize {
    let mut i = byte.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    s[..i].chars().count()
}

/// The x of character `n` within a paragraph's unwrapped layout.
fn x_for_char(line: &WrappedLine, n: usize) -> Pixels {
    line.unwrapped_layout.x_for_index(char_to_byte(&line.text, n))
}

/// The byte ranges of a paragraph's visual (soft-wrapped) lines.
fn segments(line: &WrappedLine) -> Vec<(usize, usize)> {
    let len = line.text.len();
    let mut out = Vec::with_capacity(line.wrap_boundaries().len() + 1);
    let mut start = 0usize;
    for b in line.wrap_boundaries() {
        let ix = line
            .runs()
            .get(b.run_ix)
            .and_then(|r| r.glyphs.get(b.glyph_ix))
            .map(|g| g.index)
            .unwrap_or(len)
            .clamp(start, len);
        out.push((start, ix));
        start = ix;
    }
    out.push((start, len));
    out
}

/// The caret's position relative to the text origin (before the box's scroll offset).
fn caret_xy(area: &Area, caret: usize) -> (Pixels, Pixels) {
    if area.lines.is_empty() {
        return (px(0.), px(0.));
    }
    let mut p = 0usize;
    for i in 0..area.lines.len() {
        if area.para_char[i] <= caret {
            p = i;
        } else {
            break;
        }
    }
    let line = &area.lines[p];
    let off = caret.saturating_sub(area.para_char[p]).min(line.text.chars().count());
    let byte = char_to_byte(&line.text, off);
    let top = area.para_top(p);
    match line.position_for_index(byte, area.line_height) {
        Some(pt) => (pt.x.max(px(0.)), top + pt.y),
        None => {
            let segs = segments(line);
            let (s, e) = segs.last().copied().unwrap_or((0, 0));
            let x = (x_for_char(line, byte_to_char(&line.text, e)) - x_for_char(line, byte_to_char(&line.text, s)))
                .max(px(0.));
            (x, top + area.line_height * (segs.len().saturating_sub(1)) as f32)
        }
    }
}

/// The character index closest to `(x, y)` (relative to the text origin, scroll included).
fn index_in(area: &Area, x: Pixels, y: Pixels) -> usize {
    if area.lines.is_empty() || y < px(0.) {
        return 0;
    }
    let lh = area.line_height;
    let mut top = px(0.);
    let mut base = 0usize;
    let n = area.lines.len();
    for (p, line) in area.lines.iter().enumerate() {
        let rows = area.rows(p);
        let h = area.para_height(p);
        let bottom = top + h;
        let para_chars = line.text.chars().count();
        if y < bottom || p + 1 == n {
            let local = (y - top).max(px(0.)).min((h - px(0.5)).max(px(0.)));
            let row = ((local.as_f32() / lh.as_f32()).floor() as usize).min(rows.saturating_sub(1));
            let local_pt = point(
                x.max(px(0.)),
                lh * row as f32 + lh * 0.5,
            );
            let byte = match line.closest_index_for_position(local_pt, lh) {
                Ok(i) | Err(i) => i,
            };
            return base + byte_to_char(&line.text, byte);
        }
        top = bottom;
        base += para_chars + 1;
    }
    base.saturating_sub(1)
}

/// The keyboard in a multi-line field: moves the caret, edits, copies and pastes. Never returns
/// Paste, Copy or Cut (they are done); Enter inserts a newline, Escape and Pass are the page's.
pub(crate) fn handle(edit: &mut TextArea, ev: &KeyDownEvent, cx: &mut App) -> Key {
    let k = &ev.keystroke;
    let command = (k.modifiers.control || k.modifiers.platform)
        && !crate::line_edit::altgr_text(
            &k.modifiers,
            k.key_char.as_deref(),
            crate::line_edit::ALTGR_IS_CTRL_ALT,
        );
    match edit.key(&k.key, k.key_char.as_deref(), command, k.modifiers.shift) {
        Key::Paste => {
            if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                edit.insert(&text);
            }
            Key::Edited
        }
        Key::Copy(s) => {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(s));
            Key::Moved
        }
        Key::Cut(s) => {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(s));
            Key::Edited
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_newlines_and_limits_count_characters() {
        let mut a = TextArea::new(String::new(), 10);
        for ch in "ab".chars() {
            let s = ch.to_string();
            assert_eq!(a.key("a", Some(&s), false, false), Key::Edited);
        }
        assert_eq!(a.key("enter", None, false, false), Key::Edited);
        for ch in "hello".chars() {
            let s = ch.to_string();
            a.key("a", Some(&s), false, false);
        }
        assert_eq!(a.text(), "ab\nhello");
        // The limit truncates further typing.
        for ch in "0123456789".chars() {
            let s = ch.to_string();
            a.key("a", Some(&s), false, false);
        }
        assert_eq!(a.text().chars().count(), 10);
    }

    #[test]
    fn backspace_removes_newlines_and_undo_restores() {
        let mut a = TextArea::new("one\ntwo".into(), 100);
        a.key("backspace", None, false, false);
        assert_eq!(a.text(), "one\ntw");
        a.key("z", None, true, false);
        assert_eq!(a.text(), "one\ntwo");
        a.key("z", None, true, true);
        assert_eq!(a.text(), "one\ntw");
    }

    #[test]
    fn paste_normalises_crlf_and_select_all_copies() {
        let mut a = TextArea::new("x".into(), 100);
        a.insert("a\r\nb\rc");
        assert_eq!(a.text(), "xa\nb\nc");
        a.key("a", None, true, false);
        assert_eq!(a.selected(), "xa\nb\nc");
        a.insert("z");
        assert_eq!(a.text(), "z");
    }

    #[test]
    fn vertical_movement_without_layout_moves_between_lines() {
        let mut a = TextArea::new("abc\ndef".into(), 100);
        a.key("home", None, true, false);
        a.key("down", None, false, false);
        a.key("right", None, false, false);
        a.key("up", None, false, false);
        a.caret = 0;
        a.key("end", None, false, false);
        assert_eq!(a.caret, 3);
        a.key("down", None, false, false);
        assert_eq!(a.caret, 7);
        a.key("home", None, false, false);
        assert_eq!(a.caret, 4);
        a.key("end", None, false, false);
        assert_eq!(a.caret, 7);
    }

    #[test]
    fn character_byte_helpers_handle_multibyte_text() {
        let s = "héllo 🌅!";
        let b = char_to_byte(s, 2);
        assert_eq!(b, 3);
        assert_eq!(byte_to_char(s, b), 2);
        assert_eq!(byte_to_char(s, 4), 2);
    }
}
