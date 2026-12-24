//! A pair of strokes forms the Spotvoreny mark on a spinning vinyl record.
//! Two cached masks provide the grooves and reflections. The rest of the
//! scene is drawn in GPUI's GPU pass, independently of audio and networking.
use super::Cx;
use gpui::{prelude::*, *};
use std::time::Instant;

pub(super) const ICON: f32 = 32.;
const HOLD: f32 = 0.96;
const DISSOLVE: f32 = HOLD + 0.21;
const END: f32 = 1.48;

#[derive(Default)]
pub(crate) struct Intro {
    previous: Option<Instant>,
    elapsed: f32,
}

impl Intro {
    pub(super) fn revealing(&self) -> bool {
        self.elapsed < HOLD
    }

    pub(super) fn frame(slot: &mut Option<Self>, now: Instant) -> Option<f32> {
        let scene = slot.as_mut()?;
        // GPUI can lay out an unmapped Wayland window well before its first
        // buffer is presented. A stalled frame must not skip the whole scene.
        let dt = scene
            .previous
            .replace(now)
            .map_or(0., |last| now.saturating_duration_since(last).as_secs_f32());
        let next = scene.elapsed + dt.min(0.05);
        if scene.revealing() && next >= HOLD {
            // Warm up the player or login form behind the opaque record.
            // Exclude the first layout and font uploads from the fade clock.
            scene.elapsed = HOLD;
            scene.previous = None;
        } else if next >= END {
            *slot = None;
            return None;
        } else {
            scene.elapsed = next;
        }
        Some(scene.elapsed)
    }
}

pub(super) fn overlay(t: f32, cx: &Cx) -> impl IntoElement + use<> {
    div()
        .id("intro")
        .debug_selector(|| "intro".into())
        .absolute()
        .inset_0()
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|s, _, _, cx| {
                s.intro = None;
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    paint(window, bounds, t, cx);
                },
            )
            .size_full(),
        )
}

fn smooth(t: f32, start: f32, end: f32) -> f32 {
    let v = ((t - start) / (end - start)).clamp(0., 1.);
    v * v * (3. - 2. * v)
}

fn tint(color: u32, alpha: f32) -> Hsla {
    Hsla::from(rgb(color)).opacity(alpha.clamp(0., 1.))
}

// Corresponding points on the two edges of the original 320-unit mark.
// Its lower half is the upper half rotated 180 degrees around (256, 256).
fn edges(u: f32) -> (Point<f32>, Point<f32>) {
    let p = |x: f32, y: f32| point(x - 256., y - 256.);
    let cubic = |a: Point<f32>, b, c, d, t: f32| {
        let v = 1. - t;
        a * (v * v * v) + b * (3. * v * v * t) + c * (3. * v * t * t) + d * (t * t * t)
    };
    if u < 0.26 {
        let v = u / 0.26;
        (p(407. - 151. * v, 110.), p(354. - 69. * v, 183.))
    } else if u < 0.64 {
        let v = (u - 0.26) / 0.38;
        (
            cubic(p(256., 110.), p(172., 110.), p(98., 165.), p(98., 229.), v),
            cubic(
                p(285., 183.),
                p(216., 183.),
                p(162., 207.),
                p(162., 241.),
                v,
            ),
        )
    } else if u < 0.82 {
        let v = (u - 0.64) / 0.18;
        (
            cubic(p(98., 229.), p(98., 267.), p(132., 298.), p(176., 298.), v),
            cubic(
                p(162., 241.),
                p(162., 255.),
                p(174., 262.),
                p(192., 262.),
                v,
            ),
        )
    } else {
        let v = (u - 0.82) / 0.36;
        (
            cubic(
                p(176., 298.),
                p(229., 298.),
                p(276., 250.),
                p(320., 250.),
                v,
            ),
            cubic(
                p(192., 262.),
                p(236., 262.),
                p(283., 214.),
                p(336., 214.),
                v,
            ),
        )
    }
}

// A strip is a sequence of adjacent pairs of vertices. Constant texture
// coordinates tell GPUI's path shader to fill the whole triangle.
fn strip(
    path: &mut Path<Pixels>,
    steps: usize,
    vertex: impl Fn(f32) -> (Point<Pixels>, Point<Pixels>),
) {
    let uv = point(0., 1.);
    let (mut a, mut b) = vertex(0.);
    for i in 1..=steps {
        let (c, d) = vertex(i as f32 / steps as f32);
        path.push_triangle((a, b, c), (uv, uv, uv));
        path.push_triangle((c, b, d), (uv, uv, uv));
        (a, b) = (c, d);
    }
}

