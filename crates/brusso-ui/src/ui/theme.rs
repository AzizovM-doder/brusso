//! Colors modelled on Bruno's light and dark themes.

use brusso_run::config::ZOOM;
use gpui::{rgb, App, Hsla};
use gpui_component::{Theme, ThemeMode};

struct Palette {
    background: u32,
    sidebar: u32,
    surface: u32,
    hover: u32,
    selected: u32,
    border: u32,
    foreground: u32,
    muted: u32,
    accent: u32,
    on_accent: u32,
}

const LIGHT: Palette = Palette {
    background: 0xffffff,
    sidebar: 0xf8f8f8,
    surface: 0xf3f3f3,
    hover: 0xededed,
    selected: 0xe4e4e4,
    border: 0xe2e2e2,
    foreground: 0x343434,
    muted: 0x777777,
    accent: 0xd08b30,
    on_accent: 0xffffff,
};

const DARK: Palette = Palette {
    background: 0x1e1e1e,
    sidebar: 0x252526,
    surface: 0x2d2d2e,
    hover: 0x333334,
    selected: 0x3d3d40,
    border: 0x3a3a3c,
    foreground: 0xcccccc,
    muted: 0x8f8f94,
    accent: 0xf0b150,
    on_accent: 0x1e1e1e,
};

/// Switches the mode and lays Bruno's colors over the component theme.
pub fn apply(dark: bool, zoom: u32, cx: &mut App) {
    let mode = if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    // `change` reloads the built-in colors, so ours go on afterwards.
    Theme::change(mode, None, cx);
    let p = if dark { &DARK } else { &LIGHT };
    let c = |hex: u32| -> Hsla { rgb(hex).into() };
    Theme::update(cx, |theme| {
        // Everything sized in rems follows the font size.
        let scale = zoom.clamp(ZOOM.0, ZOOM.1) as f32 / 100.;
        theme.font_size = gpui::px(13. * scale);
        theme.mono_font_size = gpui::px(12.5 * scale);
        theme.radius = gpui::px(4.);
        theme.radius_lg = gpui::px(6.);
        theme.shadow = false;
        let mut highlight = (*theme.highlight_theme).clone();
        highlight.style.editor_background = Some(c(p.background));
        highlight.style.editor_active_line = Some(c(p.sidebar));
        theme.highlight_theme = std::sync::Arc::new(highlight);

        let t = &mut theme.colors;
        t.background = c(p.background);
        t.foreground = c(p.foreground);
        t.border = c(p.border);
        t.input = c(p.border);
        t.muted = c(p.surface);
        t.muted_foreground = c(p.muted);
        t.popover = c(p.background);
        t.popover_foreground = c(p.foreground);
        t.accent = c(p.hover);
        t.accent_foreground = c(p.foreground);
        t.secondary = c(p.surface);
        t.secondary_hover = c(p.hover);
        t.secondary_active = c(p.selected);
        t.secondary_foreground = c(p.foreground);
        t.primary = c(p.accent);
        t.primary_hover = c(p.accent).opacity(0.9);
        t.primary_active = c(p.accent).opacity(0.8);
        t.primary_foreground = c(p.on_accent);
        t.button_primary = c(p.accent);
        t.button_primary_hover = c(p.accent).opacity(0.9);
        t.button_primary_active = c(p.accent).opacity(0.8);
        t.button_primary_foreground = c(p.on_accent);
        t.ring = c(p.accent);
        t.caret = c(p.foreground);
        t.selection = c(p.accent).opacity(0.3);
        t.sidebar = c(p.sidebar);
        t.sidebar_foreground = c(p.foreground);
        t.sidebar_border = c(p.border);
        t.sidebar_accent = c(p.selected);
        t.tab_bar = c(p.background);
        t.tab = c(p.background);
        t.tab_active = c(p.background);
        t.tab_foreground = c(p.muted);
        t.tab_active_foreground = c(p.foreground);
        t.list_hover = c(p.hover);
        t.list_active = c(p.selected);
    });
}

/// The color of a method badge.
pub fn method_color(method: &str, dark: bool) -> Hsla {
    let hex = match (method, dark) {
        ("GET", false) => 0x059669,
        ("GET", true) => 0x34d399,
        ("POST", false) => 0x8e44ad,
        ("POST", true) => 0xc084fc,
        ("PUT", false) => 0xc0720c,
        ("PUT", true) => 0xfbbf24,
        ("DELETE", false) => 0xb91c1c,
        ("DELETE", true) => 0xf87171,
        ("PATCH", false) => 0x0f766e,
        ("PATCH", true) => 0x2dd4bf,
        (_, false) => 0x2563eb,
        (_, true) => 0x60a5fa,
    };
    rgb(hex).into()
}

/// Color of a status code badge.
pub fn status_color(status: u16, dark: bool) -> Hsla {
    let method = match status {
        200..300 => "GET",
        300..400 => "OTHER",
        400..500 => "PUT",
        _ => "DELETE",
    };
    method_color(method, dark)
}
