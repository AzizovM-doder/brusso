//! Bruno's terminal, the third tab of Dev Tools: a shell on a pseudo terminal.
//!
//! The screen is kept by `alacritty_terminal`, the core of the Alacritty
//! terminal; this file draws it and turns keys into what a shell reads.

use std::{borrow::Cow, collections::HashMap, path::PathBuf, sync::Arc};

use alacritty_terminal::{
    event::{Event, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point as GridPoint, Side},
    selection::{Selection, SelectionType},
    sync::FairMutex,
    term::{cell::Flags, Config, Term, TermMode},
    tty,
    vte::ansi::{Color, CursorShape, NamedColor, Rgb},
};
use futures::{channel::mpsc, StreamExt as _};
use gpui::{
    actions, canvas, div, fill, outline, point, px, size, App, AppContext as _, BorderStyle,
    Bounds, ClipboardItem, Context, EventEmitter, FocusHandle, Focusable, Font, FontStyle,
    FontWeight, Hsla, InteractiveElement as _, IntoElement, KeyBinding, KeyDownEvent, Keystroke,
    MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, Point, Render,
    ScrollEvent, ShapedLine, Styled as _, TextAlign, TextRun, UnderlineStyle, Window,
};
use gpui_component::ActiveTheme as _;

use super::theme::{self, r};

actions!(brusso_terminal, [SendTab, SendBackTab, CopyText, PasteText]);

/// The keys a terminal takes before the window does.
pub fn key_bindings() -> Vec<KeyBinding> {
    const HERE: Option<&str> = Some("Terminal");
    // Ctrl+C belongs to the shell, so only macOS can copy with its usual keys.
    let (copy, paste) = if cfg!(target_os = "macos") {
        ("cmd-c", "cmd-v")
    } else {
        ("ctrl-shift-c", "ctrl-shift-v")
    };
    vec![
        KeyBinding::new("tab", SendTab, HERE),
        KeyBinding::new("shift-tab", SendBackTab, HERE),
        KeyBinding::new(copy, CopyText, HERE),
        KeyBinding::new(paste, PasteText, HERE),
    ]
}

/// The shell ended: its session leaves the list.
pub struct Exited;

#[derive(Clone)]
struct Proxy(mpsc::UnboundedSender<Event>);

impl EventListener for Proxy {
    fn send_event(&self, event: Event) {
        // The view may be gone already.
        let _ = self.0.unbounded_send(event);
    }
}

