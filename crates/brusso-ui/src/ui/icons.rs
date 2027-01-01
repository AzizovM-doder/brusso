//! The icons compiled into the program: the component library's set, plus the
//! few others the window draws.

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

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

pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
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
