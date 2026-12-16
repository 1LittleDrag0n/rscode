//! The sash between the terminals and the tabs list (terminalTabbedView.ts `_splitView`): dragging it sizes the list, a
//! double click fits the list to its labels or collapses it to icons, and each panel orientation stores its own width.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{AnyElement, Context, CursorStyle, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Task, Window, canvas, div, prelude::*, px};

use super::TERMINAL_VIEW_ID;
use crate::workbench::Workbench;
use crate::workbench::action_widget::text_width;
use crate::workbench::layout::Part;
use crate::workbench::part_view::redraw_after_frame;

/// terminalTabsList.ts `TerminalTabsListSizes`.
pub(super) const NARROW_VIEW_WIDTH: f32 = 46.;
const WIDE_VIEW_MINIMUM_WIDTH: f32 = 80.;
const DEFAULT_WIDTH: f32 = 120.;
const MIDPOINT_VIEW_WIDTH: f32 = (NARROW_VIEW_WIDTH + WIDE_VIEW_MINIMUM_WIDTH) / 2.;
const ACTIONBAR_MINIMUM_WIDTH: f32 = 105.;
const MAXIMUM_WIDTH: f32 = 500.;
/// terminalTabbedView.ts `_setupSplitView`: the terminals' `minimumSize`.
const TERMINALS_MINIMUM_WIDTH: f32 = 120.;
/// terminalTabbedView.ts `_getAdditionalWidth`: the padding and the icon, then `WidthConstants`.
const LABEL_ADDITIONAL_WIDTH: f32 = 40.;
const STATUS_ICON_WIDTH: f32 = 30.;
const SPLIT_ANNOTATION_WIDTH: f32 = 30.;
/// terminalStorageKeys.ts `TabsListWidthHorizontal` and `TabsListWidthVertical`.
pub(super) const WIDTH_HORIZONTAL_KEY: &str = "tabs-list-width-horizontal";
pub(super) const WIDTH_VERTICAL_KEY: &str = "tabs-list-width-vertical";

#[derive(Default)]
pub(super) struct TabsSash {
    hovered: bool,
    hover: Option<Task<()>>,
    drag: Option<Drag>,
    /// The painted width of the terminals and the list together, 0 before the first paint.
    body_width: Rc<Cell<f32>>,
}

struct Drag {
    /// Where the pointer pressed the sash, and the list's width there.
    from: f32,
    start: f32,
    width: f32,
}

/// The widest the list gets beside the terminals' minimum width.
fn maximum_width(body_width: f32) -> f32 {
    if body_width == 0. { MAXIMUM_WIDTH } else { (body_width - TERMINALS_MINIMUM_WIDTH).clamp(NARROW_VIEW_WIDTH, MAXIMUM_WIDTH) }
}

/// `_updateListWidth`: the list shows icons only or is wide enough for text, never between.
fn snapped_width(width: f32) -> f32 {
    if width < MIDPOINT_VIEW_WIDTH {
        NARROW_VIEW_WIDTH
    } else {
        width.max(WIDE_VIEW_MINIMUM_WIDTH)
    }
}

/// `_updateHasText`.
pub(super) fn has_text(width: f32) -> bool {
    width > MIDPOINT_VIEW_WIDTH
}

/// terminalTabsList.ts `layout`: the rows have room for their inline actions.
pub(super) fn has_action_bar(width: f32) -> bool {
    width > ACTIONBAR_MINIMUM_WIDTH
}

impl Workbench {
    /// terminalGroup.ts `_panelOrientation`: vertical beside the editors, in a side panel or a side bar.
    fn terminal_is_vertical(&self) -> bool {
        self.container_location(TERMINAL_VIEW_ID) != Part::Panel || !self.arrangement().panel.is_horizontal()
    }

    /// `_getLastListWidth`, or the width a drag gives the list.
    fn terminal_tabs_wanted_width(&self) -> f32 {
        if let Some(drag) = &self.terminal_view.tabs_sash.drag {
            return drag.width;
        }
        let (key, default) = if self.terminal_is_vertical() { (WIDTH_VERTICAL_KEY, NARROW_VIEW_WIDTH) } else { (WIDTH_HORIZONTAL_KEY, DEFAULT_WIDTH) };
        let stored = self.profile_storage.lock().unwrap().get(key).and_then(|width| width.parse::<f32>().ok());
        stored.filter(|width| *width >= 1.).map_or(default, f32::trunc)
    }

    /// The tabs list's width, within its limits and the view.
    pub(super) fn terminal_tabs_width(&self) -> f32 {
        self.terminal_tabs_wanted_width().clamp(NARROW_VIEW_WIDTH, maximum_width(self.terminal_view.tabs_sash.body_width.get()))
    }

    fn store_terminal_tabs_width(&self, width: f32) {
        let key = if self.terminal_is_vertical() { WIDTH_VERTICAL_KEY } else { WIDTH_HORIZONTAL_KEY };
        self.profile_storage.lock().unwrap().set(key, width.to_string());
    }

