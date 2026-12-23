//! Startup scene. GPUI batches the meshes, gradients, shadows and particles
//! into its Vulkan pass. The timeline is independent of audio and network I/O.
use super::{BAR, Cx};
use gpui::{prelude::*, *};
use std::time::Instant;

pub(super) const ICON: f32 = 32.;
const DOCK: f32 = 1.35;
const END: f32 = 1.86;

#[derive(Clone, Copy)]
pub(crate) enum Intro {
    Reveal(Instant),
    Warmup,
    Dock(Instant),
}

impl Intro {
    pub(super) fn frame(slot: &mut Option<Self>, now: Instant) -> Option<f32> {
        let t = match (*slot)? {
            Self::Reveal(start) => {
                let t = now.duration_since(start).as_secs_f32();
                // Lay out the first screen under the opaque mark before
                // starting the flight. First-use font and icon uploads can
                // otherwise consume much of the transition on a cold start.
                if (DOCK..END).contains(&t) {
                    *slot = Some(Self::Warmup);
                    DOCK
                } else {
                    t
                }
            }
            Self::Warmup => {
                *slot = Some(Self::Dock(now));
                DOCK
            }
            Self::Dock(start) => DOCK + now.duration_since(start).as_secs_f32(),
        };
        if t >= END {
            *slot = None;
            return None;
        }
        Some(t)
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
                move |bounds, _, window, _| {
                    paint(window, bounds, t);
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

fn glow(w: &mut Window, p: Point<Pixels>, radius: f32, alpha: f32) {
    let d = px(radius);
    w.paint_shadows(
        Bounds::centered_at(p, size(d, d)),
        (d * 0.5).into(),
        &[BoxShadow {
            color: tint(0x00ed8a, alpha),
            offset: Point::default(),
            blur_radius: d * 0.92,
            spread_radius: px(0.),
        }],
    );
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

fn mark(w: &mut Window, center: Point<Pixels>, d: f32, t: f32, dock: f32) {
    let reach = smooth(t, 0.19, 0.99);
    if reach == 0. {
        return;
    }
    let mut body = Path::new(center);
    let mut rim = Path::new(center);
    for sign in [1., -1.] {
        let section = |u: f32| {
            let (a, b) = edges(u);
            let world = |v: Point<f32>| center + (v * (d * sign / 320.)).map(px);
            (world(a), world(b))
        };
        let lead = smooth(t, 0.17, 0.92);
        let (a, _) = section(lead);
        let light = 1. - smooth(t, 0.87, 1.08);
        if light > 0. {
            glow(w, a, d * 0.32, 0.82 * light);
            glow(w, a, d * 0.10, light);
        }
        strip(&mut body, 50, |f| {
            let u = f * reach;
            let (a, b) = section(u);
            let width = smooth(reach - u + smooth(t, 0.79, 0.99) * 0.17, 0., 0.17);
            (a, a + (b - a) * width)
        });

        strip(&mut rim, 50, |f| {
            let (a, b) = section(f * lead);
            (a, a + (b - a) * 0.055)
        });
    }
    let shine = smooth(t, 0.83, 1.40);
    let base = linear_gradient(
        126.,
        linear_color_stop(rgb(0x8fffc1), 0.),
        linear_color_stop(rgb(0x17e875), 0.75),
    );
    w.paint_path(
        body.clone(),
        if shine == 0. {
            rgb(0x24e678).into()
        } else {
            base
        },
    );
    if shine > 0. && shine < 1. {
        let x = shine * 1.7 - 0.35;
        w.paint_path(
            body.clone(),
            linear_gradient(
                116.,
                linear_color_stop(tint(0xeefffa, 0.), x - 0.18),
                linear_color_stop(tint(0xeefffa, 0.90), x),
            ),
        );
        w.paint_path(
            body.clone(),
            linear_gradient(
                116.,
                linear_color_stop(tint(0x24e678, 0.), x),
                linear_color_stop(tint(0x24e678, 1.), x + 0.18),
            ),
        );
    }
    if dock > 0. {
        w.paint_path(body, tint(0xffffff, dock));
    }
    if t < 1.24 {
        w.paint_path(rim, tint(0xd5ffeb, 0.94 * (1. - smooth(t, 0.8, 1.24))));
    }
}

// A still frame from the reveal, sized for the login window.
pub(super) fn artwork() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |bounds, _, w, _| {
            let d = f32::from(bounds.size.width.min(bounds.size.height)) * 0.39;
            glow(w, bounds.center(), d * 1.35, 0.42);
            waves(w, bounds, d, 0.49);
            mark(w, bounds.center(), d, 1.45, 0.);
        },
    )
    .absolute()
    .inset_0()
}

fn paint(w: &mut Window, bounds: Bounds<Pixels>, t: f32) {
    let dock = smooth(t, DOCK, END);
    let alpha = 1. - smooth(t, DOCK + 0.06, END - 0.04);
    let origin = bounds.center();
    let dest = bounds.origin + point(px(20. + ICON / 2.), px(BAR / 2.));
    let center = origin
        + (dest - origin) * dock
        + point(px(0.), bounds.size.height * (-0.38 * dock * (1. - dock)));
    let scale = f32::from(bounds.size.height.min(bounds.size.width)).min(1020.);
    let diameter = scale * (0.32 - 0.074 * smooth(t, 0.26, 1.32) + 0.009 * smooth(t, 1.25, 1.49));
    let d = diameter + (ICON - diameter) * dock;
    w.paint_quad(fill(bounds, tint(0x020705, alpha)));
    if alpha > 0. {
        let pulse = smooth(t, 0., 0.37) * (1. - 0.62 * smooth(t, 0.90, 1.37));
        glow(w, origin, scale * 0.58, 0.28 * pulse * alpha);
        glow(w, center, d * 1.03, 0.33 * pulse * alpha);
    }
    if t < DOCK {
        waves(w, bounds, d, t);
        // The two strokes meet at the waist of the mark.
        let burst = smooth(t, 0.77, 1.32);
        if burst > 0. && burst < 1. {
            glow(w, center, d * 0.84, 1. - burst);
            for i in 1..=94 {
                let seed = i as f32;
                let angle = seed * 2.399963;
                let speed = (seed * 0.41421357).fract();
                let radius = d * (0.15 + 0.96 * speed) * (1. - (1. - burst).powi(3));
                let p = center + point(px(angle.cos() * radius), px(angle.sin() * radius * 0.72));
                let r = px(1.4 + 1.7 * speed);
                let a = (1. - burst) * smooth(burst, 0., 0.15);
                w.paint_quad(
                    fill(Bounds::centered_at(p, size(r, r)), tint(0x9cffbe, a))
                        .corner_radii(r * 0.5),
                );
            }
        }
    }
    mark(w, center, d, t, dock);
}

// Two opposing sets of filaments sweep in from the edges. Particles
// share their flow field and retain the same seeds across redraws.
fn waves(w: &mut Window, bounds: Bounds<Pixels>, d: f32, t: f32) {
    let center = bounds.center();
    let span = f32::from(bounds.size.width) * 0.5;
    let opacity = 1. - smooth(t, 0.54, 1.33);
    if opacity == 0. {
        return;
    }
    let front = 1. - smooth(t, -0.08, 0.23);
    let sweep = |u: f32, phase: f32, sign: f32| {
        let x = 0.388 * d + (span - 0.388 * d) * u;
        let y = d
            * (-0.34
                + u.sqrt()
                    * (0.49 * (u * 5.2 + t * 4.4 + phase).sin()
                        + 0.26 * (phase * 1.3 + u * 8.6 - t * 3.1).cos()
                        + phase * 0.21));
        center + point(px(x * sign), px(y * sign))
    };
    for sign in [1., -1.] {
        let core = sweep(front, 0., sign);
        glow(w, core, 0.38 * d, 0.86 * opacity);
        let pulse = (1. - smooth(t, 0.22, 0.59)) * opacity;
        glow(w, core, 0.105 * d, pulse);
        for i in 0..18 {
            let phase = (i as f32 - 8.5) * 0.109;
            let head = (front + phase.abs() * front * 0.36).min(1.);
            if head >= 1. {
                continue;
            }
            let mut line = Path::new(sweep(head, phase, sign));
            strip(&mut line, 44, |f| {
                let u = head + f * (1. - head);
                let p = sweep(u, phase, sign);
                let half = px((0.91 + 0.96 * (1. - phase.abs())) * (1. - f).sqrt());
                (p, p + point(px(0.), half))
            });
            let a = opacity * (0.40 + 0.58 * (1. - phase.abs()).powi(3));
            w.paint_path(
                line,
                linear_gradient(
                    if sign > 0. { 90. } else { 270. },
                    linear_color_stop(tint(0x73ffce, a), 0.12),
                    linear_color_stop(tint(0x06cd74, 0.), 1.),
                ),
            );
        }
        for i in 1..=144 {
            let seed = i as f32;
            let phase = (seed * 7.31).sin();
            let u = (seed * 0.618034 + 2. - t * (0.5 + phase * 0.28)).fract();
            let scatter = 0.25 * (seed * 4.3).sin() * (seed * 3.32).cos();
            let p = sweep(u, phase, sign) + point(px(0.), px(scatter * d));
            let depth = (seed * 0.75488).fract();
            let a = opacity * smooth(u, front, front + 0.12) * (1. - u) * depth * 1.35;
            let r = px(0.85 + depth * 1.95);
            w.paint_quad(
                fill(Bounds::centered_at(p, size(r, r)), tint(0x72ffbc, a)).corner_radii(r * 0.5),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DOCK, Intro, edges};
    use std::time::{Duration, Instant};

    #[test]
    fn both_halves_meet_without_a_gap() {
        let (outer, inner) = edges(1.);
        assert!((outer.x + inner.x).abs() < 0.001);
        assert!((outer.y + inner.y).abs() < 0.001);
    }

    #[test]
    fn first_layout_does_not_consume_the_flight() {
        let start = Instant::now();
        let mut state = Some(Intro::Reveal(start));
        let mut frame = |ms| Intro::frame(&mut state, start + Duration::from_millis(ms));
        assert_eq!(frame(0), Some(0.));
        assert_eq!(frame(1360), Some(DOCK));
        assert_eq!(frame(1660), Some(DOCK));
        assert!(frame(1700).unwrap() > DOCK);
        assert_eq!(frame(2200), None);
        assert_eq!(frame(2300), None);
    }
}
