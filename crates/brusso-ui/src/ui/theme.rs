//! Bruno's light and dark themes.
//!
//! The colors, and the sizes used across the window, are taken from Bruno
//! (`packages/bruno-app`, MIT License, Copyright (c) 2022 Anoop M D, Anusree P S
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use brusso_run::config::{ThemeChoice, ZOOM};
use gpui::{rems, rgb, App, Hsla, Rems, Window, WindowAppearance};
use gpui_component::{Theme, ThemeMode};

/// Inter, Bruno's typeface, built into the program so that it does not depend
/// on what is installed. SIL Open Font License, see `assets/fonts/OFL.txt`.
const FONTS: [&[u8]; 5] = [
    include_bytes!("../../assets/fonts/Inter-Regular.otf"),
    include_bytes!("../../assets/fonts/Inter-Italic.otf"),
    include_bytes!("../../assets/fonts/Inter-Medium.otf"),
    include_bytes!("../../assets/fonts/Inter-SemiBold.otf"),
    include_bytes!("../../assets/fonts/Inter-Bold.otf"),
];
const FONT: &str = "Inter";

/// Makes the built-in fonts known to the text system. Call once, before
/// [`apply`].
pub fn load_fonts(cx: &mut App) {
    let fonts = FONTS.map(std::borrow::Cow::Borrowed).to_vec();
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        eprintln!("brusso: cannot load the built-in font: {error}");
    }
}

/// A length from Bruno's style sheets, given in CSS pixels. Bruno's root font
/// is 16 px, and so is ours, so the zoom setting scales everything together.
pub fn r(css: f32) -> Rems {
    rems(css / 16.)
}

/// Bruno's text size.
pub const TEXT: f32 = 13.;
/// The smaller size of tabs, buttons and the status bar.
pub const SMALL: f32 = 12.;
/// Method labels.
pub const TINY: f32 = 11.;

pub struct Colors {
    pub background: u32,
    /// Sidebar, title bar, status bar and table headings.
    pub sidebar: u32,
    /// A resting request tab.
    pub tab: u32,
    /// The line under the request tabs and around the open one.
    pub tab_line: u32,
    /// A line of the sidebar under the mouse.
    pub row_hover: u32,
    /// Behind the menu line under the mouse.
    pub menu_hover: u32,
    pub menu: u32,
    /// The title bar of a dialog.
    pub dialog_head: u32,
    pub indent: u32,
    /// Between the panes, around the URL and the menus.
    pub border: u32,
    pub table_border: u32,
    /// The open request's line of the sidebar, and its edges.
    pub row_selected: u32,
    pub row_selected_line: u32,
    /// Between the parts of the sidebar.
    pub sidebar_line: u32,
    /// Text that acts as a link, like "Bulk Edit".
    pub link: u32,
    pub input_border: u32,
    pub foreground: u32,
    /// Headings of tables.
    pub heading: u32,
    pub muted: u32,
    /// Tabs that are not open.
    pub faint: u32,
    /// Icons in the URL bar and the request tabs.
    pub icon: u32,
    pub accent: u32,
    pub accent_text: u32,
    pub on_accent: u32,
    /// An unsaved change.
    pub draft: u32,
    pub status_border: u32,
    pub status_text: u32,
}

const LIGHT: Colors = Colors {
    background: 0xffffff,
    sidebar: 0xf8f8f8,
    tab: 0xf6f6f6,
    tab_line: 0xefefef,
    row_hover: 0xeaeaea,
    menu_hover: 0xf6f6f6,
    menu: 0xffffff,
    dialog_head: 0xf1f1f1,
    indent: 0xe5e5e5,
    border: 0xe5e5e5,
    table_border: 0xefefef,
    row_selected: 0xeaeaea,
    row_selected_line: 0xcccccc,
    sidebar_line: 0xeaeaea,
    link: 0x346ab2,
    input_border: 0xcccccc,
    foreground: 0x343434,
    heading: 0x666666,
    muted: 0x838383,
    faint: 0x9b9b9b,
    icon: 0x9b9b9b,
    accent: 0xd37f17,
    accent_text: 0xc07a26,
    on_accent: 0xffffff,
    draft: 0xcc7b1b,
    status_border: 0xe9e9e9,
    status_text: 0x646464,
};

