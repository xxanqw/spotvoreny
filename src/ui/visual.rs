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

    pub(super) fn visual_settings(&self, window: &mut Window, cx: &mut Cx) -> Div {
        let prefs = self.player.prefs.settings.visualizer;
        let style = self.visual_style(window, cx);
        let choice = |id: &'static str, name: &str, on, edit| {
            pill(id, name, on, Cmd::Visual(edit), cx).debug_selector(move || id.into())
        };
        let mut modes = row().gap(px(7.)).flex_none();
        for (id, name, mode) in [
            ("vis-off", "Вимк.", Mode::Off),
            ("vis-bars", "Спектр", Mode::Spectrum),
            ("vis-wave", "Хвиля", Mode::Wave),
        ] {
            modes = modes.child(choice(id, name, prefs.mode == mode, Edit::Mode(mode)));
        }
        let mut body = col().flex_none().gap(px(12.)).child(modes);
        if prefs.mode == Mode::Off {
            return body;
        }
        let fps = self.visual_fps();
        let percent = f32::from(fps - visualizer::MIN_FPS)
            / f32::from(visualizer::MAX_FPS - visualizer::MIN_FPS);
        let dragging = self.slider.as_ref().is_some_and(|d| d.kind == Slider::Fps);
        let mut rates = row().flex_wrap().gap(px(7.)).flex_none();
        for rate in [15, 30, 60, 90, 120, 144, 165, 240] {
            rates = rates.child(
                pill(
                    ("vis-fps", rate as usize),
                    &rate.to_string(),
                    fps == rate,
                    Cmd::Visual(Edit::Fps(rate)),
                    cx,
                )
                .debug_selector(move || format!("vis-fps-{rate}")),
            );
        }
        let step = |id: &'static str, increment: i16, text: &str| {
            let value = fps
                .saturating_add_signed(increment)
                .clamp(visualizer::MIN_FPS, visualizer::MAX_FPS);
            clickable(id, Cmd::Visual(Edit::Fps(value)), cx)
                .debug_selector(|| id.into())
                .size(px(28.))
                .flex_none()
                .justify_center()
                .rounded_full()
                .bg(rgb(0x282828))
                .hover(|s| s.bg(rgb(0x404040)))
                .child(bold(
                    text.to_owned(),
                    17.,
                    if value == fps { SUB } else { INK },
                ))
        };
        body = body
            .child(
                row()
                    .gap(px(12.))
                    .flex_none()
                    .child(bold(format!("{fps} FPS"), 14., INK).w(px(66.)).flex_none())
                    .child(step("fps-dec", -1, "−"))
                    .child(slider(Slider::Fps, percent, dragging, cx))
                    .child(step("fps-inc", 1, "+")),
            )
            .child(rates);
        let mut levels = row().flex_none().gap(px(7.));
        for (id, name, value) in [
            ("vis-low", "М’яко", 1),
            ("vis-normal", "Звичайно", 2),
            ("vis-high", "Яскраво", 3),
        ] {
            levels = levels.child(choice(
                id,
                name,
                prefs.strength == value,
                Edit::Strength(value),
            ));
        }
        body = body
            .child(levels)
            .child(
                row()
                    .gap(px(7.))
                    .flex_none()
                    .child(choice(
                        "vis-art",
                        "З обкладинки",
                        prefs.cover,
                        Edit::Cover(true),
                    ))
                    .child(choice(
                        "vis-custom",
                        "Власні кольори",
                        !prefs.cover,
                        Edit::Cover(false),
                    )),
            )
            .child(
                div()
                    .w_full()
                    .h(px(14.))
                    .rounded(px(7.))
                    .overflow_hidden()
                    .child(palette(style)),
            );
        if !prefs.cover {
            let mut presets = row().gap(px(8.)).flex_none();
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
                presets = presets.child(
                    clickable(("palette", i), Cmd::Visual(Edit::Palette(colors)), cx)
                        .flex_1()
                        .h(px(28.))
                        .overflow_hidden()
                        .child(palette(swatch)),
                );
            }
            let mut chips = row().gap(px(6.)).flex_wrap();
            for (i, &color) in prefs.stops().iter().enumerate() {
                chips = chips.child(
                    clickable(("vis-color", i), Cmd::Visual(Edit::Remove(i)), cx)
                        .px(px(9.))
                        .gap(px(6.))
                        .h(px(31.))
                        .bg(rgb(0x282828))
                        .hover(|s| s.bg(rgb(0x383838)))
                        .child(div().size(px(15.)).rounded_full().bg(rgb(color)))
                        .child(label(format!("#{:06X}", color), 13., INK))
                        .when(prefs.stops().len() > 1, |s| {
                            s.child(icon("close", 13., SUB))
                        }),
                );
            }
            body = body
                .child(presets)
                .child(chips)
                .child(
                    row()
                        .gap(px(7.))
                        .flex_wrap()
                        .child(
                            row()
                                .bg(rgb(0x282828))
                                .h(px(35.))
                                .px(px(10.))
                                .w(px(115.))
                                .rounded(px(6.))
                                .child(self.color_input.clone()),
                        )
                        .child(choice("vis-single", "Один колір", false, Edit::Add(false)))
                        .child(choice("vis-add", "+ Додати", true, Edit::Add(true)))
                        .when(prefs.stops().len() > 1, |r| {
                            r.child(choice("vis-reverse", "Розвернути", false, Edit::Reverse))
                        }),
                )
                .child(
                    label(
                        "Введи HEX-код. Додай до 8 кольорів для градієнта.",
                        13.,
                        SUB,
                    )
                    .whitespace_normal(),
                );
        }
        body.child(
            label(
                "Візуалізатор працює з локальним звуком Soloist через PipeWire.",
                13.,
                SUB,
            )
            .whitespace_normal(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{FrameClock, Instant, Settings, Style, parse_color, sample};
    use std::time::Duration;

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
