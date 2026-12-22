//! Draws the active color theme's decorations (`app/src/theme_decorations.rs`): the wallpaper under the parts, the
//! frame, label and wallpaper of each part, the grain behind the editor's text and the overlay above everything.
//! Port addition.

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, AnyView, App, AppContext, Bounds, Context, Corners, DispatchPhase, Div, Entity, ImgResourceLoader, IntoElement, MouseMoveEvent, ParentElement, Pixels, Render, RenderImage, Rgba, SharedString,
    StyleRefinement, Styled, Window, canvas, deferred, div, fill, linear_color_stop, linear_gradient, point, prelude::FluentBuilder, px, size,
};

use super::Workbench;
use super::layout::Part;
use super::part_view::{CachedPart, PartView};
use crate::theme_decorations::{Decorations, SETTINGS, resource};

/// What a framed part's gap adds to each floating card margin it already has.
const GAP: f32 = 6.;
/// The height a framed part keeps above its card for the half of the label that stands over the border.
pub(super) const LABEL_SPACE: f32 = 12.;
const LABEL_HEIGHT: f32 = 14.;
const LABEL_FONT_SIZE: f32 = 12.;
/// Above every deferred element of the workbench.
const OVERLAY_PRIORITY: usize = 100;

/// The overlay above everything as its own cached view: a frame that changes a part does not build it again.
pub(super) struct DecorationOverlay {
    decorations: Rc<Decorations>,
}

impl Render for DecorationOverlay {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let decorations = self.decorations.clone();
        let lines = canvas(|_, _, _| (), move |bounds, _, window, _| paint_lines(&decorations, bounds, window)).size_full();
        let vignette = self.decorations.vignette.clone().map(|path| div().absolute().inset_0().opacity(self.decorations.vignette_strength).child(image(path, |bounds, _, _| bounds)));
        div().relative().size_full().children(vignette).child(lines)
    }
}

fn load(path: &Arc<Path>, window: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
    window.use_asset::<ImgResourceLoader>(&resource(path), cx)?.ok()
}

/// The image at `path` over the element, `place` giving its bounds from the element's, the window and its size.
fn image(path: Arc<Path>, place: impl FnOnce(Bounds<Pixels>, &RenderImage, &Window) -> Bounds<Pixels> + 'static) -> impl IntoElement {
    canvas(
        move |_, window, cx| load(&path, window, cx),
        move |bounds, image, window, _| {
            if let Some(image) = image {
                let image_bounds = place(bounds, &image, window);
                let _ = window.paint_image(bounds, image_bounds, Corners::default(), image, 0, false);
            }
        },
    )
    .size_full()
}

/// `background-size: cover` and `background-position: center` in the window.
fn cover(_: Bounds<Pixels>, image: &RenderImage, window: &Window) -> Bounds<Pixels> {
    let viewport = window.viewport_size();
    let image = image.size(0);
    let (width, height) = (i32::from(image.width) as f32, i32::from(image.height) as f32);
    let scale = (f32::from(viewport.width) / width).max(f32::from(viewport.height) / height);
    let size = size(px(width * scale), px(height * scale));
    Bounds { origin: point((viewport.width - size.width) / 2., (viewport.height - size.height) / 2.), size }
}

fn paint_lines(decorations: &Decorations, bounds: Bounds<Pixels>, window: &mut Window) {
    let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let mut quad = |x: f32, y: f32, w: f32, h: f32, color: gpui::Background| window.paint_quad(fill(Bounds { origin: bounds.origin + point(px(x), px(y)), size: size(px(w), px(h)) }, color));
    if let Some(color) = decorations.scanlines {
        for row in 0..(height / 4.) as usize {
            quad(0., row as f32 * 4. + 3., width, 1., color.into());
        }
    }
    if let Some(color) = decorations.grid {
        for row in 0..(height / 48.).ceil() as usize {
            quad(0., row as f32 * 48., width, 1., color.into());
        }
        for column in 0..(width / 48.).ceil() as usize {
            quad(column as f32 * 48., 0., 1., height, color.into());
        }
    }
    if let Some(color) = decorations.beam {
        let half = (width / 2.).ceil();
        let clear = Rgba { a: 0., ..color };
        for (x, from, to) in [(0., clear, color), (half, color, clear)] {
            quad(x, 0., half, 4., linear_gradient(90., linear_color_stop(from, 0.), linear_color_stop(to, 1.)));
        }
    }
}

fn part_name(part: CachedPart) -> &'static str {
    match part {
        CachedPart::TitleBar => "titleBar",
        CachedPart::StatusBar => "statusBar",
        CachedPart::Grid(Part::ActivityBar) => "activityBar",
        CachedPart::Grid(Part::SideBar) => "sideBar",
        CachedPart::Grid(Part::Editor) => "editor",
        CachedPart::Grid(Part::Panel) => "panel",
        CachedPart::Grid(Part::AuxiliaryBar) => "auxiliaryBar",
    }
}

