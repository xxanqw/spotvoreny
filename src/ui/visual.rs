use super::*;
use crate::visualizer::{BANDS, Frame, Mode, POINTS, STOPS, Style};

use std::time::Instant;

#[derive(Default)]
struct FrameClock {
    next: Option<Instant>,
}

impl FrameClock {
    // Advance the deadline on the requested cadence. Rounding each interval
    // up to a whole display refresh would turn 60 FPS into 48 on a 144 Hz panel.
    fn due(&mut self, now: Instant, fps: u16) -> bool {
        let period = Duration::from_secs_f64(1. / f64::from(fps));
        let next = self.next.unwrap_or(now);
        if now + Duration::from_millis(2) < next {
            return false;
        }
        self.next = Some(if next + period < now { now } else { next } + period);
        true
    }
}

// The spectrum is a sibling of the cached app view. Only its canvas needs
// rebuilding on an audio tick, including when a long playlist is open.
pub(crate) struct PlayerWindow {
    spot: Entity<Spot>,
    audio: Option<visualizer::Audio>,
    frame: Option<Rc<Frame>>,
    clock: FrameClock,
    scheduled: bool,
    last_sample: Option<Instant>,
}

impl PlayerWindow {
    pub fn new(spot: Entity<Spot>, audio: Option<visualizer::Audio>) -> Self {
        Self {
            spot,
            audio,
            frame: None,
            clock: Default::default(),
            scheduled: false,
            last_sample: None,
        }
    }

    fn active(&self, cx: &App) -> bool {
        let s = self.spot.read(cx);
        self.audio.is_some()
            && s.web.stage == Setup::Player
            && s.live.as_ref().is_none_or(|l| l.devices.remote.is_none())
            && s.player.playing
            && s.player.prefs.settings.visualizer.mode != Mode::Off
    }

    fn schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.scheduled {
            return;
        }
        self.scheduled = true;
        let weak = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = weak.update(cx, |s, cx| {
                s.scheduled = false;
                if !s.active(cx) {
                    return;
                }
                let fps = s.spot.read(cx).visual_fps();
                let now = Instant::now();
                if s.clock.due(now, fps)
                    && let Some(audio) = &mut s.audio
                    && audio.has_changed().unwrap_or(false)
                {
                    let signal = *audio.borrow_and_update();
                    if let Some(signal) = signal {
                        let elapsed = now.duration_since(s.last_sample.replace(now).unwrap_or(now));
                        let frame = s.frame.get_or_insert_with(Rc::default);
                        let frame = Rc::make_mut(frame);
                        frame.pulse = signal.pulse;
                        if s.spot.read(cx).player.prefs.settings.visualizer.mode != Mode::Glow {
                            frame.analyse(&signal.samples, elapsed);
                        }
                    } else {
                        s.frame = None;
                        s.last_sample = None;
                    }
                    cx.notify();
                }
                s.schedule(window, cx);
            });
        });
    }
}