// Trace from the waist towards the two angled tips. The leading edge
// tapers until the last part of the stroke reaches its full width.
fn mark(w: &mut Window, center: Point<Pixels>, d: f32, t: f32) {
    let progress = 1. - (1. - ((t - 0.08) / 0.64).clamp(0., 1.)).powi(2);
    let alpha = smooth(t, 0.08, 0.21) * (1. - smooth(t, HOLD + 0.07, DISSOLVE + 0.10));
    if alpha <= 0. {
        return;
    }
    let mut body = Path::new(center);
    for sign in [1., -1.] {
        strip(&mut body, 56, |f| {
            let u = 1. - f * progress;
            let (a, b) = edges(u);
            let world = |v: Point<f32>| center + (v * (d * sign / 320.)).map(px);
            let width = smooth(
                progress * (1. - f) + 0.23 * smooth(progress, 0.82, 1.),
                0.,
                0.23,
            );
            let middle = (a + b) * 0.5;
            (
                world(middle + (a - middle) * width),
                world(middle + (b - middle) * width),
            )
        });
    }
    let shine = smooth(t, 0.38, 0.91);
    let highlight = shine * 1.95 - 0.44;
    let base = linear_gradient(
        142.,
        linear_color_stop(tint(0x9cffca, alpha), 0.),
        linear_color_stop(tint(0x12e373, alpha), 0.84),
    );
    if shine == 0. || shine == 1. {
        w.paint_path(body, base);
    } else {
        let strength = smooth(shine, 0., 0.22);
        w.paint_path(body.clone(), base);
        w.paint_path(
            body.clone(),
            linear_gradient(
                120.,
                linear_color_stop(tint(0xeefffa, 0.), highlight - 0.22),
                linear_color_stop(tint(0xeefffa, 0.8 * strength), highlight),
            ),
        );
        w.paint_path(
            body,
            linear_gradient(
                120.,
                linear_color_stop(tint(0x4af494, 0.), highlight),
                linear_color_stop(tint(0x4af494, strength), highlight + 0.16),
            ),
        );
    }
}

fn square(center: Point<Pixels>, d: f32) -> Bounds<Pixels> {
    Bounds::centered_at(center, size(px(d), px(d)))
}
fn glow(w: &mut Window, p: Point<Pixels>, d: f32, color: u32, alpha: f32) {
    w.paint_shadows(
        square(p, d),
        px(d * 0.5).into(),
        &[BoxShadow {
            color: tint(color, alpha),
            offset: Point::default(),
            blur_radius: px(d * 0.62),
            spread_radius: px(0.),
        }],
    );
}

fn vinyl(w: &mut Window, center: Point<Pixels>, d: f32, t: f32, cx: &App) {
    let angle = -2.55 + 1.41 * (1. - (1. - t.min(1.)).powi(3)) + 0.75 * t;
    let circle = |diameter: f32| square(center, diameter);
    let ring = |diameter: f32, color: Hsla| {
        outline(circle(diameter), color, BorderStyle::Solid).corner_radii(px(diameter * 0.5))
    };
    let disc = |diameter: f32, color: Background| {
        fill(circle(diameter), color).corner_radii(px(diameter * 0.5))
    };
    let light =
        |angle: f32| center + point(px(angle.sin() * d * 0.43), px(-angle.cos() * d * 0.43));
    glow(w, light(angle), d * 0.82, 0x04de8c, 0.28);
    glow(
        w,
        light(angle + std::f32::consts::PI),
        d * 0.85,
        0x087d85,
        0.26,
    );
    glow(w, center, d * 0.89, 0x010503, 1.);
    w.paint_quad(disc(d, rgb(0x070b0c).into()));
    w.paint_quad(ring(d, tint(0x9de8d1, 0.21)));
    w.paint_quad(ring(d - 4., tint(0xa6c8c0, 0.12)));

    // Scale and rotate fixed-size masks to reuse the same two atlas entries.
    // The grooves take two draws regardless of disc size or display DPI.
    let pivot = center.scale(w.scale_factor());
    let scale = d / 384.;
    let mut layer = |path: &'static str, rotation: f32, colour: u32, alpha: f32| {
        let transform = TransformationMatrix::unit()
            .translate(pivot)
            .rotate(radians(rotation))
            .scale(size(scale, scale))
            .translate(pivot.negate());
        let _ = w.paint_svg(
            circle(384.),
            path.into(),
            transform,
            tint(colour, alpha),
            cx,
        );
    };
    layer("vinyl-grooves.svg", 0., 0x94b6af, 0.12);
    for (offset, colour, alpha) in [
        (0., 0xa2ffe3, 0.52),
        (std::f32::consts::PI, 0x89d7dd, 0.42),
        (1.49, 0x7f9abb, 0.15),
        (-1.65, 0x8ddda5, 0.16),
    ] {
        layer("vinyl-light.svg", angle + offset, colour, alpha);
    }
    layer("vinyl-grooves.svg", 0., 0x020405, 0.65);
    let label = d * 0.448;
    w.paint_quad(disc(
        label,
        linear_gradient(
            150.,
            linear_color_stop(rgb(0x13352e), 0.),
            linear_color_stop(rgb(0x041611), 1.),
        ),
    ));
    w.paint_quad(ring(label, tint(0xa3ffcc, 0.28)));
    w.paint_quad(ring(label - 6., tint(0x52eea4, 0.10)));
    glow(w, center, label * 0.52, 0x17ed7a, 0.18);
}

