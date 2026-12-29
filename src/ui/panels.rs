use super::*;

const FOLDED: f32 = 72.;
const LIBRARY_MIN: f32 = 224.;
const RIGHT_MIN: f32 = 238.;
const CONTENT_MIN: f32 = 420.;
const DEFAULT_SIDE: f32 = 375.;
const AUTO_MIN: f32 = 280.;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Edge {
    Library,
    Player,
}

#[derive(Clone, Copy)]
pub(crate) struct PanelDrag {
    edge: Edge,
    start: Pixels,
    initial: f32,
    limit: f32,
}

impl Spot {
    pub(super) fn panel_widths(&self, width: f32) -> (f32, f32, f32) {
        let prefs = &self.player.prefs.settings;
        let right = self.devices_open()
            || self.queue
            || self.column_preview().is_some()
            || self.now_track.is_some() && !self.large;
        let room = width - if right { 32. } else { 24. };
        // Share the pressure of a narrow window between both side panes.
        // Automatic folding must never overwrite a size set by dragging.
        let auto = ((room - CONTENT_MIN) / 2.)
            .floor()
            .clamp(AUTO_MIN, DEFAULT_SIDE);
        let preferred = if right { auto } else { DEFAULT_SIDE };
        let panel = if right {
            prefs.player_width.map_or(auto, f32::from).clamp(
                RIGHT_MIN,
                (room - FOLDED - CONTENT_MIN).clamp(RIGHT_MIN, 560.),
            )
        } else {
            0.
        };
        let left_limit = room - panel - CONTENT_MIN;
        let min = if prefs.library_width.is_some() || self.previous_column().is_some() {
            LIBRARY_MIN
        } else {
            AUTO_MIN
        };
        let side = if prefs.folded || left_limit < min {
            FOLDED
        } else {
            prefs
                .library_width
                .map(f32::from)
                .unwrap_or(preferred)
                .clamp(LIBRARY_MIN, left_limit.min(600.))
        };
        (side, room - side - panel, panel)
    }

    pub(super) fn divider(
        &self,
        edge: Edge,
        left: f32,
        initial: f32,
        middle: f32,
        cx: &Cx,
    ) -> Stateful<Div> {
        let id = match edge {
            Edge::Library => "library-divider",
            Edge::Player => "player-divider",
        };
        let dragging = self.panel_drag.is_some_and(|d| d.edge == edge);
        row()
            .id(id)
            .debug_selector(move || id.into())
            .absolute()
            .top_0()
            .left(px(left))
            .w(px(8.))
            .h_full()
            .group(id)
            .cursor(CursorStyle::ResizeLeftRight)
            .justify_center()
            .child(
                div()
                    .w(px(1.))
                    .h_full()
                    .bg(rgb(SUB))
                    .opacity(if dragging { 1. } else { 0. })
                    .group_hover(id, |s| s.opacity(1.)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if e.click_count == 2 {
                        let settings = &mut s.player.prefs.settings;
                        match edge {
                            Edge::Library => {
                                settings.library_width = None;
                                settings.folded = false;
                            }
                            Edge::Player => settings.player_width = None,
                        }
                        s.panel_drag = None;
                        s.save();
                    } else {
                        s.panel_drag = Some(PanelDrag {
                            edge,
                            start: e.position.x,
                            initial,
                            limit: initial + middle - CONTENT_MIN,
                        });
                    }
                    cx.notify();
                }),
            )
    }

    // Keep pointer capture when crossing a cover, menu, or another occluding panel.
    pub(super) fn resize_overlay(&self, cx: &Cx) -> Div {
        div()
            .absolute()
            .inset_0()
            .occlude()
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                if e.dragging() {
                    s.drag_panel(e.position.x);
                } else {
                    s.panel_drag = None;
                    s.save();
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, e: &MouseUpEvent, _, cx| {
                    s.drag_panel(e.position.x);
                    s.panel_drag = None;
                    s.save();
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
    }

    fn drag_panel(&mut self, x: Pixels) {
        let Some(drag) = self.panel_drag else { return };
        let delta = f32::from(x - drag.start);
        let prefs = &mut self.player.prefs.settings;
        match drag.edge {
            Edge::Library if drag.limit >= LIBRARY_MIN => {
                let size = drag.initial + delta;
                prefs.folded = size < 152.;
                if !prefs.folded {
                    prefs.library_width =
                        Some(size.clamp(LIBRARY_MIN, drag.limit.min(600.)).round() as u16);
                }
            }
            Edge::Library => (),
            Edge::Player => {
                prefs.player_width = Some(
                    (drag.initial - delta)
                        .clamp(RIGHT_MIN, drag.limit.clamp(RIGHT_MIN, 560.))
                        .round() as u16,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Player, Spot};
    use gpui::{Modifiers, MouseButton, TestAppContext, px, size};

    #[gpui::test]
    fn dividers_resize_fold_and_restore_without_touching_playback(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1440.), px(840.)));
        cx.run_until_parked();
        for (selector, dx) in [
            ("library-divider", 60.),
            ("player-divider", -60.),
            ("library-divider", -300.),
            ("library-divider", 260.),
        ] {
            let start = cx.debug_bounds(selector).unwrap().center();
            let mut end = start;
            end.x += px(dx);
            cx.simulate_mouse_move(start, None, Modifiers::default());
            cx.run_until_parked();
            cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
            spot.read_with(cx, |s, _| {
                assert!(s.panel_drag.is_some(), "not started {selector} {start:?}")
            });
            cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
            spot.read_with(cx, |s, _| {
                assert!(
                    s.panel_drag.is_some(),
                    "lost while moving {selector} {end:?}"
                )
            });
            cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
            cx.run_until_parked();
            let center = cx.debug_bounds(selector).unwrap().center();
            if dx == -300. {
                assert_eq!(center.x, px(84.));
            } else {
                assert!(
                    (center.x - end.x).abs() <= px(1.),
                    "{selector} start {start:?}, expected {end:?}, got {center:?}"
                );
            }
        }
        let selected = spot.read_with(cx, |s, _| s.panel_widths(1440.));
        cx.simulate_resize(size(px(760.), px(620.)));
        cx.run_until_parked();
        spot.read_with(cx, |s, _| {
            assert_eq!(s.panel_widths(760.).0, 72.);
            assert!(s.panel_widths(760.).1 >= 418.);
            assert_eq!(s.panel_widths(1440.), selected);
            assert!(s.player.playing && s.panel_drag.is_none());
        });
    }
}