impl Render for PlayerWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.active(cx) {
            self.schedule(window, cx);
        } else {
            self.clock = Default::default();
            self.frame = None;
            self.last_sample = None;
        }
        let meter = self.frame.clone().map(|frame| {
            let style = self.spot.update(cx, |s, cx| s.visual_style(window, cx));
            canvas(
                |_, _, _| (),
                move |area, _, w, _| {
                    w.with_content_mask(Some(ContentMask { bounds: area }), |w| {
                        paint(w, area, style, &frame)
                    });
                },
            )
            .absolute()
            .bottom_0()
            .left_0()
            .w_full()
            .h(px(FOOT))
        });
        div()
            .relative()
            .size_full()
            .bg(rgb(SIDE))
            .children(meter)
            .child(AnyView::from(self.spot.clone()).cached(StyleRefinement::default().size_full()))
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Edit {
    Mode(Mode),
    Cover(bool),
    Palette(&'static [u32]),
    Add(bool),
    Remove(usize),
    Reverse,
    Strength(u8),
    Fps(u16),
    Bars(u16),
}

fn parse_color(text: &str) -> Option<u32> {
    let text = text.trim().trim_start_matches('#');
    if text.len() != 6 || !text.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(text, 16).ok()
}

fn sample(stops: &[u32], x: f32) -> u32 {
    let p = x.clamp(0., 1.) * (stops.len() - 1) as f32;
    let i = p as usize;
    let b = stops[(i + 1).min(stops.len() - 1)];
    u32::from(rgb(stops[i]).blend(Rgba {
        a: p.fract(),
        ..rgb(b)
    })) >> 8
}

fn tint(color: u32, alpha: f32) -> Hsla {
    Hsla::from(rgb(color)).opacity(alpha.clamp(0., 1.))
}

// Keep the analyser and its decay envelopes independent of the UI density.
// Retain narrow peaks when grouping bands and interpolate when adding bars.
fn bar(values: &[f32; BANDS], i: usize, count: usize) -> f32 {
    if count <= BANDS {
        return values[i * BANDS / count..(i + 1) * BANDS / count]
            .iter()
            .copied()
            .fold(0., f32::max);
    }
    let at = (i * (BANDS - 1)) as f32 / (count - 1) as f32;
    let left = at as usize;
    let right = (left + 1).min(BANDS - 1);
    values[left] + (values[right] - values[left]) * at.fract()
}

// The spectrum and contour grow from the bottom. Mirrored bars and the
// standalone glow radiate from the middle. Wave uses the trace itself.
fn pulse_bounds(area: Bounds<Pixels>, mode: Mode, pulse: f32) -> Option<Bounds<Pixels>> {
    if pulse <= 0.01 {
        return None;
    }
    let h = area.size.height;
    match mode {
        Mode::Off | Mode::Wave => None,
        Mode::Spectrum | Mode::Contour => {
            let height = h * (0.30 + 0.69 * pulse);
            Some(Bounds::new(
                point(area.left(), area.bottom() - height),
                size(area.size.width, height),
            ))
        }
        Mode::Mirror | Mode::Glow => {
            let height = if mode == Mode::Mirror {
                h * (0.26 + 0.60 * pulse)
            } else {
                h * (0.46 + 0.54 * pulse)
            };
            Some(Bounds::centered_at(
                area.center(),
                size(area.size.width, height),
            ))
        }
    }
}

fn paint_pulse(w: &mut Window, area: Bounds<Pixels>, style: Style, pulse: f32, strength: f32) {
    let Some(glow) = pulse_bounds(area, style.mode, pulse) else {
        return;
    };
    let stops = style.stops();
    let alpha = if style.mode == Mode::Mirror {
        0.34
    } else {
        0.72
    };
    paint_palette(w, glow, stops, alpha * strength * pulse);

    // Fade the palette into the black footer before drawing the bars and controls.
    let mut fade = |angle, end| {
        w.paint_quad(fill(
            glow,
            linear_gradient(
                angle,
                linear_color_stop(rgb(SIDE), 0.),
                linear_color_stop(tint(SIDE, 0.), end),
            ),
        ));
    };
    if matches!(style.mode, Mode::Mirror | Mode::Glow) {
        fade(180., 0.5);
        fade(0., 0.5);
        if style.mode == Mode::Glow {
            let reach = 0.46 - 0.20 * pulse;
            fade(90., reach);
            fade(270., reach);
        }
    } else {
        // Quadratic falloff and a short-lived bright rim at the base.
        fade(180., 1.);
        fade(180., 1.);
        let rim = px(2.);
        paint_palette(
            w,
            Bounds::new(
                point(area.left(), area.bottom() - rim),
                size(area.size.width, rim),
            ),
            stops,
            0.85 * strength * pulse.powi(3),
        );
    }
}

fn trace_layers(mode: Mode, pulse: f32) -> [(f32, f32); 3] {
    // Widen and brighten the existing strokes without tessellating extra paths.
    let hit = if mode == Mode::Wave { pulse } else { 0. };
    [
        (9. + 12. * hit, 0.07 + 0.09 * hit),
        (4. + 4. * hit, 0.13 + 0.16 * hit),
        (1.6 + 0.6 * hit, 0.57 + 0.29 * hit),
    ]
}

fn paint(w: &mut Window, area: Bounds<Pixels>, style: Style, frame: &Frame) {
    let strength = match style.strength {
        1 => 0.62,
        3 => 1.5,
        _ => 1.,
    };
    let stops = style.stops();
    let pulse = frame.pulse.clamp(0., 1.);
    paint_pulse(w, area, style, pulse, strength);
    match style.mode {
        Mode::Off | Mode::Glow => {}
        Mode::Spectrum | Mode::Mirror => {
            let count = usize::from(style.bar_count());
            let stride = area.size.width / count as f32;
            let gap = (stride * 0.24).min(px(2.));
            let width = stride - gap;
            let height = area.size.height * 0.88;
            for i in 0..count {
                let peak = bar(&frame.peaks, i, count);
                if peak < 0.004 {
                    continue;
                }
                let level = bar(&frame.levels, i, count);
                let color = sample(stops, i as f32 / (count - 1) as f32);
                let x = area.left() + stride * i as f32 + gap * 0.5;
                if style.mode == Mode::Mirror {
                    for (amplitude, alpha) in
                        [(peak, 0.12 + 0.07 * pulse), (level, 0.38 + 0.13 * pulse)]
                    {
                        if amplitude > 0. {
                            let h = height * amplitude;
                            let bounds =
                                Bounds::new(point(x, area.center().y - h * 0.5), size(width, h));
                            w.paint_quad(
                                fill(bounds, tint(color, strength * alpha))
                                    .corner_radii(width.min(h) * 0.5),
                            );
                        }
                    }
                    continue;
                }
                let top = area.bottom() - height * level;
                if level > 0. {
                    let bounds = Bounds::new(point(x, top), size(width, height * level));
                    w.paint_quad(fill(
                        bounds,
                        linear_gradient(
                            180.,
                            linear_color_stop(tint(color, 0.12 * strength), 0.),
                            linear_color_stop(tint(color, 0.32 * strength), 1.),
                        ),
                    ));
                    w.paint_quad(fill(
                        Bounds::new(
                            point(x - gap * 0.5, top - px(4.)),
                            size(stride, height * level + px(4.)),
                        ),
                        tint(color, 0.05 * strength),
                    ));
                }
                let y = area.bottom() - height * peak - px(3.);
                w.paint_quad(fill(
                    Bounds::new(point(x, y), size(width, px(2.))),
                    tint(color, 0.58 * strength),
                ));
            }
        }
        Mode::Wave | Mode::Contour => {
            let contour = style.mode == Mode::Contour;
            let samples: &[f32] = if contour { &frame.levels } else { &frame.wave };
            if samples.iter().all(|v| v.abs() < 0.001) {
                return;
            }
            let segments = (stops.len() - 1).max(1);
            let last_index = samples.len() - 1;
            let pos = |i: usize| {
                let y = if contour {
                    area.bottom() - area.size.height * (0.07 + samples[i] * 0.82)
                } else {
                    area.center().y + area.size.height * (samples[i] * 0.37)
                };
                point(
                    area.left() + area.size.width * (i as f32 / last_index as f32),
                    y,
                )
            };
            let edge = |i: usize| {
                if contour && i > 0 && i < last_index {
                    let a = pos(i - 1);
                    let b = pos(i);
                    point((a.x + b.x) * 0.5, (a.y + b.y) * 0.5)
                } else {
                    pos(i)
                }
            };
            for part in 0..segments {
                let first = part * last_index / segments;
                let last = (part + 1) * last_index / segments;
                for (width, alpha) in trace_layers(style.mode, pulse) {
                    let mut line = PathBuilder::stroke(px(width));
                    line.move_to(edge(first));
                    for i in first + 1..=last {
                        if contour {
                            line.curve_to(edge(i), pos(i - 1));
                        } else {
                            line.line_to(pos(i));
                        }
                    }
                    if let Ok(path) = line.build() {
                        w.paint_path(
                            path,
                            linear_gradient(
                                90.,
                                linear_color_stop(tint(stops[part], alpha * strength), 0.),
                                linear_color_stop(
                                    tint(stops[(part + 1).min(stops.len() - 1)], alpha * strength),
                                    1.,
                                ),
                            ),
                        );
                    }
                }
            }
        }
    }
}

fn paint_palette(w: &mut Window, area: Bounds<Pixels>, stops: &[u32], alpha: f32) {
    let segments = (stops.len() - 1).max(1);
    let width = area.size.width / segments as f32;
    for i in 0..segments {
        let at = area.origin + point(width * i as f32, px(0.));
        w.paint_quad(fill(
            Bounds::new(at, size(width, area.size.height)),
            linear_gradient(
                90.,
                linear_color_stop(tint(stops[i], alpha), 0.),
                linear_color_stop(tint(stops[(i + 1).min(stops.len() - 1)], alpha), 1.),
            ),
        ));
    }
}

fn palette(style: Style) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |area, _, w, _| paint_palette(w, area, style.stops(), 1.),
    )
    .size_full()
}

