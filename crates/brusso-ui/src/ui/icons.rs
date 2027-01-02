//! The icons compiled into the program.
//!
//! The window is drawn with Tabler icons 1.119 (MIT), the set Bruno uses. Each
//! file in `assets/icons` is named after the component library's icon that it
//! stands in for, so the library's own controls change with it. A name with no
//! file of ours falls back to the library's set.

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};
use gpui_component::Icon;

gpui_kit_assets::icon_assets!(
    Extra,
    [
        ArrowRight,
        Box,
        ChevronsRight,
        CircleStop,
        Code,
        Columns2,
        Ellipsis,
        EllipsisVertical,
        House,
        Moon,
        PanelLeftClose,
        PanelLeftOpen,
        Play,
        Rows2,
        Save,
        Settings,
        Settings2,
        Sun,
    ]
);

macro_rules! tabler {
    ($($name:literal),* $(,)?) => {
        const TABLER: &[(&str, &[u8])] = &[
            $((
                concat!("icons/", $name, ".svg"),
                include_bytes!(concat!("../../assets/icons/", $name, ".svg")),
            )),*
        ];
    };
}

tabler![
    "binary-tree",
    "hexagons",
    "file-text",
    "brand-javascript",
    "app-window",
    "menu-2",
    "help",
    "sort-a-z",
    "keyboard",
    "dots-vertical",
    "checks",
    "lock",
    "git-branch",
    "files",
    "plug-connected",
    "api",
    "terminal-2",
    "square-x",
    "sidebar-open",
    "sidebar-closed",
    "server-2",
    "refresh",
    "palette",
    "notes",
    "network",
    "list",
    "layout-rows",
    "layout-columns",
    "home",
    "folders",
    "folder-off",
    "clock",
    "clear-all",
    "category",
    "bug",
    "bottombar-open",
    "bottombar-closed",
    "book",
    "alert-triangle",
    "alert-circle",
    "arrow-down",
    "arrow-left",
    "arrow-right",
    "arrow-up",
    "arrows-sort",
    "asterisk",
    "ban",
    "book-open",
    "bookmark",
    "box",
    "braces",
    "brand-graphql",
    "calendar",
    "caret-down",
    "case-sensitive",
    "certificate",
    "check",
    "chevron-down",
    "chevron-left",
    "chevron-right",
    "chevron-up",
    "chevrons-right",
    "chevrons-up-down",
    "circle-check",
    "circle-stop",
    "circle-x",
    "clipboard",
    "close",
    "code",
    "columns-2",
    "cookie",
    "copy",
    "database",
    "delete",
    "device-desktop",
    "dots",
    "download",
    "edit",
    "ellipsis-vertical",
    "ellipsis",
    "eraser",
    "external-link",
    "eye-off",
    "eye",
    "file-code",
    "file-plus",
    "file",
    "filter",
    "fold-down",
    "fold-up",
    "folder-open",
    "folder-plus",
    "folder",
    "git",
    "github",
    "grip",
    "history",
    "home-2",
    "house",
    "inbox",
    "info-circle",
    "info",
    "inspector",
    "key",
    "loader",
    "maximize",
    "mic",
    "minimize",
    "minus",
    "moon",
    "panel-bottom-open",
    "panel-bottom",
    "panel-left-close",
    "panel-left-open",
    "panel-left",
    "panel-right-close",
    "panel-right-open",
    "panel-right",
    "pencil",
    "play",
    "player-play",
    "plug",
    "plus",
    "refresh-cw",
    "regex",
    "replace",
    "rows-2",
    "run",
    "save",
    "search-sm",
    "search",
    "send",
    "send-thin",
    "server",
    "settings-2",
    "settings-gear",
    "settings",
    "share",
    "sort-ascending",
    "sort-descending",
    "square",
    "star",
    "sun",
    "terminal",
    "tool",
    "trash",
    "triangle-alert",
    "undo-2",
    "upload",
    "user",
    "variable",
    "whole-word",
    "window-close",
    "window-maximize",
    "window-minimize",
    "window-restore",
    "world",
    "x",
];

/// An icon by the name of its file in `assets/icons`.
pub fn icon(name: &str) -> Icon {
    Icon::empty().path(format!("icons/{name}.svg"))
}

pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = TABLER.iter().find(|(name, _)| *name == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        if path == "icons/logo.svg" {
            return Ok(Some(Cow::Borrowed(include_bytes!("../../assets/logo.svg"))));
        }
        match Extra.load(path)? {
            Some(found) => Ok(Some(found)),
            None => gpui_kit_assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut found = gpui_kit_assets::Assets.list(path)?;
        for extra in Extra.list(path)? {
            if !found.contains(&extra) {
                found.push(extra);
            }
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_icons_replace_the_library_ones() {
        let bytes = Icons.load("icons/chevron-down.svg").unwrap().unwrap();
        assert!(std::str::from_utf8(&bytes)
            .unwrap()
            .contains("stroke-width=\"1.5\""));
    }
}