#[derive(Clone, Copy)]
struct Size {
    columns: usize,
    lines: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.lines
    }

    fn screen_lines(&self) -> usize {
        self.lines
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

/// Where the last frame drew the grid, for the mouse.
#[derive(Clone, Copy, Default)]
struct Placed {
    origin: Point<Pixels>,
    cell: Pixels,
    line: Pixels,
}

/// One frame, ready to be painted.
struct Frame {
    fills: Vec<(Bounds<Pixels>, Hsla)>,
    text: Vec<(Point<Pixels>, ShapedLine)>,
    hollow: Option<(Bounds<Pixels>, Hsla)>,
    line: Pixels,
}

pub struct TerminalView {
    pub cwd: PathBuf,
    term: Arc<FairMutex<Term<Proxy>>>,
    sender: EventLoopSender,
    size: WindowSize,
    focus: FocusHandle,
    placed: Placed,
    selecting: bool,
    /// What the wheel turned that is not a whole line yet.
    scrolled: f32,
}

impl EventEmitter<Exited> for TerminalView {}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Drop for TerminalView {
    fn drop(&mut self) {
        // Ends the shell with its session.
        let _ = self.sender.send(Msg::Shutdown);
    }
}

impl TerminalView {
    /// Starts the user's shell in `cwd`.
    pub fn open(cwd: PathBuf, cx: &mut App) -> std::io::Result<gpui::Entity<Self>> {
        let (sent, mut events) = mpsc::unbounded();
        let proxy = Proxy(sent);
        let size = WindowSize {
            num_lines: 24,
            num_cols: 80,
            cell_width: 8,
            cell_height: 18,
        };
        let mut env = HashMap::from([
            ("TERM".to_string(), "xterm-256color".to_string()),
            ("COLORTERM".to_string(), "truecolor".to_string()),
        ]);
        // Without a locale a shell takes Cyrillic and other letters for keys.
        if ["LC_ALL", "LC_CTYPE", "LANG"]
            .iter()
            .all(|name| std::env::var_os(name).is_none_or(|v| v.is_empty()))
        {
            let locale = if cfg!(target_os = "macos") {
                "en_US.UTF-8"
            } else {
                "C.UTF-8"
            };
            env.insert("LANG".to_string(), locale.to_string());
        }
        let options = tty::Options {
            working_directory: Some(cwd.clone()),
            env,
            ..Default::default()
        };
        let pty = tty::new(&options, size, 0)?;
        let grid = Size {
            columns: size.num_cols.into(),
            lines: size.num_lines.into(),
        };
        let term = Arc::new(FairMutex::new(Term::new(
            Config::default(),
            &grid,
            proxy.clone(),
        )));
        let reader = EventLoop::new(term.clone(), proxy, pty, false, false)?;
        let sender = reader.channel();
        reader.spawn();

        Ok(cx.new(|cx| {
            cx.spawn(async move |this, cx| {
                while let Some(event) = events.next().await {
                    let seen = this.update(cx, |this: &mut Self, cx| this.on_event(event, cx));
                    if seen.is_err() {
                        break;
                    }
                }
            })
            .detach();
            TerminalView {
                cwd,
                term,
                sender,
                size,
                focus: cx.focus_handle(),
                placed: Placed::default(),
                selecting: false,
                scrolled: 0.,
            }
        }))
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Wakeup | Event::MouseCursorDirty | Event::CursorBlinkingChange => cx.notify(),
            Event::PtyWrite(text) => self.write(text.into_bytes()),
            Event::ClipboardStore(_, text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text))
            }
            Event::ColorRequest(index, answer) => {
                let (r, g, b) = rgb_of(named_color(index, cx.theme().is_dark()));
                self.write(answer(Rgb { r, g, b }).into_bytes());
            }
            Event::TextAreaSizeRequest(answer) => self.write(answer(self.size).into_bytes()),
            Event::ChildExit(_) | Event::Exit => cx.emit(Exited),
            // A program may not read the clipboard unasked.
            Event::ClipboardLoad(..) | Event::Title(_) | Event::ResetTitle | Event::Bell => {}
        }
    }

    fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let _ = self.sender.send(Msg::Input(bytes.into()));
    }

    /// Typing brings the screen back to the newest line.
    fn type_bytes(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        {
            let mut term = self.term.lock();
            term.selection = None;
            term.scroll_display(Scroll::Bottom);
        }
        self.write(bytes);
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let mode = *self.term.lock().mode();
        if let Some(bytes) = encode(&event.keystroke, mode.contains(TermMode::APP_CURSOR)) {
            cx.stop_propagation();
            self.type_bytes(bytes, cx);
        }
    }

    fn copy(&mut self, _: &CopyText, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.term.lock().selection_to_string() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn paste(&mut self, _: &PasteText, _: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let bracketed = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        let bytes = if bracketed {
            // The text must not be able to end the paste early.
            format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).into_bytes()
        } else {
            text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
        };
        self.type_bytes(bytes, cx);
    }

    fn cell_at(&self, position: Point<Pixels>) -> Option<(GridPoint, Side)> {
        let placed = self.placed;
        if placed.cell <= px(0.) || placed.line <= px(0.) {
            return None;
        }
        let x = f32::from(position.x - placed.origin.x).max(0.) / f32::from(placed.cell);
        let y = f32::from(position.y - placed.origin.y).max(0.) / f32::from(placed.line);
        let column = (x as usize).min(usize::from(self.size.num_cols).saturating_sub(1));
        let row = (y as usize).min(usize::from(self.size.num_lines).saturating_sub(1));
        let offset = self.term.lock().grid().display_offset();
        let side = if x.fract() < 0.5 {
            Side::Left
        } else {
            Side::Right
        };
        Some((
            GridPoint::new(Line(row as i32 - offset as i32), Column(column)),
            side,
        ))
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if let Some((at, side)) = self.cell_at(event.position) {
            let kind = match event.click_count {
                2 => SelectionType::Semantic,
                3 => SelectionType::Lines,
                _ => SelectionType::Simple,
            };
            self.term.lock().selection = Some(Selection::new(kind, at, side));
            self.selecting = true;
            cx.notify();
        }
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selecting {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            self.selecting = false;
            return;
        }
        if let Some((at, side)) = self.cell_at(event.position) {
            if let Some(selection) = self.term.lock().selection.as_mut() {
                selection.update(at, side);
            }
            cx.notify();
        }
    }

    fn wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.placed.line <= px(0.) {
            return;
        }
        let delta = event.delta.pixel_delta(self.placed.line).y;
        self.scrolled += f32::from(delta) / f32::from(self.placed.line);
        let lines = self.scrolled as i32;
        if lines == 0 {
            return;
        }
        self.scrolled -= lines as f32;
        let mode = *self.term.lock().mode();
        // A full-screen program such as `less` scrolls with the arrows.
        if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            let key = match (lines > 0, mode.contains(TermMode::APP_CURSOR)) {
                (true, true) => "\x1bOA",
                (true, false) => "\x1b[A",
                (false, true) => "\x1bOB",
                (false, false) => "\x1b[B",
            };
            self.write(key.repeat(lines.unsigned_abs() as usize).into_bytes());
        } else {
            self.term.lock().scroll_display(Scroll::Delta(lines));
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Fits the grid to `bounds` and shapes what it shows.
    fn frame(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) -> Frame {
        let dark = cx.theme().is_dark();
        let family = cx.theme().mono_font_family.clone();
        let font_size = r(14.).to_pixels(window.rem_size());
        let font = gpui::font(family);
        let probe = window.text_system().shape_line(
            "M".into(),
            font_size,
            &[run(1, &font, gpui::black(), false, false, false)],
            None,
        );
        let cell = probe.width.max(px(1.));
        let line = (font_size * 1.25).ceil();
        let columns = (f32::from(bounds.size.width) / f32::from(cell)).max(2.) as u16;
        let lines = (f32::from(bounds.size.height) / f32::from(line)).max(1.) as u16;
        if columns != self.size.num_cols || lines != self.size.num_lines {
            self.size = WindowSize {
                num_lines: lines,
                num_cols: columns,
                cell_width: f32::from(cell) as u16,
                cell_height: f32::from(line) as u16,
            };
            self.term.lock().resize(Size {
                columns: columns.into(),
                lines: lines.into(),
            });
            let _ = self.sender.send(Msg::Resize(self.size));
        }
        self.placed = Placed {
            origin: bounds.origin,
            cell,
            line,
        };

        let focused = self.focus.is_focused(window);
        let term = self.term.lock();
        let content = term.renderable_content();
        let offset = content.display_offset as i32;
        let (cursor_at, shape) = (content.cursor.point, content.cursor.shape);
        let background = named_color(NamedColor::Background as usize, dark);
        let foreground = named_color(NamedColor::Foreground as usize, dark);
        let selected = named_color(NamedColor::Cursor as usize, dark).opacity(0.25);
        let resolve = |color: Color| match color {
            Color::Spec(c) => gpui::rgb(u32::from_be_bytes([0, c.r, c.g, c.b])).into(),
            Color::Indexed(index) => indexed_color(index, dark),
            Color::Named(name) => named_color(name as usize, dark),
        };

        let mut fills = vec![(bounds, background)];
        let mut text = Vec::new();
        let mut hollow = None;
        // Neighbouring cells are shaped together; `piece` is what is being put
        // together: where it starts, its text and its styles.
        let mut piece: (i32, usize, String, Vec<TextRun>, usize) =
            (0, 0, String::new(), Vec::new(), 0);
        let mut flush = |piece: &mut (i32, usize, String, Vec<TextRun>, usize),
                         window: &mut Window| {
            let (row, column, content, runs, _) = std::mem::take(piece);
            if content.trim().is_empty() && runs.iter().all(|r| r.underline.is_none()) {
                return;
            }
            let at = point(
                bounds.origin.x + cell * column as f32,
                bounds.origin.y + line * row as f32,
            );
            let shaped =
                window
                    .text_system()
                    .shape_line(content.into(), font_size, &runs, Some(cell));
            text.push((at, shaped));
        };

        for item in content.display_iter {
            let row = item.point.line.0 + offset;
            let column = item.point.column.0;
            let data = item.cell;
            if data.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let wide = data.flags.contains(Flags::WIDE_CHAR);
            let width = if wide { cell * 2. } else { cell };
            let area = Bounds::new(
                point(
                    bounds.origin.x + cell * column as f32,
                    bounds.origin.y + line * row as f32,
                ),
                size(width, line),
            );
            let (mut fg, mut bg) = (resolve(data.fg), resolve(data.bg));
            if data.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if data.flags.contains(Flags::DIM) {
                fg = fg.opacity(0.7);
            }
            if bg != background {
                fills.push((area, bg));
            }
            if content
                .selection
                .is_some_and(|selection| selection.contains(item.point))
            {
                fills.push((area, selected));
            }
            if item.point == cursor_at && shape != CursorShape::Hidden {
                if focused {
                    let cursor = named_color(NamedColor::Cursor as usize, dark);
                    fills.push((area, cursor));
                    fg = background;
                } else {
                    hollow = Some((area, foreground));
                }
            }
            let character = if data.flags.contains(Flags::HIDDEN) || data.c == '\t' {
                ' '
            } else {
                data.c
            };
            // A wide character, or a gap, starts a new piece.
            if piece.2.is_empty() || piece.0 != row || piece.4 != column || wide {
                flush(&mut piece, window);
                piece.0 = row;
                piece.1 = column;
            }
            let mut cell_text = character.to_string();
            if let Some(marks) = data.zerowidth() {
                cell_text.extend(marks);
            }
            let style = run(
                cell_text.len(),
                &font,
                fg,
                data.flags.contains(Flags::BOLD),
                data.flags.contains(Flags::ITALIC),
                data.flags.intersects(Flags::ALL_UNDERLINES),
            );
            piece.2.push_str(&cell_text);
            piece.3.push(style);
            piece.4 = column + 1;
            if wide {
                flush(&mut piece, window);
            }
        }
        flush(&mut piece, window);

        Frame {
            fills,
            text,
            hollow,
            line,
        }
    }
}