impl Spot {
    fn visual_bars(&self) -> u16 {
        self.slider
            .as_ref()
            .filter(|drag| drag.kind == Slider::Bars)
            .map(|drag| Style::bars_from_fraction(drag.value))
            .unwrap_or_else(|| self.player.prefs.settings.visualizer.bar_count())
    }

    fn visual_fps(&self) -> u16 {
        self.slider
            .as_ref()
            .filter(|drag| drag.kind == Slider::Fps)
            .map(|drag| Style::from_fraction(drag.value))
            .unwrap_or_else(|| self.player.prefs.settings.visualizer.frame_rate())
    }

    pub(crate) fn edit_visualizer(&mut self, edit: Edit, cx: &mut Cx) {
        let mut style = self.player.prefs.settings.visualizer;
        let count = style.stops().len();
        match edit {
            Edit::Mode(mode) => {
                style.mode = mode;
                if let Some(l) = &self.live {
                    let _ = l
                        .link
                        .engine
                        .send(soloist::Control::Visualize(mode != Mode::Off));
                }
            }
            Edit::Fps(value) => style.fps = value,
            Edit::Bars(value) => style.bars = value,
            Edit::Strength(value) => style.strength = value,
            Edit::Cover(use_cover) => style.cover = use_cover,
            Edit::Palette(colors) => style.set(colors),
            Edit::Add(append) => {
                let Some(color) = parse_color(&self.color_input.read(cx).content) else {
                    self.message(tr::invalid_hex());
                    return;
                };
                if append {
                    if count >= STOPS {
                        self.message(tr::gradient_full());
                        return;
                    }
                    style.colors[count] = color;
                    style.count = count + 1;
                    style.cover = false;
                } else {
                    style.set(&[color]);
                }
                self.color_input.update(cx, |field, cx| field.set("", cx));
            }
            Edit::Remove(i) if count > 1 && i < count => {
                style.colors.copy_within(i + 1..count, i);
                style.count = count - 1;
            }
            Edit::Remove(_) => return,
            Edit::Reverse => style.colors[..count].reverse(),
        }
        self.player.prefs.settings.visualizer = style;
        self.save();
    }

