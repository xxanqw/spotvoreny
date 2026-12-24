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
                        frame.analyse(&signal.samples, elapsed);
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
                move |area, _, w, _| paint(w, area, style, &frame),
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

fn paint(w: &mut Window, area: Bounds<Pixels>, style: Style, frame: &Frame) {
    let strength = match style.strength {
        1 => 0.62,
        3 => 1.5,
        _ => 1.,
    };
    let stops = style.stops();
    if frame.pulse > 0.01 && style.mode != Mode::Off {
        let height = area.size.height * (0.32 + 0.55 * frame.pulse);
        let glow = Bounds::new(
            point(area.left(), area.bottom() - height),
            size(area.size.width, height),
        );
        paint_palette(w, glow, stops, 0.56 * strength * frame.pulse);

        // Two vertical fades give a quadratic falloff over the black footer.
        // Paint before both visualizers so the trace and controls stay crisp.
        for _ in 0..2 {
            w.paint_quad(fill(
                glow,
                linear_gradient(
                    180.,
                    linear_color_stop(rgb(SIDE), 0.),
                    linear_color_stop(tint(SIDE, 0.), 1.),
                ),
            ));
        }
    }
    match style.mode {
        Mode::Off => {}
        Mode::Spectrum => {
            let stride = area.size.width / BANDS as f32;
            let height = area.size.height * 0.88;
            for (i, &level) in frame.levels.iter().enumerate() {
                if frame.peaks[i] < 0.004 {
                    continue;
                }
                let color = sample(stops, i as f32 / (BANDS - 1) as f32);
                let x = area.left() + stride * i as f32 + px(1.);
                let top = area.bottom() - height * level;
                let width = stride - px(2.);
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
                            point(x - px(1.), top - px(4.)),
                            size(stride, height * level + px(4.)),
                        ),
                        tint(color, 0.05 * strength),
                    ));
                }
                let y = area.bottom() - height * frame.peaks[i] - px(3.);
                w.paint_quad(fill(
                    Bounds::new(point(x, y), size(width, px(2.))),
                    tint(color, 0.58 * strength),
                ));
            }
        }
        Mode::Wave => {
            if frame.wave.iter().all(|v| v.abs() < 0.001) {
                return;
            }
            let segments = (stops.len() - 1).max(1);
            let pos = |i: usize| {
                point(
                    area.left() + area.size.width * (i as f32 / (POINTS - 1) as f32),
                    area.center().y + area.size.height * (frame.wave[i] * 0.37),
                )
            };
            for part in 0..segments {
                let first = part * (POINTS - 1) / segments;
                let last = (part + 1) * (POINTS - 1) / segments;
                for (width, alpha) in [(9., 0.07), (4., 0.13), (1.6, 0.57)] {
                    let mut line = PathBuilder::stroke(px(width));
                    line.move_to(pos(first));
                    for i in first + 1..=last {
                        line.line_to(pos(i));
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
            Edit::Strength(value) => style.strength = value,
            Edit::Cover(use_cover) => style.cover = use_cover,
            Edit::Palette(colors) => style.set(colors),
            Edit::Add(append) => {
                let Some(color) = parse_color(&self.color_input.read(cx).content) else {
                    self.message("Введи колір у форматі #RRGGBB");
                    return;
                };
                if append {
                    if count >= STOPS {
                        self.message("У градієнті може бути до 8 кольорів");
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
        let mode = segments(
            [
                ("vis-off", "Вимк.", Edit::Mode(Mode::Off)),
                ("vis-bars", "Спектр", Edit::Mode(Mode::Spectrum)),
                ("vis-wave", "Хвиля", Edit::Mode(Mode::Wave)),
            ],
            cx,
            |edit| matches!(edit,Edit::Mode(m) if m==prefs.mode),
        );
        let enabled = prefs.mode != Mode::Off;
        let basic = card().child(control("Режим", mode)).when(enabled, |s| {
            s.child(divider()).child(control(
                "Яскравість",
                segments(
                    [
                        ("vis-low", "М’яко", Edit::Strength(1)),
                        ("vis-normal", "Звичайно", Edit::Strength(2)),
                        ("vis-high", "Яскраво", Edit::Strength(3)),
                    ],
                    cx,
                    |edit| matches!(edit,Edit::Strength(v) if v==prefs.strength),
                ),
            ))
        });
        let mut body = col().w_full().flex_none().gap(px(14.)).child(basic);
        if enabled {
            body = body
                .child(self.color_settings(prefs, width, cx))
                .child(self.rate_settings(cx));
        }
        body.child(
            note("У плеєрі візуалізатор реагує на локальний звук Soloist через PipeWire.")
                .px(px(4.)),
        )
    }

    fn rate_settings(&self, cx: &Cx) -> Div {
        let fps = self.visual_fps();
        let percent = f32::from(fps - visualizer::MIN_FPS)
            / f32::from(visualizer::MAX_FPS - visualizer::MIN_FPS);
        let dragging = self.slider.as_ref().is_some_and(|d| d.kind == Slider::Fps);
        let step = |id: &'static str, increment: i16, text: &'static str| {
            let value = fps
                .saturating_add_signed(increment)
                .clamp(visualizer::MIN_FPS, visualizer::MAX_FPS);
            clickable(id, Cmd::Visual(Edit::Fps(value)), cx)
                .debug_selector(move || id.into())
                .size(px(30.))
                .flex_none()
                .justify_center()
                .rounded_full()
                .bg(rgb(0x303030))
                .hover(|s| s.bg(rgb(0x444444)))
                .child(bold(text, 17., if value == fps { SUB } else { INK }))
        };
        let mut rates = row().w_full().flex_none().gap(px(6.)).mb(px(11.));
        for rate in [15, 30, 60, 90, 120, 144, 165, 240] {
            let active = fps == rate;
            rates = rates.child(
                clickable(("vis-fps", rate as usize), Cmd::Visual(Edit::Fps(rate)), cx)
                    .debug_selector(move || format!("vis-fps-{rate}"))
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
                    .child(bold("Частота кадрів", 16., INK))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(step("fps-dec", -1, "−"))
                            .child(
                                bold(format!("{fps} FPS"), 14., INK)
                                    .w(px(70.))
                                    .text_center()
                                    .debug_selector(|| "fps-value".into()),
                            )
                            .child(step("fps-inc", 1, "+")),
                    ),
            )
            .child(
                row()
                    .h(px(42.))
                    .px(px(6.))
                    .child(slider(Slider::Fps, percent, dragging, cx)),
            )
            .child(rates)
    }

    fn color_settings(&self, prefs: Style, width: f32, cx: &Cx) -> Div {
        use settings::{action_button, card, divider, note};
        let source = segments(
            [
                ("vis-art", "З обкладинки", Edit::Cover(true)),
                ("vis-custom", "Власні кольори", Edit::Cover(false)),
            ],
            cx,
            |edit| matches!(edit,Edit::Cover(v) if v==prefs.cover),
        );
        let mut group = card().child(control("Кольори", source));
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
                .child(bold("Готові градієнти", 14., INK))
                .child(presets)
                .child(
                    row()
                        .h(px(34.))
                        .justify_between()
                        .child(bold(
                            format!("Палітра · {} з {STOPS}", prefs.stops().len()),
                            14.,
                            INK,
                        ))
                        .when(prefs.stops().len() > 1, |s| {
                            s.child(action_button(
                                "vis-reverse",
                                "Розвернути",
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
                                .child(bold("+ Додати", 13., SIDE)),
                        )
                        .child(action_button(
                            "vis-single",
                            "Один колір",
                            Cmd::Visual(Edit::Add(false)),
                            cx,
                        )),
                )
                .child(note(
                    "Введи HEX-код. «Один колір» замінить ним усю палітру.",
                )),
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
                "Візуалізатор вимкнено",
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
                        .child(bold(format!("Демо · {} FPS", style.frame_rate()), 12., INK)),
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
                                    "Продовжити демо"
                                } else {
                                    "Призупинити демо"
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
    fn demo_animates_both_modes_with_bounded_levels() {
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
            let stored = serde_json::to_value(settings).unwrap();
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
            serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
        assert_eq!(result.visualizer, settings.visualizer);
        let stops = result.visualizer.stops();
        assert_eq!(sample(stops, 0.), 0xff0000);
        assert_eq!(sample(stops, 0.5), 0x00ff00);
        assert_eq!(sample(stops, 1.), 0x0000ff);
        assert_eq!(sample(stops, 0.25), 0x7f7f00);
        assert_eq!(sample(&[0x886699], 0.7), 0x886699);
    }
}