fn run(len: usize, font: &Font, color: Hsla, bold: bool, italic: bool, under: bool) -> TextRun {
    let mut font = font.clone();
    if bold {
        font.weight = FontWeight::BOLD;
    }
    if italic {
        font.style = FontStyle::Italic;
    }
    TextRun {
        len,
        font,
        color,
        background_color: None,
        underline: under.then(|| UnderlineStyle {
            thickness: px(1.),
            color: Some(color),
            wavy: false,
        }),
        strikethrough: None,
    }
}

/// The sixteen colors and the defaults, as Bruno's themes give them.
fn named_color(index: usize, dark: bool) -> Hsla {
    let hsl = |h: f32, s: f32, l: f32| gpui::hsla(h / 360., s / 100., l / 100., 1.);
    let colors = theme::colors(dark);
    let foreground = if dark { 0xcccccc } else { 0x212529 };
    let background = if dark { 0x1e1e1e } else { 0xf8f9fa };
    let (red, green, yellow, blue, magenta, cyan) = if dark {
        (
            hsl(8., 70., 52.),
            hsl(140., 72., 68.),
            hsl(24., 88., 72.),
            hsl(210., 90., 76.),
            hsl(285., 72., 75.),
            hsl(185., 60., 65.),
        )
    } else {
        (
            hsl(8., 60., 52.),
            hsl(145., 50., 36.),
            hsl(35., 85., 42.),
            hsl(214., 55., 45.),
            hsl(280., 45., 48.),
            hsl(185., 55., 36.),
        )
    };
    // Bright colors are the same as the plain ones, and so are the dim ones.
    match index {
        0 | 8 => {
            if index == 8 {
                theme::hex(colors.muted)
            } else {
                theme::hex(if dark { 0x1e1e1e } else { 0x212529 })
            }
        }
        1 | 9 => red,
        2 | 10 => green,
        3 | 11 => yellow,
        4 | 12 => blue,
        5 | 13 => magenta,
        6 | 14 => cyan,
        7 | 15 => theme::hex(if dark { 0xcccccc } else { 0x6c757d }),
        i if i == NamedColor::Background as usize => theme::hex(background),
        i if i == NamedColor::Cursor as usize => theme::hex(foreground),
        _ => theme::hex(foreground),
    }
}

