//! A clipped, virtualized horizontal row. The same geometry drives wheel input,
//! arrow destinations, prefetch and the range of cards that need painting.
use super::*;
use discover::Grid;
use scroll::Strip;

pub(super) struct CardStrip<'a> {
    motion: &'a Strip,
    grid: &'a Grid,
    row: usize,
    x: f32,
    moving: bool,
    width: f32,
    limit: f32,
    target: f32,
}

impl<'a> CardStrip<'a> {
    pub fn new(motion: &'a Strip, grid: &'a Grid, row: usize, total: usize) -> Self {
        let width = grid.columns as f32 * grid.stride;
        let extent = total as f32 * grid.stride;
        let mut m = motion.borrow_mut();
        m.constrain(extent, width);
        let moving = m.step(std::time::Instant::now());
        Self {
            motion,
            grid,
            row,
            x: m.y,
            moving,
            width,
            limit: (extent - width).max(0.),
            target: m.target(),
        }
    }

    pub fn near_end(&self) -> bool {
        self.limit == 0. || (self.target > 0. && self.limit - self.target <= self.grid.stride * 2.)
    }

    pub fn controls(&self, mut head: Div, cx: &Cx) -> Div {
        for forward in [false, true] {
            if (forward && self.x >= self.limit) || (!forward && self.x <= 0.) {
                continue;
            }
            let name = if forward { "right" } else { "left" };
            let row_id = self.row;
            let motion = self.motion.clone();
            let step = self.width - self.grid.stride;
            let stride = self.grid.stride;
            head = head.child(
                row()
                    .id((name, row_id))
                    .debug_selector(move || format!("shelf-{name}-{row_id}"))
                    .size(px(30.))
                    .flex_none()
                    .rounded_full()
                    .justify_center()
                    .bg(rgb(LINE))
                    .hover(|e| e.bg(rgb(0x484848)))
                    .cursor_pointer()
                    .child(icon(name, 17., INK))
                    .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                        let mut m = motion.borrow_mut();
                        let to = m.target() + if forward { step } else { -step };
                        m.slide_to((to / stride).round() * stride);
                        if s.player.prefs.settings.instant_scroll {
                            m.finish();
                        }
                        cx.stop_propagation();
                        cx.notify();
                    })),
            );
        }
        head
    }

    pub fn cards(&self, s: &Spot, indices: &[Id], top: f32, cx: &Cx) -> Div {
        let g = self.grid;
        let row_id = self.row;
        let mut viewport = div()
            .absolute()
            .left(px(12.))
            .top(px(top))
            .w(px(self.width))
            .h(px(g.height - 36.))
            .overflow_hidden()
            .debug_selector(move || format!("strip-{row_id}"));
        for pos in scroll::visible(-self.x, self.width, g.stride, indices.len()) {
            viewport = viewport.child(
                s.shelf_card(g, row_id, pos, indices[pos], cx)
                    .absolute()
                    .top_0()
                    .left(px(pos as f32 * g.stride - self.x)),
            );
        }
        viewport
    }

    // Register before the window's history swipe. Ordinary vertical wheels
    // continue through to the page, including over a partially visible card.
    pub fn gestures(&self, cx: &Cx) -> impl IntoElement + use<> {
        let motion = self.motion.clone();
        let moving = self.moving;
        let wheel = cx.listener(move |s, e: &ScrollWheelEvent, _, cx| {
            let d = e.delta.pixel_delta(px(52.));
            if !e.modifiers.shift && d.x.abs() <= d.y.abs() {
                return;
            }
            s.swipe = Default::default();
            let mut m = motion.borrow_mut();
            m.horizontal_wheel(e.delta);
            if s.player.prefs.settings.instant_scroll {
                m.finish();
            }
            cx.stop_propagation();
            cx.notify();
        });
        canvas(
            |bounds, w, _| w.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hit, w, _| {
                if moving {
                    w.request_animation_frame();
                }
                w.on_mouse_event(move |event, phase, w, cx| {
                    if phase == DispatchPhase::Capture && hit.should_handle_scroll(w) {
                        wheel(event, w, cx)
                    }
                })
            },
        )
        .absolute()
        .inset_0()
    }
}