    /// Records the view's width, and draws again when the list `shown` wide no longer fits in it.
    pub(super) fn terminal_body_tracker(&self, shown: f32) -> impl IntoElement + use<> {
        let body_width = self.terminal_view.tabs_sash.body_width.clone();
        let wanted = self.terminal_tabs_wanted_width();
        canvas(
            move |bounds, window, cx| {
                let width = f32::from(bounds.size.width);
                body_width.set(width);
                if wanted.clamp(NARROW_VIEW_WIDTH, maximum_width(width)) != shown {
                    redraw_after_frame(window, cx);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }

    /// The sash over the list's inner edge.
    pub(super) fn terminal_tabs_sash(&self, at_left: bool, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let sash = &self.terminal_view.tabs_sash;
        let (size, hover_size) = (self.sash_size(), self.sash_hover_size());
        let highlight = div().absolute().top_0().bottom_0().left(px((size - hover_size) / 2.)).w(px(hover_size));
        let (narrowest, widest) = (width <= NARROW_VIEW_WIDTH, width >= maximum_width(sash.body_width.get()));
        let ends = if at_left { (narrowest, widest) } else { (widest, narrowest) };
        let cursor = match ends {
            (true, false) => CursorStyle::ResizeRight,
            (false, true) => CursorStyle::ResizeLeft,
            _ => CursorStyle::ResizeColumn,
        };
        div()
            .id("terminal-tabs-sash")
            .debug_selector(|| "terminal-tabs-sash".into())
            .absolute()
            .top_0()
            .bottom_0()
            .map(|sash| if at_left { sash.left(px(width - size / 2.)) } else { sash.right(px(width - size / 2.)) })
            .w(px(size))
            .children(self.sash_highlight("terminal-tabs-sash", sash.hovered || sash.drag.is_some(), highlight))
            .cursor(cursor)
            .on_hover(cx.listener(|workbench, hovered: &bool, window, cx| {
                let delay = workbench.sash_hover_delay();
                let sash = &mut workbench.terminal_view.tabs_sash;
                sash.hovered = false;
                sash.hover = hovered.then(|| {
                    cx.spawn_in(window, async move |workbench, cx| {
                        cx.background_executor().timer(delay).await;
                        let _ = workbench.update(cx, |workbench, cx| {
                            workbench.terminal_view.tabs_sash.hovered = true;
                            cx.notify();
                        });
                    })
                });
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|workbench, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if event.click_count == 2 {
                        workbench.reset_terminal_tabs_width(window);
                    } else {
                        let width = workbench.terminal_tabs_width();
                        workbench.terminal_view.tabs_sash.drag = Some(Drag { from: f32::from(event.position.x), start: width, width });
                    }
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    /// `_handleOnDidSashReset`: the width that shows every label, or icons only when the list has it already.
    fn reset_terminal_tabs_width(&self, window: &Window) {
        let view = &self.terminal_view;
        let mut ideal = WIDE_VIEW_MINIMUM_WIDTH;
        for group in &view.groups {
            let split = if group.instances.len() > 1 { SPLIT_ANNOTATION_WIDTH } else { 0. };
            for instance in group.instances.iter().filter_map(|&id| view.instance(id)) {
                let label = format!("{}{}", instance.title(), self.terminal_description(instance));
                let status = if instance.statuses.is_empty() { 0. } else { STATUS_ICON_WIDTH };
                ideal = ideal.max(text_width(&label, 13., FontWeight::NORMAL, window) + LABEL_ADDITIONAL_WIDTH + split + status);
            }
        }
        let ideal = ideal.ceil();
        self.store_terminal_tabs_width(if self.terminal_tabs_width() == ideal { NARROW_VIEW_WIDTH } else { ideal });
    }

    /// While the sash is dragged, its moves and release anywhere in the window.
    pub(super) fn terminal_tabs_sash_drag(&self, at_left: bool, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        self.terminal_view.tabs_sash.drag.as_ref()?;
        let workbench = cx.entity();
        Some(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    // Only the part that holds the terminal draws the moves.
                    let part = window.current_view();
                    let moved = workbench.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, _, _, cx| {
                        moved.update(cx, |workbench, cx| {
                            let sash = &mut workbench.terminal_view.tabs_sash;
                            let maximum = maximum_width(sash.body_width.get());
                            let Some(drag) = &mut sash.drag else { return };
                            let delta = f32::from(event.position.x) - drag.from;
                            let width = (drag.start + if at_left { delta } else { -delta }).round();
                            drag.width = snapped_width(width).min(maximum);
                            gpui::App::notify(cx, part);
                        });
                    });
                    let released = workbench.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                        released.update(cx, |workbench, cx| {
                            let Some(drag) = workbench.terminal_view.tabs_sash.drag.take() else { return };
                            if drag.width != drag.start {
                                workbench.store_terminal_tabs_width(drag.width);
                            }
                            cx.notify();
                        });
                    });
                },
            )
            .absolute()
            .size_0(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_narrow_or_wide_enough_for_text() {
        assert_eq!([46., 62., 63., 79., 80., 213.].map(snapped_width), [46., 46., 80., 80., 80., 213.]);
        assert_eq!([46., 80.].map(has_text), [false, true]);
        assert_eq!([105., 106.].map(has_action_bar), [false, true]);
    }

    #[test]
    fn the_list_leaves_the_terminals_their_minimum_width() {
        assert_eq!([0., 100., 300., 900.].map(maximum_width), [500., 46., 180., 500.]);
    }
}
