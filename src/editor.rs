use gpui::{prelude::*, *};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

use mailgull::rich::{self, Styles};
type Snapshot = (String, usize, Styles);
pub struct Edited;
pub struct Editor {
    pub focus: FocusHandle,
    pub value: String,
    pub placeholder: SharedString,
    pub multiline: bool,
    pub secret: bool,
    pub dark: bool,
    pub styles: Styles,
    pub rich: bool,
    pending: Option<u8>,
    ghost: String,
    anchor: usize,
    head: usize,
    marked: Option<Range<usize>>,
    dragging: bool,
    lines: Vec<WrappedLine>,
    origin: Point<Pixels>,
    area: Bounds<Pixels>,
    offset: Point<Pixels>,
    scroll_to_cursor: bool,
    height: Pixels,
    history: Vec<Snapshot>,
    future: Vec<Snapshot>,
}
impl EventEmitter<Edited> for Editor {}
const LINE: f32 = 20.;
fn byte_position(s: &str, offset: usize) -> usize {
    let mut utf = 0;
    for (i, c) in s.char_indices() {
        utf += c.len_utf16();
        if utf > offset {
            return i;
        }
    }
    s.len()
}
fn utf_position(s: &str, index: usize) -> usize {
    s[..s.floor_char_boundary(index.min(s.len()))]
        .encode_utf16()
        .count()
}
impl Editor {
    pub fn new(placeholder: &str, multiline: bool, secret: bool, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            value: String::new(),
            placeholder: placeholder.to_owned().into(),
            multiline,
            secret,
            dark: false,
            rich: false,
            styles: Styles::default(),
            pending: None,
            ghost: String::new(),
            anchor: 0,
            head: 0,
            marked: None,
            dragging: false,
            lines: vec![],
            origin: Point::default(),
            area: Bounds::default(),
            offset: Point::default(),
            scroll_to_cursor: true,
            height: px(LINE),
            history: vec![],
            future: vec![],
        }
    }
    pub fn set(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.styles.0.clear();
        self.pending = None;
        self.ghost.clear();
        self.value = text.into();
        self.history.clear();
        self.future.clear();
        self.marked = None;
        self.head = self.value.len();
        self.anchor = self.head;
        self.scroll_to_cursor = true;
        cx.notify();
    }
    pub fn start(&mut self, cx: &mut Context<Self>) {
        self.head = 0;
        self.anchor = 0;
        self.scroll_to_cursor = true;
        cx.notify();
    }
    pub fn prefix(&self) -> &str {
        &self.value[..self.head]
    }
    pub fn suggesting(&self) -> bool {
        !self.ghost.is_empty()
    }
    pub fn composing(&self) -> bool {
        self.marked.is_some()
    }
    pub fn suggest(&mut self, at: usize, value: &str, cx: &mut Context<Self>) {
        if self.head == at && self.range().is_empty() && self.marked.is_none() && !self.secret {
            self.ghost = value.into();
        } else {
            self.ghost.clear();
        }
        cx.notify();
    }
    fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
    fn to_utf(&self, r: Range<usize>) -> Range<usize> {
        utf_position(&self.value, r.start)..utf_position(&self.value, r.end)
    }
    fn to_bytes(&self, r: Range<usize>) -> Range<usize> {
        let a = byte_position(&self.value, r.start);
        let b = byte_position(&self.value, r.end);
        a.min(b)..a.max(b)
    }
    fn move_to(&mut self, i: usize, extend: bool, cx: &mut Context<Self>) {
        self.ghost.clear();
        self.pending = None;
        self.head = self.value.floor_char_boundary(i.min(self.value.len()));
        if !extend {
            self.anchor = self.head;
        }
        self.scroll_to_cursor = true;
        cx.notify();
    }
    fn change(&mut self, r: Range<usize>, text: &str, composing: bool, cx: &mut Context<Self>) {
        self.ghost.clear();
        let s = if self.multiline {
            text.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            text.replace(['\n', '\r'], " ")
        };
        if self.value.len() - r.len() + s.len() > 2_000_000 {
            return;
        }
        if !self.secret && self.marked.is_none() {
            self.snapshot();
        }
        let bits = self.attributes();
        self.styles.replace(r.clone(), s.len(), bits);
        self.head = r.start + s.len();
        self.anchor = self.head;
        self.marked = if composing && !s.is_empty() {
            Some(r.start..self.head)
        } else {
            None
        };
        self.value.replace_range(r, &s);
        self.scroll_to_cursor = true;
        if !composing {
            cx.emit(Edited);
        }
        cx.notify();
    }
    pub fn apply_revision(&mut self, new: &str, cx: &mut Context<Self>) {
        let old = self.value.len();
        // Store the previous text and spans as one undoable edit.
        self.pending = Some(0);
        self.change(0..old, new, false, cx);
        self.pending = None;
    }
    pub fn insert(&mut self, s: &str, cx: &mut Context<Self>) {
        self.change(self.range(), s, false, cx);
    }
    fn snapshot(&mut self) {
        if !self.history.is_empty()
            && (self.history.len() >= 60
                || self.value.len().saturating_mul(self.history.len()) > 4_000_000)
        {
            self.history.remove(0);
        }
        self.history
            .push((self.value.clone(), self.head, self.styles.clone()));
        self.future.clear();
    }
    pub fn attributes(&self) -> u8 {
        if !self.rich {
            return 0;
        }
        self.pending.unwrap_or_else(|| {
            let r = self.range();
            self.styles.at(if r.is_empty() {
                self.head.saturating_sub(1)
            } else {
                r.start
            })
        })
    }
    pub fn format(&mut self, delimiter: &str, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            return;
        }
        self.rich = true;
        let selected = self.range();
        let bits = rich::style(delimiter);
        if selected.is_empty() {
            self.pending = Some(self.attributes() ^ bits);
        } else {
            self.snapshot();
            self.pending = None;
            self.styles.toggle(selected, bits, self.value.len());
        }
        cx.emit(Edited);
        cx.notify();
    }
    fn undo(&mut self, redo: bool, cx: &mut Context<Self>) {
        let (from, to) = if redo {
            (&mut self.future, &mut self.history)
        } else {
            (&mut self.history, &mut self.future)
        };
        if let Some((s, i, styles)) = from.pop() {
            to.push((
                std::mem::replace(&mut self.value, s),
                self.head,
                std::mem::replace(&mut self.styles, styles),
            ));
            self.move_to(i, false, cx);
            cx.emit(Edited);
        }
    }
    fn point_for(&self, index: usize) -> Point<Pixels> {
        let mut start = 0;
        let mut pos = self.origin;
        for line in &self.lines {
            let end = start + line.len();
            if index <= end {
                return pos
                    + line
                        .position_for_index(index.saturating_sub(start), px(LINE))
                        .unwrap_or_default();
            }
            pos.y += line.size(px(LINE)).height;
            start = end + 1;
        }
        pos
    }
    fn index_for(&self, p: Point<Pixels>) -> usize {
        let mut start = 0;
        let mut pos = self.origin;
        for line in &self.lines {
            let height = line.size(px(LINE)).height;
            if p.y < pos.y + height {
                let relative = point((p.x - pos.x).max(px(0.)), (p.y - pos.y).max(px(0.)));
                let b = line
                    .closest_index_for_position(relative, px(LINE))
                    .unwrap_or_else(|b| b);
                let shown = start + b;
                let actual = if shown > self.head {
                    shown.saturating_sub(self.ghost.len()).max(self.head)
                } else {
                    shown
                };
                return self.value.floor_char_boundary(actual.min(self.value.len()));
            }
            pos.y += height;
            start += line.len() + 1;
        }
        self.value.len()
    }
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            return;
        }
        let k = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        let r = self.range();
        let left = || {
            self.value[..self.head]
                .grapheme_indices(true)
                .next_back()
                .map_or(0, |(i, _)| i)
        };
        let right = || {
            self.head
                + self.value[self.head..]
                    .graphemes(true)
                    .next()
                    .map_or(0, str::len)
        };
        match (m.platform, k) {
            (true, "a") => {
                self.anchor = 0;
                self.move_to(self.value.len(), true, cx);
            }
            (true, "c" | "x") => {
                if !self.secret && !r.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.value[r].into()));
                }
                if k == "x" {
                    self.insert("", cx);
                }
            }
            (true, "v") => {
                if let Some(t) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.insert(&t, cx);
                }
            }
            (true, "z") => self.undo(m.shift, cx),
            (true, "b") if self.rich => self.format("**", cx),
            (true, "i") if self.rich => self.format("*", cx),
            (true, "u") if self.rich => self.format("__", cx),
            (false, "backspace" | "delete") => {
                let range = if !r.is_empty() {
                    r
                } else if k == "backspace" {
                    left()..self.head
                } else {
                    self.head..right()
                };
                self.change(range, "", false, cx);
            }
            (false, "left") => self.move_to(
                if !m.shift && !r.is_empty() {
                    r.start
                } else {
                    left()
                },
                m.shift,
                cx,
            ),
            (false, "right") => self.move_to(
                if !m.shift && !r.is_empty() {
                    r.end
                } else {
                    right()
                },
                m.shift,
                cx,
            ),
            (true, "left") | (_, "home") => self.move_to(
                self.value[..self.head].rfind('\n').map_or(0, |n| n + 1),
                m.shift,
                cx,
            ),
            (true, "right") | (_, "end") => self.move_to(
                self.value[self.head..]
                    .find('\n')
                    .map_or(self.value.len(), |i| self.head + i),
                m.shift,
                cx,
            ),
            (true, "up") => self.move_to(0, m.shift, cx),
            (true, "down") => self.move_to(self.value.len(), m.shift, cx),
            (false, "up" | "down") if self.multiline => {
                let p = self.point_for(self.head);
                let next = self.index_for(
                    p + point(px(0.), px(if k == "up" { -LINE + 1. } else { LINE + 1. })),
                );
                self.move_to(next, m.shift, cx);
            }
            (false, "enter" | "return") if self.multiline => self.insert("\n", cx),
            _ => return,
        }
        cx.stop_propagation();
        window.prevent_default();
        window.notify_text_input_changed(&self.focus);
    }
    fn paint(&mut self, area: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.area = area;
        let focused = self.focus.is_focused(window);
        window.handle_input(&self.focus, ElementInputHandler::new(area, cx.entity()), cx);
        let empty = self.value.is_empty() && self.ghost.is_empty();
        let text: SharedString = if empty {
            self.placeholder.clone()
        } else if self.secret {
            "*".repeat(self.value.len()).into()
        } else if !self.ghost.is_empty() {
            format!(
                "{}{}{}",
                self.prefix(),
                self.ghost,
                &self.value[self.head..]
            )
            .into()
        } else {
            self.value.clone().into()
        };
        let mut run = window.text_style().to_run(text.len());
        run.color = rgb(match (empty, self.dark) {
            (true, true) => 0xb4c1d5,
            (true, false) => 0x637188,
            (false, true) => 0xf4f7ff,
            _ => 0x212a3b,
        })
        .into();
        let mut runs = Vec::new();
        let selection = self.marked.clone().unwrap_or_else(|| self.range());
        if empty {
            run.font.weight = FontWeight(350.);
            runs.push(run);
        } else {
            let ghost = self.head..self.head + self.ghost.len();
            let mut cuts = vec![
                0,
                text.len(),
                ghost.start,
                ghost.end,
                selection.start,
                selection.end,
            ];
            if self.rich {
                for s in &self.styles.0 {
                    cuts.extend(
                        [s.range.start, s.range.end]
                            .map(|i| if i > self.head { i + ghost.len() } else { i }),
                    );
                }
            }
            cuts.sort_unstable();
            cuts.dedup();
            for pair in cuts.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let mut segment = TextRun {
                    len: b - a,
                    ..run.clone()
                };
                if ghost.contains(&a) {
                    segment.color = rgb(if self.dark { 0x9eacf6 } else { 0x8275b2 }).into();
                } else {
                    if focused && selection.contains(&a) {
                        segment.background_color =
                            Some(rgb(if self.dark { 0x274b7d } else { 0xc9e0ff }).into());
                    }
                    if self.rich {
                        let attr = self
                            .styles
                            .at(if a >= ghost.end { a - ghost.len() } else { a });
                        if attr & rich::BOLD != 0 {
                            segment.font.weight = FontWeight::BOLD;
                        }
                        if attr & rich::ITALIC != 0 {
                            segment.font.style = FontStyle::Italic;
                        }
                        if attr & rich::UNDERLINE != 0 {
                            segment.underline = Some(UnderlineStyle {
                                thickness: px(1.),
                                color: None,
                                wavy: false,
                            });
                        }
                        if attr & rich::STRIKE != 0 {
                            segment.strikethrough = Some(StrikethroughStyle {
                                thickness: px(1.),
                                color: None,
                            });
                        }
                    }
                }
                runs.push(segment);
            }
        }
        let width = self
            .multiline
            .then_some((area.size.width - px(6.)).max(px(12.)));
        let font_size = window.text_style().font_size.to_pixels(window.rem_size());
        let Ok(lines) = window
            .text_system()
            .shape_text(text, font_size, &runs, width, None)
        else {
            return;
        };
        self.lines = lines.into_vec();
        self.height = self
            .lines
            .iter()
            .fold(px(0.), |acc, line| acc + line.size(px(LINE)).height);
        let center = if self.multiline {
            px(0.)
        } else {
            ((area.size.height - px(LINE)) * 0.5).max(px(0.))
        };
        self.origin = area.origin + point(px(0.), center) - self.offset;
        if self.scroll_to_cursor && focused {
            let p = self.point_for(self.head);
            if p.x > area.right() - px(3.) {
                self.offset.x += p.x - area.right() + px(3.);
            }
            if p.x < area.left() {
                self.offset.x = (self.offset.x + p.x - area.left()).max(px(0.));
            }
            if p.y + px(LINE) > area.bottom() {
                self.offset.y += p.y + px(LINE) - area.bottom();
            }
            if p.y < area.top() {
                self.offset.y = (self.offset.y + p.y - area.top()).max(px(0.));
            }
            self.scroll_to_cursor = false;
        }
        if self.multiline || empty {
            self.offset.x = px(0.);
        }
        self.offset.y = self
            .offset
            .y
            .min((self.height - area.size.height).max(px(0.)));
        self.origin = area.origin + point(px(0.), center) - self.offset;
        window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
            let mut origin = self.origin;
            for line in &self.lines {
                let h = line.size(px(LINE)).height;
                if origin.y > area.bottom() {
                    break;
                }
                if origin.y + h > area.top() {
                    let _ =
                        line.paint_background(origin, px(LINE), TextAlign::Left, None, window, cx);
                    let _ = line.paint(origin, px(LINE), TextAlign::Left, None, window, cx);
                }
                origin.y += h;
            }
            if focused && (self.range().is_empty() || self.marked.is_some()) {
                let p = self.point_for(self.head) + point(px(0.), px(2.));
                window.paint_quad(fill(
                    Bounds::new(p, size(px(1.5), px(16.))),
                    rgb(if self.dark { 0x8ab4f8 } else { 0x1662cf }),
                ));
            }
        });
    }
}
impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = cx.entity();
        div()
            .id("editor")
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .cursor_text()
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, w, cx| {
                    this.focus.focus(w, cx);
                    let i = this.index_for(event.position);
                    this.dragging = true;
                    if event.click_count >= 2 {
                        this.anchor = 0;
                        this.move_to(this.value.len(), true, cx);
                    } else {
                        this.move_to(i, event.modifiers.shift, cx);
                    }
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if this.dragging && e.pressed_button == Some(MouseButton::Left) {
                    this.move_to(this.index_for(e.position), true, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                if !this.multiline || this.height <= this.area.size.height {
                    return;
                }
                this.scroll_to_cursor = false;
                this.offset.y = (this.offset.y - e.delta.pixel_delta(px(LINE)).y)
                    .clamp(px(0.), this.height - this.area.size.height);
                cx.stop_propagation();
                cx.notify();
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, cx| editor.update(cx, |this, cx| this.paint(bounds, w, cx)),
                )
                .size_full(),
            )
    }
}
impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let bytes = self.to_bytes(r);
        *adjusted = Some(self.to_utf(bytes.clone()));
        if self.secret {
            None
        } else {
            Some(self.value[bytes].into())
        }
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.to_utf(self.range()),
            reversed: self.anchor > self.head,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.clone().map(|r| self.to_utf(r))
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.emit(Edited);
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bytes = r
            .map(|r| self.to_bytes(r))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.range());
        self.change(bytes, s, false, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        selection: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bytes = r
            .map(|r| self.to_bytes(r))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.range());
        let start = bytes.start;
        self.change(bytes, s, true, cx);
        if let Some(sel) = selection
            && let Some(m) = self.marked.clone()
        {
            self.anchor = start + byte_position(&self.value[m.clone()], sel.start);
            self.head = start + byte_position(&self.value[m], sel.end);
        }
    }
    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let bytes = self.to_bytes(r);
        let a = self.point_for(bytes.start);
        let b = self.point_for(bytes.end);
        Some(Bounds::new(a, size((b.x - a.x).max(px(1.)), px(LINE))))
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(utf_position(&self.value, self.index_for(p)))
    }
    fn set_selected_text_range(&mut self, r: Range<usize>, _: &mut Window, cx: &mut Context<Self>) {
        let r = self.to_bytes(r);
        self.anchor = r.start;
        self.move_to(r.end, true, cx);
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.value.encode_utf16().count())
    }
}
#[cfg(test)]
mod tests {
    use super::{byte_position, utf_position};
    #[test]
    fn ime_surrogates_and_emoji() {
        let text = "A海🕊️中文";
        for (byte, _) in text.char_indices() {
            assert_eq!(byte_position(text, utf_position(text, byte)), byte);
        }
        assert_eq!(byte_position(text, 3), 4);
        assert_eq!(byte_position(text, 4), 8);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "../tests/qa/editor.rs"]
mod input_tests;