// Share the settled artwork with the sign-in screen.
pub(super) fn artwork() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |bounds, _, w, cx| {
            let d = f32::from(bounds.size.width.min(bounds.size.height)) * 0.74;
            vinyl(w, bounds.center(), d, HOLD, cx);
            mark(w, bounds.center(), d * 0.265, HOLD);
        },
    )
    .w_full()
    .flex_1()
    .min_h_0()
}

fn paint(w: &mut Window, bounds: Bounds<Pixels>, t: f32, cx: &App) {
    let scale = f32::from(bounds.size.width.min(bounds.size.height)).min(940.);
    let center = bounds.center();
    let settle = (1. - (t / 0.85).min(1.)).powi(3);
    let diameter = scale * 0.555 * (1. - 0.29 * settle);
    let dark = 0x06090a;
    // The grooves disappear first. The mark lingers over the first few
    // frames of the UI, so the transition never cuts to an empty frame.
    let reveal = smooth(t, DISSOLVE, END);
    w.paint_quad(fill(bounds, tint(dark, 1. - reveal)));
    if t < DISSOLVE {
        let out = smooth(t, HOLD, DISSOLVE);
        vinyl(w, center, diameter * (1. + 0.10 * out), t, cx);
        let opacity = smooth(t, 0., 0.23) * (1. - out);
        if opacity < 1. {
            w.paint_quad(fill(bounds, tint(dark, 1. - opacity)));
        }
    }
    let shrink = 1. - 0.14 * smooth(t, HOLD, DISSOLVE + 0.10);
    mark(w, center, diameter * 0.265 * shrink, t);
}

#[cfg(test)]
mod tests {
    use super::{END, HOLD, Intro, edges};
    use std::time::{Duration, Instant};

    #[test]
    fn both_halves_meet_without_a_gap() {
        let (outer, inner) = edges(1.);
        assert!((outer.x + inner.x).abs() < 0.001);
        assert!((outer.y + inner.y).abs() < 0.001);
    }

    #[test]
    fn slow_window_mapping_and_layout_do_not_skip_the_reveal_or_fade() {
        let start = Instant::now();
        let mut state = Some(Intro::default());
        let mut frame = |ms| Intro::frame(&mut state, start + Duration::from_millis(ms));
        assert_eq!(frame(0), Some(0.));
        assert_eq!(frame(1500), Some(0.05));
        for n in 1..=18 {
            assert!(frame(1500 + n * 50).unwrap() < HOLD);
        }
        assert_eq!(frame(2450), Some(HOLD));
        assert_eq!(frame(3300), Some(HOLD));
        assert!((HOLD..END).contains(&frame(3316).unwrap()));
        for n in 1..=11 {
            frame(3316 + n * 50);
        }
        assert_eq!(frame(3900), None);
    }

    #[test]
    fn timeline_duration_is_independent_of_refresh_rate() {
        for hz in [30, 60, 144, 240] {
            let start = Instant::now();
            let mut state = Some(Intro::default());
            for n in 0..=hz * 2 {
                let t = n as f32 / hz as f32;
                if Intro::frame(&mut state, start + Duration::from_secs_f32(t)).is_none() {
                    assert!((END..=END + 3. / hz as f32).contains(&t));
                    break;
                }
            }
            assert!(state.is_none());
        }
    }
}
