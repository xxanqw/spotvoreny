//! GPUI applies the compositor's fractional scale to drawing and input. Only
//! window *bounds* need fitting, in the same logical pixels as the layout.
use futures_util::future::{Either, select};
use gpui::{App, Context, Decorations, Pixels, Size, Window, px, size};
use std::{cell::Cell, rc::Rc, time::Duration};

pub const MIN_SIZE: Size<Pixels> = size(px(760.), px(490.));
const PREFERRED: Size<Pixels> = size(px(1360.), px(860.));

fn fit(screen: Size<Pixels>) -> Size<Pixels> {
    // Leave room for the title bar, desktop panels and window borders.
    size(
        (screen.width - px(96.)).clamp(MIN_SIZE.width, PREFERRED.width),
        (screen.height - px(96.)).clamp(MIN_SIZE.height, PREFERRED.height),
    )
}

fn is_wayland() -> bool {
    !cfg!(test) && gpui::guess_compositor() == "Wayland"
}

// Choose bounds before the compositor centers or clamps the first window.
pub fn launch(open: impl FnOnce(&mut App, Size<Pixels>) + 'static) -> impl FnOnce(&mut App) {
    move |cx| {
        if !is_wayland() {
            // X11 already reports logical pixels after applying Xft.dpi.
            let size = cx
                .primary_display()
                .map_or(PREFERRED, |d| fit(d.bounds().size));
            return open(cx, size);
        }
        let executor = cx.background_executor();
        let query = executor.spawn(async { wayland::screen(None) });
        let timeout = executor.timer(Duration::from_millis(100));
        cx.spawn(async move |cx| {
            let size = match select(query, timeout).await {
                Either::Left((Some(logical), _)) => fit(logical),
                _ => PREFERRED,
            };
            let _ = cx.update(|cx| open(cx, size));
        })
        .detach();
    }
}

pub fn follow(window: &mut Window, cx: &mut Context<crate::Spot>) {
    if !is_wayland() {
        return;
    }
    let automatic = Rc::new(Cell::new(window.viewport_size()));
    let mut previous = None;
    cx.observe_window_bounds(window, move |_, window, cx| {
        let scale = window.scale_factor();
        if previous.replace(scale) == Some(scale) || !can_fit(window, automatic.get()) {
            return;
        }
        let query = cx
            .background_executor()
            .spawn(async move { wayland::screen(Some(scale)) });
        let automatic = automatic.clone();
        window
            .spawn(cx, async move |cx| {
                let Some(screen) = query.await else { return };
                let _ = cx.update(|window, _| {
                    let target = fit(screen);
                    if window.scale_factor() != scale {
                        return;
                    }
                    // A compositor moving the window can configure the new
                    // dimensions before this background query finishes.
                    if window.viewport_size() == target {
                        automatic.set(target);
                    } else if can_fit(window, automatic.get()) {
                        automatic.set(target);
                        window.resize(target);
                    }
                });
            })
            .detach();
    })
    .detach();
}

fn can_fit(window: &Window, automatic: Size<Pixels>) -> bool {
    window.viewport_size() == automatic
        && !window.is_maximized()
        && !window.is_fullscreen()
        && !matches!(window.window_decorations(), Decorations::Client { tiling } if tiling.is_tiled())
}

mod wayland {
    use super::*;
    use wayland_client::{
        Connection, Dispatch, QueueHandle, delegate_noop,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{wl_output, wl_registry},
    };
    use wayland_protocols::xdg::xdg_output::zv1::client::{
        zxdg_output_manager_v1::ZxdgOutputManagerV1, zxdg_output_v1,
    };

    #[derive(Default)]
    struct Output {
        mode: i32,
        logical: Option<Size<Pixels>>,
    }
    #[derive(Default)]
    struct Outputs(Vec<Output>);

    impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Outputs {
        fn event(
            _: &mut Self,
            _: &wl_registry::WlRegistry,
            _: wl_registry::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }
    delegate_noop!(Outputs: ignore ZxdgOutputManagerV1);

    impl Dispatch<wl_output::WlOutput, usize> for Outputs {
        fn event(
            state: &mut Self,
            _: &wl_output::WlOutput,
            event: wl_output::Event,
            index: &usize,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let wl_output::Event::Mode {
                flags,
                width,
                height,
                ..
            } = event
                && flags
                    .into_result()
                    .is_ok_and(|flags| flags.contains(wl_output::Mode::Current))
            {
                state.0[*index].mode = width.max(height);
            }
        }
    }

    impl Dispatch<zxdg_output_v1::ZxdgOutputV1, usize> for Outputs {
        fn event(
            state: &mut Self,
            _: &zxdg_output_v1::ZxdgOutputV1,
            event: zxdg_output_v1::Event,
            index: &usize,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let zxdg_output_v1::Event::LogicalSize { width, height } = event
                && width > 0
                && height > 0
            {
                state.0[*index].logical = Some(size(px(width as f32), px(height as f32)));
            }
        }
    }

    // GPUI's Wayland display list divides mode size by wl_output.scale, an
    // integer (often 2 even at 125%). xdg-output gives the real logical size.
    pub(super) fn screen(scale: Option<f32>) -> Option<Size<Pixels>> {
        let conn = Connection::connect_to_env().ok()?;
        let (globals, mut queue) = registry_queue_init::<Outputs>(&conn).ok()?;
        let qh = queue.handle();
        let manager: ZxdgOutputManagerV1 = globals.bind(&qh, 1..=3, ()).ok()?;
        let mut outputs = Outputs::default();
        for global in globals.contents().clone_list() {
            if global.interface == "wl_output" {
                let index = outputs.0.len();
                outputs.0.push(Output::default());
                let output =
                    globals
                        .registry()
                        .bind(global.name, global.version.min(4), &qh, index);
                manager.get_xdg_output(&output, &qh, index);
            }
        }
        queue.roundtrip(&mut outputs).ok()?;
        outputs.matching(scale)
    }

    impl Outputs {
        fn matching(&self, scale: Option<f32>) -> Option<Size<Pixels>> {
            if self.0.iter().any(|o| o.logical.is_none()) {
                return None;
            }
            let Some(scale) = scale else {
                // Before mapping there is no chosen output. Start with a
                // rectangle that fits any of them, including rotated screens.
                return self
                    .0
                    .iter()
                    .filter_map(|o| o.logical)
                    .reduce(|a, b| size(a.width.min(b.width), a.height.min(b.height)));
            };
            let mut matching = self.0.iter().filter_map(|output| {
                let size = output.logical?;
                let long_edge = f32::from(size.width.max(size.height));
                (self.0.len() == 1 || (output.mode as f32 / scale - long_edge).abs() <= 1.)
                    .then_some(size)
            });
            let screen = matching.next()?;
            // If two outputs at the same scale differ, let the compositor decide.
            matching.all(|size| size == screen).then_some(screen)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn output(mode: i32, width: f32, height: f32) -> Output {
            Output {
                mode,
                logical: Some(size(px(width), px(height))),
            }
        }

        #[test]
        fn fits_logical_pixels_once_on_wide_and_portrait_displays() {
            assert_eq!(fit(size(px(1920.), px(1080.))), PREFERRED);
            assert_eq!(fit(size(px(1536.), px(864.))), size(px(1360.), px(768.)));
            assert_eq!(fit(size(px(1280.), px(720.))), size(px(1184.), px(624.)));
            assert_eq!(fit(size(px(864.), px(1536.))), size(px(768.), px(860.)));
            assert_eq!(fit(size(px(960.), px(540.))), size(px(864.), px(490.)));
            assert_eq!(fit(size(px(760.), px(490.))), MIN_SIZE);
        }

        #[test]
        fn uses_the_surface_scale_to_pick_the_correct_output() {
            let screens = Outputs(vec![output(1920, 1536., 864.), output(2560, 960., 1707.)]);
            assert_eq!(screens.matching(None), Some(size(px(960.), px(864.))));
            assert_eq!(
                screens.matching(Some(1.25)),
                Some(size(px(1536.), px(864.)))
            );
            assert_eq!(screens.matching(Some(1.5)), Some(size(px(960.), px(1707.))));
            assert_eq!(screens.matching(Some(2.)), None);
        }

        #[test]
        fn ambiguous_or_incomplete_outputs_leave_the_window_alone() {
            let mut screens = Outputs(vec![output(1920, 1536., 864.), output(2560, 2048., 1152.)]);
            assert_eq!(screens.matching(Some(1.25)), None);
            screens.0[1] = Output::default();
            assert_eq!(screens.matching(None), None);
            screens.0[1] = output(1920, 1536., 864.);
            assert_eq!(screens.matching(None), Some(size(px(1536.), px(864.))));
        }
    }
}