/// The 256-color table: the sixteen, a 6×6×6 cube and 24 greys.
fn indexed_color(index: u8, dark: bool) -> Hsla {
    match index {
        0..=15 => named_color(index.into(), dark),
        16..=231 => {
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            let n = index - 16;
            let (r, g, b) = (level(n / 36), level(n / 6 % 6), level(n % 6));
            gpui::rgb(u32::from_be_bytes([0, r, g, b])).into()
        }
        _ => {
            let grey = 8 + (index - 232) * 10;
            gpui::rgb(u32::from_be_bytes([0, grey, grey, grey])).into()
        }
    }
}

fn rgb_of(color: Hsla) -> (u8, u8, u8) {
    let c = gpui::Rgba::from(color);
    let byte = |v: f32| (v * 255.).round() as u8;
    (byte(c.r), byte(c.g), byte(c.b))
}

/// What a terminal program reads for a key, or nothing for a key that is not
/// for it.
fn encode(key: &Keystroke, application: bool) -> Option<Vec<u8>> {
    let m = &key.modifiers;
    if m.platform {
        return None;
    }
    // The arrows and their neighbours say which modifiers are held.
    let held = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.control);
    let cursor = |letter: char| {
        if held > 1 {
            format!("\x1b[1;{held}{letter}")
        } else if application {
            format!("\x1bO{letter}")
        } else {
            format!("\x1b[{letter}")
        }
    };
    let tilde = |number: u8| {
        if held > 1 {
            format!("\x1b[{number};{held}~")
        } else {
            format!("\x1b[{number}~")
        }
    };
    let escaped = |bytes: &[u8]| {
        let mut out = if m.alt { vec![0x1b] } else { Vec::new() };
        out.extend_from_slice(bytes);
        out
    };
    let named: Option<String> = match key.key.as_str() {
        "up" => Some(cursor('A')),
        "down" => Some(cursor('B')),
        "right" => Some(cursor('C')),
        "left" => Some(cursor('D')),
        "home" => Some(cursor('H')),
        "end" => Some(cursor('F')),
        "insert" => Some(tilde(2)),
        "delete" => Some(tilde(3)),
        "pageup" => Some(tilde(5)),
        "pagedown" => Some(tilde(6)),
        "f1" => Some("\x1bOP".into()),
        "f2" => Some("\x1bOQ".into()),
        "f3" => Some("\x1bOR".into()),
        "f4" => Some("\x1bOS".into()),
        "f5" => Some(tilde(15)),
        "f6" => Some(tilde(17)),
        "f7" => Some(tilde(18)),
        "f8" => Some(tilde(19)),
        "f9" => Some(tilde(20)),
        "f10" => Some(tilde(21)),
        "f11" => Some(tilde(23)),
        "f12" => Some(tilde(24)),
        _ => None,
    };
    if let Some(sequence) = named {
        return Some(sequence.into_bytes());
    }
    match key.key.as_str() {
        "enter" => return Some(escaped(b"\r")),
        "escape" => return Some(escaped(b"\x1b")),
        "tab" => return Some(escaped(b"\t")),
        "backspace" => return Some(escaped(if m.control { b"\x08" } else { b"\x7f" })),
        _ => {}
    }
    if m.control {
        let byte = match key.key.as_str() {
            "space" | "@" | "2" => 0,
            "[" => 0x1b,
            "\\" => 0x1c,
            "]" => 0x1d,
            "^" | "6" => 0x1e,
            "_" | "-" | "/" => 0x1f,
            other => match other.as_bytes() {
                [letter] if letter.is_ascii_alphabetic() => letter.to_ascii_lowercase() & 0x1f,
                _ => return None,
            },
        };
        return Some(escaped(&[byte]));
    }
    let typed = key
        .key_char
        .clone()
        .or_else(|| (key.key == "space").then(|| " ".to_string()))
        .or_else(|| (m.alt && key.key.chars().count() == 1).then(|| key.key.clone()))?;
    Some(escaped(typed.as_bytes()))
}

