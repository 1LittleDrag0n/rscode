//! Decorations a color theme draws around the workbench: a wallpaper, a vignette, scanlines, film grain, framed and
//! labeled parts, square corners and a UI font. Port addition: upstream themes hold colors only. A theme names a JSON
//! file in its contribution (`contributes.themes[].decorations`), which VS Code ignores; a theme without one costs
//! nothing here. `workbench.themeDecorations.*` turns each of them off. `app/src/workbench/theme_decorations.rs` draws them.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use gpui::{Resource, Rgba};
use serde_json::Value;

use crate::theme::parse_hex;

#[cfg(test)]
mod tests;

/// The prefix of the settings.
pub const SETTINGS: &str = "workbench.themeDecorations";

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Decorations {
    /// Behind the parts, scaled to cover the window.
    pub wallpaper: Option<Arc<Path>>,
    /// Over the parts' fills at the same place, as a blurred pane shows it. Mostly transparent: text sits under it.
    pub pane_wallpaper: Option<Arc<Path>>,
    /// Over everything, stretched to the window, at `vignette_strength`.
    pub vignette: Option<Arc<Path>>,
    pub vignette_strength: f32,
    /// A tile behind the editor's text.
    pub grain: Option<Arc<Path>>,
    /// The last of every four rows, over everything.
    pub scanlines: Option<Rgba>,
    /// Lines 48px apart, over everything.
    pub grid: Option<Rgba>,
    /// The bar at the window's top edge, fading to its sides.
    pub beam: Option<Rgba>,
    /// The border of the part under the pointer. The parts are framed and spaced when it is there.
    pub pane_frame: Option<Rgba>,
    /// The label on a part's top border, by the part's name.
    pub pane_labels: HashMap<String, String>,
    pub pane_label_foreground: Option<Rgba>,
    pub pane_label_background: Option<Rgba>,
    pub square_corners: bool,
    /// The UI font: the first installed one of these families.
    pub ui_font: Vec<String>,
}

/// Reads the decorations file at `path`, a path relative to the extension's folder `root`. Images are relative to
/// `root` too. A path that leaves the extension's folder is left out.
pub fn read(root: &Path, path: &str) -> anyhow::Result<Decorations> {
    let file = inside(root, path).ok_or_else(|| anyhow::anyhow!("{path} is not a path in the extension"))?;
    let value: Value = serde_json::from_str(&crate::theme::strip_jsonc(&std::fs::read_to_string(file)?))?;
    let image = |key: &str| value[key].as_str().and_then(|path| inside(root, path)).map(Arc::from);
    let color = |key: &str| value[key].as_str().and_then(parse_hex);
    let strings = |value: &Value| value.as_array().into_iter().flatten().filter_map(|item| item.as_str().map(str::to_owned)).collect();
    Ok(Decorations {
        wallpaper: image("wallpaper"),
        pane_wallpaper: image("paneWallpaper"),
        vignette: image("vignette"),
        vignette_strength: 1.,
        grain: image("grain"),
        scanlines: color("scanlines"),
        grid: color("grid"),
        beam: color("beam"),
        pane_frame: color("paneFrame"),
        pane_labels: value["paneLabels"].as_object().into_iter().flatten().filter_map(|(part, label)| Some((part.clone(), label.as_str()?.to_owned()))).collect(),
        pane_label_foreground: color("paneLabelForeground"),
        pane_label_background: color("paneLabelBackground"),
        square_corners: value["squareCorners"] == true,
        ui_font: strings(&value["uiFont"]),
    })
}

fn inside(root: &Path, path: &str) -> Option<PathBuf> {
    let path = Path::new(path);
    path.components().all(|component| matches!(component, Component::Normal(_) | Component::CurDir)).then(|| root.join(path))
}

impl Decorations {
    /// What the settings leave of the theme's decorations; `setting` reads `workbench.themeDecorations.<name>`.
    pub fn with_settings(&self, setting: impl Fn(&str) -> Value) -> Option<Decorations> {
        let on = |name: &str| setting(name) != false;
        if !on("enabled") {
            return None;
        }
        let mut shown = self.clone();
        if !on("wallpaper") {
            (shown.wallpaper, shown.pane_wallpaper) = (None, None);
        }
        if !on("scanlines") {
            (shown.scanlines, shown.grid, shown.beam) = (None, None, None);
        }
        if !on("grain") {
            shown.grain = None;
        }
        if !on("paneFrames") {
            shown.pane_frame = None;
        }
        if !on("squareCorners") {
            shown.square_corners = false;
        }
        if !on("uiFont") {
            shown.ui_font.clear();
        }
        shown.vignette_strength = setting("vignette").as_f64().unwrap_or(1.).clamp(0., 1.) as f32;
        if shown.vignette_strength == 0. {
            shown.vignette = None;
        }
        Some(shown)
    }
}

/// `path` as GPUI's image loader takes it.
pub fn resource(path: &Arc<Path>) -> Resource {
    Resource::Path(path.clone())
}