const DARK: Colors = Colors {
    background: 0x1a1a1a,
    sidebar: 0x1a1a1a,
    tab: 0x26292b,
    tab_line: 0x444444,
    row_hover: 0x222224,
    menu_hover: 0x26292b,
    menu: 0x222224,
    dialog_head: 0x1a1a1a,
    indent: 0x26292b,
    border: 0x333333,
    table_border: 0x2a2a2a,
    row_selected: 0x37373d,
    row_selected_line: 0x4a4a52,
    sidebar_line: 0x2a2a2a,
    link: 0x8bc2f9,
    input_border: 0x444444,
    foreground: 0xcccccc,
    heading: 0xcccccc,
    muted: 0xaaaaaa,
    faint: 0x999999,
    icon: 0x9f9f9f,
    accent: 0xe4ae49,
    accent_text: 0xe7b85f,
    on_accent: 0x000000,
    draft: 0xcc7b1b,
    status_border: 0x323233,
    status_text: 0xa9a9a9,
};

/// The color of `{{name}}`: Bruno's green when it has a value, red when not.
pub fn variable_color(known: bool, dark: bool) -> Hsla {
    match (known, dark) {
        (true, false) => hex(0x2e8a54),
        (true, true) => hex(0x0bd59e),
        (false, false) => hex(0xce4f3b),
        (false, true) => hex(0xda4e35),
    }
}

pub fn colors(dark: bool) -> &'static Colors {
    if dark {
        &DARK
    } else {
        &LIGHT
    }
}