    fn visual_style(&self, window: &mut Window, cx: &mut Cx) -> Style {
        let mut style = self.player.prefs.settings.visualizer;
        style.bars = self.visual_bars();
        if style.cover {
            let t = self.player.track();
            let tone = cover_tone(
                if t.image.is_empty() {
                    &t.thumbnail
                } else {
                    &t.image
                },
                t.art,
                self.live.is_some(),
                window,
                cx,
            );
            if let Some(color) = tone {
                let mut c = Hsla::from(rgba(color));
                c.l = 0.56;
                let first = u32::from(c.to_rgb()) >> 8;
                c.h = (c.h + 0.12) % 1.;
                c.l = 0.7;
                style.set(&[first, u32::from(c.to_rgb()) >> 8]);
            } else {
                style.set(Style::default().stops());
            }
        }
        style
    }

    pub(super) fn visual_preview(&self, height: f32, window: &mut Window, cx: &mut Cx) -> Div {
        let mut style = self.visual_style(window, cx);
        style.fps = self.visual_fps();
        self.preview.update(cx, |preview, cx| {
            if preview.style != style {
                if preview.style.fps != style.fps {
                    preview.clock = FrameClock::default()
                }
                preview.style = style;
                cx.notify()
            }
        });
        div()
            .w_full()
            .h(px(height))
            .flex_none()
            .child(self.preview.clone())
    }

    pub(super) fn visual_settings(&self, width: f32, cx: &Cx) -> Div {
        use settings::{card, divider, note};
        let prefs = self.player.prefs.settings.visualizer;
        let selected = |edit| matches!(edit, Edit::Mode(m) if m == prefs.mode);
        let mode = col()
            .flex_none()
            .gap(px(4.))
            .child(segments(
                [
                    ("vis-off", tr::off(), Edit::Mode(Mode::Off)),
                    ("vis-bars", tr::spectrum(), Edit::Mode(Mode::Spectrum)),
                    ("vis-wave", tr::wave(), Edit::Mode(Mode::Wave)),
                ],
                cx,
                selected,
            ))
            .child(segments(
                [
                    ("vis-mirror", tr::mirror(), Edit::Mode(Mode::Mirror)),
                    ("vis-contour", tr::contour(), Edit::Mode(Mode::Contour)),
                    ("vis-glow", tr::glow(), Edit::Mode(Mode::Glow)),
                ],
                cx,
                selected,
            ));
        let enabled = prefs.mode != Mode::Off;
        let basic = card()
            .child(control(tr::mode(), mode).h(px(100.)))
            .when(enabled, |s| {
                s.child(divider()).child(control(
                    tr::brightness(),
                    segments(
                        [
                            ("vis-low", tr::soft(), Edit::Strength(1)),
                            ("vis-normal", tr::normal(), Edit::Strength(2)),
                            ("vis-high", tr::bright(), Edit::Strength(3)),
                        ],
                        cx,
                        |edit| matches!(edit,Edit::Strength(v) if v==prefs.strength),
                    ),
                ))
            });
        let mut body = col().w_full().flex_none().gap(px(14.)).child(basic);
        if prefs.mode.uses_bars() {
            body = body.child(self.numeric_settings(true, cx));
        }
        if enabled {
            body = body
                .child(self.color_settings(prefs, width, cx))
                .child(self.numeric_settings(false, cx));
        }
        body.child(note(tr::visualizer_hint()).px(px(4.)))
    }

