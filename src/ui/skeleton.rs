//! Loading shapes share one clock. Only visible shapes schedule a repaint.
use super::*;
use std::collections::HashSet;
use std::time::Instant;

#[derive(Default)]
struct Shimmer {
    pending: HashSet<EntityId>,
    start: Option<Instant>,
}
impl Global for Shimmer {}

fn phase(window: &Window, cx: &mut App) -> f32 {
    let view = window.current_view();
    let clock = cx.default_global::<Shimmer>();
    let elapsed = clock.start.get_or_insert_with(Instant::now).elapsed();
    if clock.pending.insert(view) {
        let timer = cx.background_executor().timer(Duration::from_millis(32));
        cx.spawn(async move |cx| {
            timer.await;
            let _ = cx.update(|cx| {
                cx.default_global::<Shimmer>().pending.remove(&view);
                cx.notify(view);
            });
        })
        .detach();
    }
    elapsed.as_secs_f32() / 1.55
}

pub(super) fn block(radius: f32) -> Div {
    div().relative().flex_none().child(
        canvas(
            |_, _, _| (),
            move |area, _, window, cx| {
                if area.is_empty() || !area.intersects(&window.content_mask().bounds) {
                    return;
                }
                // Stagger nearby rows slightly. Both halves paint the same rounded
                // silhouette so the highlight stays inside circular artist photos.
                let t = phase(window, cx) - f32::from(area.top()) / 3000.;
                let peak = t.rem_euclid(1.) * 2.4 - 0.7;
                let dark = rgb(0x282828);
                let light = rgb(0x424242);
                let split = area.left() + area.size.width * peak.clamp(0., 1.);
                let radius = px(radius).min(area.size.width.min(area.size.height) * 0.5);
                for (left, right, start, from, to) in [
                    (area.left(), split, peak - 0.7, dark, light),
                    (split, area.right(), peak, light, dark),
                ] {
                    if right <= left {
                        continue;
                    }
                    let clip = Bounds::new(
                        point(left, area.top()),
                        size(right - left, area.size.height),
                    );
                    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                        let paint = linear_gradient(
                            90.,
                            linear_color_stop(from, start),
                            linear_color_stop(to, start + 0.7),
                        );
                        window.paint_quad(fill(area, paint).corner_radii(radius));
                    });
                }
            },
        )
        .absolute()
        .inset_0(),
    )
}

pub(super) fn line(width: f32, height: f32) -> Div {
    block(4.).w(relative(width)).h(px(height))
}

pub(super) fn card(d: f32, circle: bool) -> Div {
    col()
        .flex_none()
        .w(px(d))
        .gap(px(8.))
        .child(block(if circle { d / 2. } else { 7. }).size(px(d)))
        .child(line(0.78, 14.))
        .child(line(0.49, 11.))
}

pub(super) fn track(i: usize, cover: f32) -> Div {
    let w = [0.61, 0.84, 0.48, 0.72, 0.55][i % 5];
    row()
        .size_full()
        .gap(px(12.))
        .when(cover > 0., |s| s.child(block(5.).size(px(cover))))
        .child(
            col()
                .flex_1()
                .min_w_0()
                .gap(px(6.))
                .child(line(w, 12.))
                .child(line(w * 0.68, 9.)),
        )
}

pub(super) fn lyrics() -> Div {
    col()
        .w_full()
        .p(px(20.))
        .gap(px(18.))
        .debug_selector(|| "loading-lyrics".into())
        .children(
            [0.75, 0.52, 0.88, 0.7, 0.45, 0.79, 0.86, 0.59, 0.70, 0.43]
                .into_iter()
                .map(|w| line(w, 20.)),
        )
}