impl Render for TerminalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        div()
            .id("terminal")
            .key_context("Terminal")
            .track_focus(&self.focus)
            .size_full()
            .p(r(8.))
            .bg(named_color(
                NamedColor::Background as usize,
                cx.theme().is_dark(),
            ))
            .on_key_down(cx.listener(Self::key_down))
            .on_action(cx.listener(|this, _: &SendTab, _, cx| this.type_bytes(b"\t".to_vec(), cx)))
            .on_action(
                cx.listener(|this, _: &SendBackTab, _, cx| this.type_bytes(b"\x1b[Z".to_vec(), cx)),
            )
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::paste))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_scroll(cx.listener(Self::wheel))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        view.update(cx, |this, cx| this.frame(bounds, window, cx))
                    },
                    |_, frame, window, cx| {
                        for (bounds, color) in frame.fills {
                            window.paint_quad(fill(bounds, color));
                        }
                        for (at, line) in frame.text {
                            // A line that cannot be drawn is left out.
                            let _ = line.paint(at, frame.line, TextAlign::Left, None, window, cx);
                        }
                        if let Some((bounds, color)) = frame.hollow {
                            window.paint_quad(outline(bounds, color, BorderStyle::Solid));
                        }
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::encode;
    use gpui::Keystroke;

    fn sent(keys: &'static str, application: bool) -> Option<Vec<u8>> {
        let key = Keystroke::parse(keys).expect("a keystroke");
        encode(&key, application)
    }

    #[test]
    fn keys_become_what_a_shell_reads() {
        assert_eq!(sent("enter", false), Some(b"\r".to_vec()));
        assert_eq!(sent("ctrl-c", false), Some(vec![3]));
        assert_eq!(sent("ctrl-w", false), Some(vec![23]));
        assert_eq!(sent("alt-b", false), Some(b"\x1bb".to_vec()));
        assert_eq!(sent("up", false), Some(b"\x1b[A".to_vec()));
        assert_eq!(sent("up", true), Some(b"\x1bOA".to_vec()));
        assert_eq!(sent("ctrl-right", false), Some(b"\x1b[1;5C".to_vec()));
        assert_eq!(sent("delete", false), Some(b"\x1b[3~".to_vec()));
        assert_eq!(sent("backspace", false), Some(vec![0x7f]));
    }
}