    fn numeric_settings(&self, bars: bool, cx: &Cx) -> Div {
        use visualizer::{MAX_BARS, MAX_FPS, MIN_BARS, MIN_FPS};
        let (kind, title, current, min, max, presets, id) = if bars {
            (
                Slider::Bars,
                tr::bar_count(),
                self.visual_bars(),
                MIN_BARS,
                MAX_BARS,
                [24, 48, 75, 96, 120, 150, 192, 240],
                "bars",
            )
        } else {
            (
                Slider::Fps,
                tr::frame_rate(),
                self.visual_fps(),
                MIN_FPS,
                MAX_FPS,
                [15, 30, 60, 90, 120, 144, 165, 240],
                "fps",
            )
        };
        let edit = |value| {
            if bars {
                Edit::Bars(value)
            } else {
                Edit::Fps(value)
            }
        };
        let percent = f32::from(current - min) / f32::from(max - min);
        let dragging = self.slider.as_ref().is_some_and(|d| d.kind == kind);
        let step = |id: &'static str, increment: i16, text: &'static str| {
            let value = current.saturating_add_signed(increment).clamp(min, max);
            clickable(id, Cmd::Visual(edit(value)), cx)
                .debug_selector(move || id.into())
                .size(px(30.))
                .flex_none()
                .justify_center()
                .rounded_full()
                .bg(rgb(0x303030))
                .hover(|s| s.bg(rgb(0x444444)))
                .child(bold(text, 17., if value == current { SUB } else { INK }))
        };
        let mut rates = row().w_full().flex_none().gap(px(6.)).mb(px(11.));
        for rate in presets {
            let active = current == rate;
            rates = rates.child(
                clickable((id, rate as usize), Cmd::Visual(edit(rate)), cx)
                    .debug_selector(move || format!("vis-{id}-{rate}"))
                    .flex_1()
                    .min_w_0()
                    .h(px(30.))
                    .justify_center()
                    .bg(rgb(if active { INK } else { 0x2a2a2a }))
                    .hover(move |s| s.bg(rgb(if active { 0xeeeeee } else { 0x393939 })))
                    .child(bold(rate.to_string(), 13., if active { SIDE } else { INK })),
            );
        }
        settings::card()
            .child(
                row()
                    .w_full()
                    .mt(px(9.))
                    .justify_between()
                    .child(bold(title, 16., INK))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(step(if bars { "bars-dec" } else { "fps-dec" }, -1, "−"))
                            .child(
                                bold(
                                    if bars {
                                        current.to_string()
                                    } else {
                                        format!("{current} FPS")
                                    },
                                    14.,
                                    INK,
                                )
                                .w(px(70.))
                                .text_center()
                                .debug_selector(move || format!("{id}-value")),
                            )
                            .child(step(if bars { "bars-inc" } else { "fps-inc" }, 1, "+")),
                    ),
            )
            .child(
                row()
                    .h(px(42.))
                    .px(px(6.))
                    .child(slider(kind, percent, dragging, cx)),
            )
            .child(rates)
    }

    fn color_settings(&self, prefs: Style, width: f32, cx: &Cx) -> Div {
        use settings::{action_button, card, divider, note};
        let source = segments(
            [
                ("vis-art", tr::cover_colors(), Edit::Cover(true)),
                ("vis-custom", tr::custom_colors(), Edit::Cover(false)),
            ],
            cx,
            |edit| matches!(edit,Edit::Cover(v) if v==prefs.cover),
        );
        let mut group = card().child(control(tr::colors(), source));
        if prefs.cover {
            return group;
        }
        let mut presets = row().w_full().gap(px(10.)).flex_none();
        for (i, colors) in [
            &[0x1ed760, 0x14e1ef][..],
            &[0x9935ff, 0xfb3d9b, 0xffcb53],
            &[0x325aff, 0x21cdeb, 0x55ffab],
            &[0xf93245, 0xff9716, 0xffee8c],
        ]
        .into_iter()
        .enumerate()
        {
            let mut swatch = prefs;
            swatch.set(colors);
            let active = prefs.stops() == colors;
            presets = presets.child(
                clickable(("palette", i), Cmd::Visual(Edit::Palette(colors)), cx)
                    .debug_selector(move || format!("palette-{i}"))
                    .flex_1()
                    .h(px(36.))
                    .p(px(3.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(if active { rgb(INK) } else { rgba(0x00000000) })
                    .hover(|s| s.border_color(rgb(INK)))
                    .child(
                        div()
                            .size_full()
                            .rounded(px(6.))
                            .overflow_hidden()
                            .child(palette(swatch)),
                    ),
            );
        }
        let mut chips = row().gap(px(7.)).flex_wrap().w_full().flex_none();
        for (i, &color) in prefs.stops().iter().enumerate() {
            chips = chips.child(
                clickable(("vis-color", i), Cmd::Visual(Edit::Remove(i)), cx)
                    .debug_selector(move || format!("vis-color-{i}"))
                    .px(px(9.))
                    .gap(px(6.))
                    .h(px(32.))
                    .flex_none()
                    .bg(rgb(0x303030))
                    .hover(|s| s.bg(rgb(0x414141)))
                    .child(div().size(px(15.)).rounded_full().bg(rgb(color)))
                    .child(label(format!("#{color:06X}"), 13., INK))
                    .when(prefs.stops().len() > 1, |s| {
                        s.child(icon("close", 13., SUB))
                    }),
            );
        }
        let input = row()
            .bg(rgb(BG))
            .border_1()
            .border_color(rgb(0x505050))
            .h(px(36.))
            .px(px(10.))
            .w(px(if width < 550. { 108. } else { 132. }))
            .rounded(px(7.))
            .debug_selector(|| "vis-input".into())
            .child(self.color_input.clone());
        group = group.child(divider()).child(
            col()
                .py(px(14.))
                .gap(px(12.))
                .flex_none()
                .child(bold(tr::presets(), 14., INK))
                .child(presets)
                .child(
                    row()
                        .h(px(34.))
                        .justify_between()
                        .child(bold(tr::palette(prefs.stops().len(), STOPS), 14., INK))
                        .when(prefs.stops().len() > 1, |s| {
                            s.child(action_button(
                                "vis-reverse",
                                tr::reverse(),
                                Cmd::Visual(Edit::Reverse),
                                cx,
                            ))
                        }),
                )
                .child(chips)
                .child(
                    row()
                        .w_full()
                        .flex_wrap()
                        .gap(px(8.))
                        .child(input)
                        .child(
                            clickable("vis-add", Cmd::Visual(Edit::Add(true)), cx)
                                .debug_selector(|| "vis-add".into())
                                .h(px(34.))
                                .px(px(15.))
                                .flex_none()
                                .rounded_full()
                                .bg(rgb(INK))
                                .hover(|s| s.bg(rgb(0xe4e4e4)))
                                .child(bold(tr::add_color(), 13., SIDE)),
                        )
                        .child(action_button(
                            "vis-single",
                            tr::one_color(),
                            Cmd::Visual(Edit::Add(false)),
                            cx,
                        )),
                )
                .child(note(tr::hex_hint())),
        );
        group
    }
}

fn control(title: &'static str, choices: Div) -> Div {
    row()
        .w_full()
        .flex_none()
        .h(px(58.))
        .gap(px(12.))
        .justify_between()
        .child(label(title, 15., INK))
        .child(choices)
}

fn segments<const N: usize>(
    choices: [(&'static str, &'static str, Edit); N],
    cx: &Cx,
    selected: impl Fn(Edit) -> bool,
) -> Div {
    let mut group = row()
        .flex_none()
        .w(px(294.))
        .h(px(38.))
        .p(px(3.))
        .gap(px(2.))
        .rounded(px(9.))
        .bg(rgb(0x111111));
    for (id, name, edit) in choices {
        let active = selected(edit);
        group = group.child(
            clickable(id, Cmd::Visual(edit), cx)
                .debug_selector(move || id.into())
                .flex_1()
                .min_w_0()
                .h_full()
                .justify_center()
                .when(active, |s| s.bg(rgb(INK)))
                .hover(move |s| s.bg(rgb(if active { 0xe8e8e8 } else { 0x303030 })))
                .child(bold(name, 13., if active { SIDE } else { INK })),
        );
    }
    group
}

// A silent demonstration uses the player renderer directly. It never requests
// a PipeWire stream and never subscribes to audio or alters playback.
#[derive(Default)]
pub(crate) struct Preview {
    style: Style,
    clock: FrameClock,
    scheduled: bool,
    elapsed: Duration,
    last: Option<Instant>,
    paused: bool,
}

impl Preview {
    fn schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.scheduled || self.paused || self.style.mode == Mode::Off {
            return;
        }
        self.scheduled = true;
        let weak = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = weak.update(cx, |preview, cx| {
                preview.scheduled = false;
                if preview.paused || preview.style.mode == Mode::Off {
                    return;
                }
                let now = Instant::now();
                if preview.clock.due(now, preview.style.frame_rate()) {
                    if let Some(last) = preview.last.replace(now) {
                        preview.elapsed += now
                            .saturating_duration_since(last)
                            .min(Duration::from_millis(100));
                    }
                    // A rendered preview schedules the next tick. Hidden tabs stop here.
                    cx.notify();
                } else {
                    preview.schedule(window, cx);
                }
            });
        });
    }
}