/// `content`, a part's own drawing, in its frame: the label's space above, the wallpaper over its fill, the border
/// while the pointer is over the part, and the label on the top border.
pub(super) fn framed(part: CachedPart, content: Div, decorations: &Decorations, hovered: bool, cx: &mut Context<PartView>) -> Div {
    if part == CachedPart::StatusBar {
        return content;
    }
    let framed = decorations.pane_frame.is_some();
    let top = if framed { LABEL_SPACE } else { 0. };
    let layer = || div().absolute().top(px(top)).left_0().right_0().bottom_0();
    let view = cx.entity();
    let pointer = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    let over = bounds.contains(&event.position);
                    view.update(cx, |view, cx| view.set_hovered(over, cx));
                }
            });
        },
    )
    .size_full();
    let label = decorations.pane_labels.get(part_name(part)).map(|label| {
        div()
            .absolute()
            .top(px(top - LABEL_HEIGHT / 2.))
            .left(px(8.))
            .h(px(LABEL_HEIGHT))
            .px(px(4.))
            .text_size(px(LABEL_FONT_SIZE))
            .line_height(px(LABEL_HEIGHT))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .whitespace_nowrap()
            .when_some(decorations.pane_label_foreground, |label, color| label.text_color(color))
            .when_some(decorations.pane_label_background, |label, color| label.bg(color))
            .child(SharedString::from(label.clone()))
    });
    div()
        .relative()
        .size_full()
        .flex()
        .pt(px(top))
        .child(content)
        .children(decorations.pane_wallpaper.clone().map(|path| layer().overflow_hidden().child(image(path, cover))))
        .when_some(decorations.pane_frame, |frame, color| {
            frame.child(layer().when(hovered || part == CachedPart::TitleBar, |border| border.border_1().border_color(if hovered { color } else { Rgba { a: 0.7, ..color } })).child(pointer)).children(label)
        })
}

impl Workbench {
    /// The decorations of the theme under the settings, after either changed.
    pub(super) fn update_decorations(&mut self) {
        let theme = self.theme.decorations.clone();
        let shown = theme.and_then(|theme| theme.with_settings(|name| self.setting(&format!("{SETTINGS}.{name}"))));
        if shown.as_ref() != self.theme_decorations.as_deref() {
            self.theme_decorations = shown.map(Rc::new);
            self.decoration_overlay = None;
            self.decorations_applied = false;
        }
    }

    /// Hands the window the square corners and the text system the UI font; the font only when the decorations changed.
    pub(super) fn apply_decorations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.set_square_corners(self.theme_decorations.as_ref().is_some_and(|decorations| decorations.square_corners));
        if std::mem::replace(&mut self.decorations_applied, true) {
            return;
        }
        let families = self.theme_decorations.as_ref().map(|decorations| decorations.ui_font.clone()).unwrap_or_default();
        let installed = if families.is_empty() { Vec::new() } else { cx.text_system().all_font_names() };
        let family = families.into_iter().find(|family| installed.contains(family));
        cx.text_system().set_system_ui_font(family.map(SharedString::from));
    }

    /// Whether the parts are framed: their cards stand further apart.
    pub(super) fn frames_parts(&self) -> bool {
        self.theme_decorations.as_ref().is_some_and(|decorations| decorations.pane_frame.is_some())
    }

    /// What a framed part's gap adds to a floating card margin.
    pub(super) fn frame_gap(&self) -> f32 {
        if self.frames_parts() { GAP } else { 0. }
    }

    /// The label's space above a framed part.
    pub(super) fn label_space(&self) -> f32 {
        if self.frames_parts() { LABEL_SPACE } else { 0. }
    }

    /// The wallpaper under the parts.
    pub(super) fn wallpaper(&self) -> Option<AnyElement> {
        let path = self.theme_decorations.as_ref()?.wallpaper.clone()?;
        Some(div().absolute().inset_0().child(image(path, cover)).into_any_element())
    }

    /// The grain behind the editor's text, in tiles.
    pub(super) fn grain(&self) -> Option<AnyElement> {
        let path = self.theme_decorations.as_ref()?.grain.clone()?;
        let tiles = canvas(
            move |_, window, cx| load(&path, window, cx),
            |bounds, image, window, _| {
                let Some(image) = image else { return };
                let tile = image.size(0).map(|side| px(i32::from(side) as f32));
                for row in 0..(bounds.size.height / tile.height).ceil() as usize {
                    for column in 0..(bounds.size.width / tile.width).ceil() as usize {
                        let origin = bounds.origin + point(tile.width * column as f32, tile.height * row as f32);
                        let _ = window.paint_image(bounds, Bounds { origin, size: tile }, Corners::default(), image.clone(), 0, false);
                    }
                }
            },
        );
        Some(div().absolute().inset_0().child(tiles.size_full()).into_any_element())
    }

    /// The vignette, scanlines and grid above everything. It takes no pointer events.
    pub(super) fn decoration_overlay(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let decorations = self.theme_decorations.clone()?;
        if decorations.vignette.is_none() && decorations.scanlines.is_none() && decorations.grid.is_none() && decorations.beam.is_none() {
            return None;
        }
        let view: Entity<DecorationOverlay> = self.decoration_overlay.get_or_insert_with(|| cx.new(|_| DecorationOverlay { decorations })).clone();
        let view = AnyView::from(view).cached(StyleRefinement::default().size_full());
        Some(deferred(div().absolute().inset_0().child(view)).with_priority(OVERLAY_PRIORITY).into_any_element())
    }
}