/// A color of the palette.
pub fn hex(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// The colors of code, as Bruno's editor draws it.
fn syntax(dark: bool) -> serde_json::Value {
    let (keyword, string, number, variable, property, operator, comment) = if dark {
        (
            "#f38172", "#e6bf89", "#e496dd", "#e496dd", "#8bc2f9", "#aaaaaa", "#999999",
        )
    } else {
        (
            "#b94655", "#965d2c", "#b83d7e", "#b83d7e", "#346ab2", "#838383", "#9b9b9b",
        )
    };
    let color = |c: &str| serde_json::json!({ "color": c });
    serde_json::json!({
        "keyword": color(keyword),
        "boolean": color(keyword),
        "constant": color(keyword),
        "tag": color(keyword),
        "string": color(string),
        "string.escape": color(string),
        "string.regex": color(string),
        "string.special": color(string),
        "number": color(number),
        "variable": color(variable),
        "variable.special": color(variable),
        "property": color(property),
        "attribute": color(property),
        "function": color(property),
        "constructor": color(property),
        "operator": color(operator),
        "punctuation": color(operator),
        "punctuation.bracket": color(operator),
        "punctuation.delimiter": color(operator),
        "comment": color(comment),
        "comment.doc": color(comment),
    })
}

/// Switches the mode and lays Bruno's colors over the component theme.
/// Applies the chosen theme, asking the computer when it is "System". GPUI reads
/// that from the desktop portal on Linux, and from the system on macOS and
/// Windows.
pub fn follow(choice: ThemeChoice, zoom: u32, window: &mut Window, cx: &mut App) {
    let system_dark = matches!(
        window.appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    );
    apply(choice.is_dark(system_dark), zoom, cx);
    window.refresh();
}

pub fn apply(dark: bool, zoom: u32, cx: &mut App) {
    let mode = if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    // `change` reloads the built-in colors, so ours go on afterwards.
    Theme::change(mode, None, cx);
    let p = colors(dark);
    let c = hex;
    Theme::update(cx, |theme| {
        // One rem is 16 CSS pixels, as in Bruno.
        let scale = zoom.clamp(ZOOM.0, ZOOM.1) as f32 / 100.;
        theme.font_size = gpui::px(16. * scale);
        theme.focus_ring = false;
        theme.mono_font_size = gpui::px(TEXT * scale);
        theme.font_family = FONT.into();
        theme.radius = gpui::px(6.);
        theme.radius_lg = gpui::px(8.);
        theme.shadow = false;
        let mut highlight = (*theme.highlight_theme).clone();
        highlight.style.editor_background = Some(c(p.background));
        highlight.style.editor_active_line = Some(c(p.sidebar));
        if let Ok(colors) = serde_json::from_value(syntax(dark)) {
            highlight.style.syntax = colors;
        }
        theme.highlight_theme = std::sync::Arc::new(highlight);

        let t = &mut theme.colors;
        t.background = c(p.background);
        t.foreground = c(p.foreground);
        t.border = c(p.border);
        t.input = c(p.input_border);
        t.muted = c(p.sidebar);
        t.muted_foreground = c(p.muted);
        t.popover = c(p.menu);
        t.popover_foreground = c(p.foreground);
        t.accent = c(p.menu_hover);
        t.accent_foreground = c(p.foreground);
        t.secondary = c(p.sidebar);
        t.secondary_hover = c(p.menu_hover);
        t.secondary_active = c(p.row_hover);
        t.secondary_foreground = c(p.foreground);
        t.primary = c(p.accent);
        t.primary_hover = c(p.accent).opacity(0.9);
        t.primary_active = c(p.accent).opacity(0.8);
        t.primary_foreground = c(p.on_accent);
        t.button_primary = c(p.accent);
        t.button_primary_hover = c(p.accent).opacity(0.9);
        t.button_primary_active = c(p.accent).opacity(0.8);
        t.button_primary_foreground = c(p.on_accent);
        // Bruno marks a focused line with its border alone: grey when light,
        // the accent when dark.
        t.ring = if dark {
            c(p.accent).opacity(0.8)
        } else {
            c(0x8b8b8b)
        };
        t.caret = c(p.foreground);
        t.selection = c(p.accent).opacity(0.3);
        t.sidebar = c(p.sidebar);
        t.sidebar_foreground = c(p.foreground);
        t.sidebar_border = c(p.border);
        t.sidebar_accent = c(p.row_hover);
        t.tab_bar = c(p.background);
        t.tab = c(p.background);
        t.tab_active = c(p.background);
        t.tab_foreground = c(p.faint);
        t.tab_active_foreground = c(p.foreground);
        t.title_bar = c(p.sidebar);
        t.title_bar_border = c(p.sidebar);
        t.list_hover = c(p.row_hover);
        t.list_active = c(p.accent_text).opacity(0.1);
        t.overlay = gpui::black().opacity(0.5);
    });
}

/// The color of a method badge.
pub fn method_color(method: &str, dark: bool) -> Hsla {
    let color = match (method, dark) {
        ("GET", false) => 0x2e8a54,
        ("GET", true) => 0x73e89a,
        ("POST" | "PATCH", false) => 0x8d43b1,
        ("POST", true) => 0x79c8f6,
        ("PATCH" | "PUT" | "WS", true) => 0xf6ab79,
        ("PUT" | "WS", false) => 0xc67a10,
        ("DELETE", false) => 0xce4f3b,
        ("DELETE", true) => 0xe06552,
        ("OPTIONS", false) => 0x2e8a87,
        ("OPTIONS" | "gRPC", true) => 0x52e0c9,
        ("gRPC", false) => 0x3f48a6,
        ("GQL", false) => 0xb83d7e,
        ("GQL", true) => 0xe496dd,
        ("HEAD", false) => 0x3089a6,
        ("HEAD", true) => 0x7ddff2,
        (_, false) => 0x346ab2,
        (_, true) => 0x8bc2f9,
    };
    hex(color)
}

/// Color of a status code badge: green for success, red for the rest.
pub fn status_color(status: u16, dark: bool) -> Hsla {
    let color = match (status, dark) {
        (100..300, false) => 0x2e8a54,
        (100..300, true) => 0x73e89a,
        (_, false) => 0xce4f3b,
        (_, true) => 0xda462f,
    };
    hex(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_fonts_are_opentype_files() {
        for font in FONTS {
            assert_eq!(&font[..4], b"OTTO");
        }
    }

    #[test]
    fn syntax_colors_are_understood() {
        for dark in [false, true] {
            let colors: gpui_component::highlighter::SyntaxColors =
                serde_json::from_value(syntax(dark)).expect("syntax colors");
            assert!(colors.keyword.is_some() && colors.string.is_some());
        }
    }
}