fn demo_frame(t: f32) -> Frame {
    let mut frame = Frame {
        pulse: (1. - (t * 1.55).fract()).powi(5) * 0.82,
        ..Default::default()
    };
    for (i, level) in frame.levels.iter_mut().enumerate() {
        let x = i as f32 / (BANDS - 1) as f32;
        let band = (x * 9. - t * 1.7).sin() * 0.16 + (x * 19. + t * 2.7).cos() * 0.09;
        let ripple = (x * 77. + t * 5.).sin() * 0.08 + (x * 193. - t * 3.3).sin() * 0.055;
        *level = (0.36 + band + ripple + frame.pulse * 0.22 * (1. - x)).clamp(0.055, 0.82);
        frame.peaks[i] = *level + 0.055 + 0.028 * (x * 47. + t * 5.).sin();
    }
    for (i, y) in frame.wave.iter_mut().enumerate() {
        let x = i as f32 / (POINTS - 1) as f32;
        *y = ((x * 29. + t * 4.).sin() * 0.58
            + (x * 73. - t * 6.).cos() * 0.29
            + (x * 13. + t * 1.3).sin() * 0.12)
            * (0.72 + 0.28 * (x * 9. + t * 2.).cos());
    }
    frame
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.style;
        let enabled = style.mode != Mode::Off;
        self.schedule(window, cx);
        let paused = self.paused;
        let t = self.elapsed.as_secs_f32();
        let mut body = div()
            .size_full()
            .relative()
            .bg(rgb(SIDE))
            .overflow_hidden()
            .rounded(px(12.))
            .debug_selector(|| "vis-preview".into());
        if !enabled {
            return body.flex().items_center().justify_center().child(label(
                tr::visualizer_disabled(),
                14.,
                SUB,
            ));
        }
        body = body.child(
            canvas(
                |_, _, _| (),
                move |area, _, w, _| {
                    let frame = demo_frame(t);
                    paint(w, area, style, &frame);
                },
            )
            .absolute()
            .inset_0(),
        );
        body.child(
            row()
                .absolute()
                .top(px(10.))
                .left(px(14.))
                .right(px(12.))
                .justify_between()
                .child(
                    row()
                        .h(px(28.))
                        .gap(px(7.))
                        .rounded_full()
                        .bg(rgba(0x121212db))
                        .px(px(10.))
                        .child(div().size(px(6.)).rounded_full().bg(rgb(if paused {
                            SUB
                        } else {
                            GREEN
                        })))
                        .child(bold(tr::demo_fps(style.frame_rate()), 12., INK)),
                )
                .child(
                    row()
                        .id("preview-pause")
                        .debug_selector(|| "preview-pause".into())
                        .cursor_pointer()
                        .on_click(cx.listener(|preview, _, _, cx| {
                            preview.paused = !preview.paused;
                            preview.last = None;
                            cx.stop_propagation();
                            cx.notify();
                        }))
                        .tooltip(move |_, cx| {
                            cx.new(|_| {
                                Tip(if paused {
                                    tr::resume_demo()
                                } else {
                                    tr::pause_demo()
                                })
                            })
                            .into()
                        })
                        .size(px(32.))
                        .rounded_full()
                        .justify_center()
                        .bg(rgb(0x292929))
                        .hover(|s| s.bg(rgb(0x444444)))
                        .child(icon(if paused { "play" } else { "pause" }, 15., INK)),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{FrameClock, Instant, Settings, Style, demo_frame, parse_color, sample};
    use std::time::Duration;

    #[test]
    fn bass_glow_tracks_the_origin_of_each_mode() {
        use super::{Mode, pulse_bounds, trace_layers};
        use gpui::{Bounds, point, px, size};
        let area = Bounds::new(point(px(18.), px(750.)), size(px(1200.), px(82.)));
        for mode in [Mode::Spectrum, Mode::Contour, Mode::Mirror, Mode::Glow] {
            assert!(pulse_bounds(area, mode, 0.).is_none());
            let soft = pulse_bounds(area, mode, 0.25).unwrap();
            let strong = pulse_bounds(area, mode, 1.).unwrap();
            assert!(soft.size.height < strong.size.height);
            assert!(strong.top() >= area.top() && strong.bottom() <= area.bottom());
            for glow in [soft, strong] {
                if matches!(mode, Mode::Spectrum | Mode::Contour) {
                    assert_eq!(glow.bottom(), area.bottom());
                } else {
                    assert_eq!(glow.center(), area.center());
                }
            }
        }
        assert!(pulse_bounds(area, Mode::Off, 1.).is_none());
        assert!(pulse_bounds(area, Mode::Wave, 1.).is_none());
        let quiet = trace_layers(Mode::Wave, 0.);
        assert_eq!(trace_layers(Mode::Contour, 1.), quiet);
        for ((w, a), (hit_w, hit_a)) in quiet.into_iter().zip(trace_layers(Mode::Wave, 1.)) {
            assert!(hit_w > w && hit_a > a);
        }
    }

    #[test]
    fn density_retains_peaks_and_interpolates_between_bands() {
        use super::{BANDS, bar};
        use crate::visualizer::{MAX_BARS, MIN_BARS};
        let old: Settings = serde_json::from_str(r#"{"visualizer":{"fps":120}}"#).unwrap();
        assert_eq!(old.visualizer.bar_count() as usize, BANDS);
        let mut levels = [0.; BANDS];
        levels[BANDS / 2] = 1.;
        for count in MIN_BARS..=MAX_BARS {
            let value = f32::from(count - MIN_BARS) / f32::from(MAX_BARS - MIN_BARS);
            assert_eq!(Style::bars_from_fraction(value), count);
            let count = usize::from(count);
            let output: Vec<_> = (0..count).map(|i| bar(&levels, i, count)).collect();
            if count <= BANDS {
                assert_eq!(output.iter().sum::<f32>(), 1.);
            } else {
                assert!(output.iter().any(|&v| v > 0. && v < 1.));
                assert!(output.iter().all(|v| (0.0..=1.0).contains(v)));
            }
        }
    }

    #[test]
    fn demo_animates_with_bounded_levels() {
        let start = demo_frame(0.);
        let next = demo_frame(0.25);
        assert_ne!(start.wave, next.wave);
        assert_ne!(start.levels, next.levels);
        assert!(start.pulse > next.pulse);
        for i in 0..120 {
            let frame = demo_frame(i as f32 / 30.);
            assert!(frame.wave.iter().all(|v| v.abs() <= 1.));
            for (&level, peak) in frame.levels.iter().zip(frame.peaks) {
                assert!(0. < level && level < peak && peak <= 1.);
            }
        }
    }

    #[gpui::test]
    fn settings_preview_is_pinned_and_pauses_independently(cx: &mut gpui::TestAppContext) {
        use crate::{Page, Player, Spot, ui::SettingsTab, visualizer::Mode};
        use gpui::{Modifiers, ScrollDelta, ScrollWheelEvent, point, px, size};
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut s = Spot::new(w, cx, Player::demo());
            s.page = Page::Settings;
            s.player.prefs.settings.visualizer.cover = false;
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        let click = |cx: &mut gpui::VisualTestContext, id: &'static str| {
            let position = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(position, Modifiers::default());
            cx.run_until_parked();
        };
        click(cx, "settings-visualizer");
        let playing = spot.read_with(cx, |s, _| s.player.playing);
        click(cx, "preview-pause");
        spot.read_with(cx, |s, cx| {
            assert!(s.preview.read(cx).paused);
            assert_eq!(s.player.playing, playing);
        });
        click(cx, "vis-bars-192");
        click(cx, "bars-inc");
        click(cx, "vis-mirror");
        spot.read_with(cx, |s, cx| {
            let style = s.preview.read(cx).style;
            assert_eq!(style.mode, Mode::Mirror);
            assert_eq!(style.bar_count(), 193);
            assert_eq!(style.frame_rate(), 60);
        });
        click(cx, "vis-bars-slider");
        assert_eq!(
            spot.read_with(cx, |s, cx| s.preview.read(cx).style.bar_count()),
            132
        );
        let colors_top = cx.debug_bounds("vis-art").unwrap().top();
        for (id, mode) in [
            ("vis-contour", Mode::Contour),
            ("vis-glow", Mode::Glow),
            ("vis-wave", Mode::Wave),
        ] {
            click(cx, id);
            assert_eq!(
                spot.read_with(cx, |s, cx| s.preview.read(cx).style.mode),
                mode
            );
            assert!(cx.debug_bounds("vis-art").unwrap().top() < colors_top);
        }
        click(cx, "vis-bars");
        assert_eq!(
            spot.read_with(cx, |s, cx| s.preview.read(cx).style.bar_count()),
            132
        );
        cx.simulate_resize(size(px(760.), px(490.)));
        let preview = cx.debug_bounds("vis-preview").unwrap();
        let mode = cx.debug_bounds("vis-wave").unwrap();
        assert!(mode.top() > preview.bottom() && mode.right() <= preview.right());
        cx.simulate_event(ScrollWheelEvent {
            position: mode.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-240.))),
            ..Default::default()
        });
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("vis-preview").unwrap(), preview);
        assert!(cx.debug_bounds("vis-wave").unwrap().top() < mode.top());
        click(cx, "settings-keyboard");
        assert_eq!(
            spot.read_with(cx, |s, _| s.settings_tab),
            SettingsTab::Keyboard
        );
        assert!(cx.debug_bounds("settings-shortcuts").is_some());
        spot.update(cx, |s, cx| {
            s.player.prefs.settings.visualizer.mode = Mode::Off;
            cx.notify();
        });
        click(cx, "settings-visualizer");
        assert_eq!(
            spot.read_with(cx, |s, cx| s.preview.read(cx).style.mode),
            Mode::Off
        );
        assert!(cx.debug_bounds("vis-off").is_some());

        click(cx, "settings-general");
        assert!(cx.debug_bounds("dense-setting").is_some());
    }

    #[test]
    fn every_fps_setting_round_trips_and_older_settings_default_to_60() {
        let old: Settings = serde_json::from_str(r#"{"visualizer":{"cover":false}}"#).unwrap();
        assert_eq!(old.visualizer.frame_rate(), 60);
        let mut settings = Settings::default();
        for fps in 15..=240 {
            let percent = f32::from(fps - 15) / 225.;
            assert_eq!(Style::from_fraction(percent), fps);
            settings.visualizer.fps = fps;
            let stored = serde_json::to_value(&settings).unwrap();
            let restored: Settings = serde_json::from_value(stored).unwrap();
            assert_eq!(restored.visualizer.frame_rate(), fps);
        }
        assert_eq!(Style::from_fraction(-1.), 15);
        assert_eq!(Style::from_fraction(2.), 240);
    }

    #[test]
    fn frame_limit_tracks_refresh_without_cumulative_rounding() {
        let start = Instant::now();
        for (rate, display) in [
            (15, 60),
            (60, 144),
            (73, 120),
            (144, 240),
            (240, 240),
            (240, 60),
        ] {
            let mut clock = FrameClock::default();
            let frames = (0..display * 5)
                .filter(|tick| {
                    let now =
                        start + Duration::from_secs_f64(f64::from(*tick) / f64::from(display));
                    clock.due(now, rate)
                })
                .count();
            assert_eq!(frames, usize::from(rate.min(display)) * 5);
            let resumed = start + Duration::from_secs(60);
            assert!(clock.due(resumed, rate));
            assert!(!clock.due(resumed, rate));
        }
    }

    #[test]
    fn exact_colors_and_multiple_stops_survive_settings_reload() {
        assert_eq!(parse_color(" #abcDEF "), Some(0xabcdef));
        assert_eq!(parse_color("12345"), None);
        assert_eq!(parse_color("#12GG01"), None);
        let mut settings = Settings::default();
        settings.visualizer.set(&[0xff0000, 0x00ff00, 0x0000ff]);
        let result: Settings =
            serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap();
        assert_eq!(result.visualizer, settings.visualizer);
        let stops = result.visualizer.stops();
        assert_eq!(sample(stops, 0.), 0xff0000);
        assert_eq!(sample(stops, 0.5), 0x00ff00);
        assert_eq!(sample(stops, 1.), 0x0000ff);
        assert_eq!(sample(stops, 0.25), 0x7f7f00);
        assert_eq!(sample(&[0x886699], 0.7), 0x886699);
    }
}
