use super::*;
use account::LyricColors;
use std::time::Instant;

fn mix(a: u32, b: u32, t: f32) -> u32 {
    u32::from(rgb(a).blend(Rgba { a: t, ..rgb(b) })) >> 8
}

fn progress(start: Instant, now: Instant, ms: f32) -> f32 {
    let fraction = (now.duration_since(start).as_secs_f32() * 1000. / ms).min(1.);
    1. - (1. - fraction).powi(2)
}

fn luminance(color: u32) -> f32 {
    let c = rgb(color);
    let [r, g, b] = [c.r, c.g, c.b].map(|v| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

#[derive(Clone, Copy)]
pub(super) struct Theme {
    pub background: u32,
    pub active: u32,
    upcoming: u32,
    past: u32,
}
impl Theme {
    fn new(background: u32, colors: Option<LyricColors>) -> Self {
        let light = luminance(background);
        let contrast = |color: u32| {
            let other = luminance(color);
            (light.max(other) + 0.05) / (light.min(other) + 0.05)
        };
        let active = colors
            .and_then(|c| c.highlight)
            .filter(|&c| contrast(c) >= 3.)
            .unwrap_or(if light > 0.18 { 0 } else { INK });
        let upcoming = colors
            .and_then(|c| c.text)
            .filter(|&c| contrast(c) >= 2. && c != active)
            .unwrap_or_else(|| mix(background, active, 0.58));
        Self {
            background,
            active,
            upcoming,
            past: mix(background, active, 0.7),
        }
    }

    fn line(self, i: usize, active: Option<usize>) -> u32 {
        match active {
            Some(n) if n == i => self.active,
            Some(n) if n > i => self.past,
            _ => self.upcoming,
        }
    }
}

const PREVIEW_ROWS: usize = 3;
const PREVIEW_INSET: f32 = 16.;

struct PreviewMotion {
    current: Option<usize>,
    previous: Option<usize>,
    from: f32,
    start: Instant,
}

impl PreviewMotion {
    fn top(current: Option<usize>, count: usize) -> f32 {
        current
            .unwrap_or(0)
            .saturating_sub(1)
            .min(count.saturating_sub(PREVIEW_ROWS)) as f32
    }

    // Work in rows so a resize during a transition preserves its progress.
    fn frame(&mut self, current: Option<usize>, count: usize, now: Instant) -> (f32, f32) {
        let t = progress(self.start, now, 300.);
        let end = Self::top(self.current, count);
        let offset = self.from + (end - self.from) * t;
        if self.current == current {
            return (offset, t);
        }
        let target = Self::top(current, count);
        let skip = self.current.unwrap_or(0).abs_diff(current.unwrap_or(0)) > 1;
        self.previous = self.current;
        self.current = current;
        self.start = now;
        // Seeking across a verse should never scroll through unrelated lines.
        self.from = if skip { target } else { offset };
        (self.from, 0.)
    }
}

// GPUI's multiline ellipsis budgets twice the width, even if a word
// wraps early. Fit the second line to the actual space left after wrapping.
fn preview_text(text: &str, width: f32, size: f32, window: &Window) -> SharedString {
    if text.trim().is_empty() {
        return "♪".into();
    }
    let text: SharedString = text.replace(['\r', '\n'], " ").into();
    let mut run = window.text_style().to_run(text.len());
    run.font = font("Inter");
    run.font.weight = FontWeight::BOLD;
    let width = (width - 4. * PREVIEW_INSET).floor();
    if let Ok(lines) =
        window
            .text_system()
            .shape_text(text.clone(), px(size), &[run], Some(px(width)), Some(3))
        && let Some(line) = lines.first()
        && let [first, ..] = line.wrap_boundaries()
    {
        let split = line.runs()[first.run_ix].glyphs[first.glyph_ix].index;
        let last = single_line_weight(&text[split..], width, size, FontWeight::BOLD, window);
        return format!("{}\n{last}", text[..split].trim_end()).into();
    }
    text
}

fn preview_card(width: f32) -> (Div, f32, f32) {
    let font = (width * 0.057).clamp(15., 20.);
    let row_height = (font * 1.25).ceil() * 2. + 4.;
    let card = col()
        .debug_selector(|| "preview-card".into())
        .mx(px(PREVIEW_INSET))
        .mb(px(16.))
        .rounded(px(8.))
        .p(px(PREVIEW_INSET))
        .pt(px(10.))
        .gap(px(9.))
        .flex_none();
    (card, font, row_height)
}

pub(super) fn preview_loading(width: f32) -> Div {
    let (card, _, height) = preview_card(width);
    card.bg(rgb(0x202020))
        .child(row().h(px(32.)).child(skeleton::line(0.5, 15.)))
        .child(col().children(
            [0.85, 0.65, 0.75].map(|w| row().h(px(height)).child(skeleton::line(w, 16.))),
        ))
}

impl LyricMotion {
    pub(super) fn preview(
        &mut self,
        words: &account::Words,
        current: Option<usize>,
        cover: Option<u32>,
        width: f32,
        window: &mut Window,
        cx: &Cx,
    ) -> Div {
        let bg = words
            .colors
            .map(|c| c.background)
            .or_else(|| cover.map(|c| c >> 8))
            .unwrap_or(0x314453);
        let theme = Theme::new(bg, words.colors);
        let (card, font, height) = preview_card(width);
        let count = words.lines.len();
        let now = Instant::now();
        let motion = self.preview.get_or_insert_with(|| PreviewMotion {
            current,
            previous: current,
            from: PreviewMotion::top(current, count),
            start: now,
        });
        let (offset, fade) = motion.frame(current, count, now);
        if fade < 1. && motion.previous != current {
            window.request_animation_frame();
        }
        let mut body = clickable("preview-text", Cmd::Lyrics, cx)
            .debug_selector(|| "preview-text".into())
            .relative()
            .w_full()
            .h(px(height * PREVIEW_ROWS as f32))
            .overflow_hidden();
        // Only the entering and leaving rows extend beyond the clipped viewport.
        let first = offset.floor() as usize;
        let end = (offset.ceil() as usize + PREVIEW_ROWS).min(count);
        for i in first..end {
            let text = &words.lines[i].1;
            let y = i as f32 - offset;
            let opacity = (y + 1.).min(PREVIEW_ROWS as f32 - y).clamp(0., 1.);
            let color = if !words.synced {
                theme.active
            } else if fade < 1. {
                mix(theme.line(i, motion.previous), theme.line(i, current), fade)
            } else {
                theme.line(i, current)
            };
            body = body.child(
                at(y * height, height)
                    .flex()
                    .items_center()
                    .opacity(opacity)
                    .child(
                        div()
                            .debug_selector(move || format!("preview-line-{i}"))
                            .w_full()
                            .text_size(px(font))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(color))
                            .line_height(px((font * 1.25).ceil()))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(preview_text(text, width, font, window)),
                    ),
            );
        }
        card.bg(rgb(bg))
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .child(bold(tr::lyrics(), 15., theme.active))
                    .child(
                        button(
                            "expand-preview",
                            "open-panel",
                            16.,
                            theme.active,
                            Cmd::SideLyrics,
                            cx,
                        )
                        .rounded_full()
                        .debug_selector(|| "expand-preview".into())
                        .tooltip(|_, cx| cx.new(|_| Tip(tr::expand_lyrics())).into()),
                    ),
            )
            .child(body)
    }
}

#[derive(Default)]
pub(crate) struct LyricMotion {
    preview: Option<PreviewMotion>,
    background: Option<(u32, u32, Instant)>,
    scroll: ScrollHandle,
    pub(crate) paused: bool,
    transition: Option<(Option<usize>, Instant)>,
    slide: Option<(f32, f32, Instant)>,
}

impl LyricMotion {
    pub fn reset_lines(&mut self) {
        self.preview = None;
        self.scroll = ScrollHandle::new();
        self.transition = None;
        self.resume();
    }

    pub fn resume(&mut self) {
        self.paused = false;
        self.slide = None;
    }

    fn background(&mut self, target: u32, now: Instant) -> (u32, bool) {
        let (from, to, start) = *self.background.get_or_insert((target, target, now));
        let t = progress(start, now, 250.);
        let current = mix(from, to, t);
        if target != to {
            self.background = Some((current, target, now));
            (current, true)
        } else {
            (current, from != to && t < 1.)
        }
    }

    pub(super) fn theme(
        &mut self,
        colors: Option<LyricColors>,
        cover: Option<u32>,
        window: &mut Window,
    ) -> Theme {
        let target = colors
            .map(|c| c.background)
            .or_else(|| cover.map(|c| c >> 8))
            .unwrap_or(BG);
        let (background, moving) = self.background(target, Instant::now());
        if moving {
            window.request_animation_frame();
        }
        Theme::new(background, colors)
    }

    // GPUI measures wrapped lines during layout. Use those heights rather than
    // assuming a fixed number of lines between the singer and the top edge.
    fn follow(&mut self, index: usize, now: Instant, window: &mut Window) {
        let Some(line) = self.scroll.bounds_for_item(index) else {
            window.request_animation_frame();
            return;
        };
        let bounds = self.scroll.bounds();
        let target = f32::from(bounds.top() + bounds.size.height * 0.38 - line.center().y)
            .clamp(-f32::from(self.scroll.max_offset().height), 0.);
        let y = f32::from(self.scroll.offset().y);
        if self.slide.is_none_or(|(_, end, _)| end != target) {
            self.slide = Some((y, target, now));
        }
        let (start, end, time) = self.slide.unwrap();
        let t = progress(time, now, 340.);
        if start != end && t < 1. {
            window.request_animation_frame();
        }
        self.scroll
            .set_offset(point(px(0.), px(start + (end - start) * t)));
    }
}

impl Spot {
    pub(super) fn lyric_lines(
        &mut self,
        view: Div,
        theme: Theme,
        width: f32,
        h: f32,
        window: &mut Window,
        cx: &Cx,
    ) -> Div {
        let l = self.live.as_mut().unwrap();
        let words = l.words.as_ref().unwrap();
        let index = l.current_line(&self.player);
        let motion = &mut self.lyric_motion;
        let now = Instant::now();
        if l.last_line != index {
            motion.transition = Some((l.last_line, now));
            l.last_line = index;
        }
        let (previous, fade) = motion
            .transition
            .map(|(old, start)| (old, progress(start, now, 100.)))
            .unwrap_or((index, 1.));
        if fade < 1. {
            window.request_animation_frame();
        }
        let auto = words.synced && !self.player.prefs.settings.manual_lyrics;
        if auto && !motion.paused {
            motion.follow(index.unwrap_or(0), now, window);
        }
        let font = if !l.full_lyrics {
            (width * 0.063).clamp(17., 23.)
        } else {
            (width * 0.035).clamp(23., 38.)
        };
        let mut list = col()
            .id("lyric-lines")
            .track_scroll(&motion.scroll)
            .overflow_y_scroll()
            .min_h_0()
            .flex_1()
            .px(px((width * 0.095).min(130.)))
            .pt(px(16.))
            .pb(px(h * 0.55))
            .when(auto, |list| {
                list.on_scroll_wheel(cx.listener(|s, _: &ScrollWheelEvent, _, cx| {
                    s.lyric_motion.paused = true;
                    cx.notify();
                }))
            });
        for (i, (ms, line)) in words.lines.iter().enumerate() {
            let color = if !words.synced {
                theme.active
            } else if fade < 1. {
                mix(theme.line(i, previous), theme.line(i, index), fade)
            } else {
                theme.line(i, index)
            };
            let text = div()
                .w_full()
                .py(px(font * 0.29))
                .text_size(px(font))
                .line_height(px(font * 1.28))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(color))
                .whitespace_normal()
                .child(if line.is_empty() {
                    "♪".to_owned()
                } else {
                    line.clone()
                });
            list = if words.synced {
                list.child(
                    clickable(("line", i), Cmd::SeekMs(*ms), cx)
                        .debug_selector(|| format!("lyric-{i}"))
                        .flex_none()
                        .w_full()
                        .child(text.hover_underline(Some(theme.active))),
                )
            } else {
                list.child(text.flex_none())
            };
        }
        let edge = theme.background << 8;
        view.child(list)
            .when(motion.scroll.offset().y < px(-2.), |v| {
                v.child(at(58., 38.).child(gradient(180., edge | 255, edge)))
            })
            .child(at(h - 86., 38.).child(gradient(180., edge, edge | 255)))
            .child(
                row()
                    .h(px(48.))
                    .flex_none()
                    .px(px(16.))
                    .gap(px(8.))
                    .child(
                        label(words.provider.clone(), 12., theme.active)
                            .min_w_0()
                            .flex_1(),
                    )
                    .when(auto && motion.paused, |row| {
                        row.child(resume_button(cx, theme))
                    }),
            )
    }
}

fn resume_button(cx: &Cx, theme: Theme) -> Stateful<Div> {
    row()
        .id("resume-lyrics")
        .debug_selector(|| "resume-lyrics".into())
        .rounded_full()
        .px(px(14.))
        .py(px(7.))
        .bg(rgb(theme.active))
        .cursor_pointer()
        .hover(|s| s.opacity(0.9))
        .child(bold(tr::current_line(), 13., theme.background))
        .on_click(cx.listener(|s, _, _, cx| {
            s.lyric_motion.resume();
            cx.notify();
        }))
}

#[cfg(test)]
mod tests {
    use super::{Duration, INK, Instant, LyricColors, LyricMotion, PreviewMotion, Theme};

    #[test]
    fn preview_scroll_is_continuous_and_skips_distant_seeks() {
        let start = Instant::now();
        let mut motion = PreviewMotion {
            current: Some(1),
            previous: Some(1),
            from: 0.,
            start,
        };
        assert_eq!(motion.frame(Some(2), 12, start), (0., 0.));
        let mid = start + Duration::from_millis(150);
        let (offset, fade) = motion.frame(Some(2), 12, mid);
        assert!(offset > 0. && offset < 1. && fade > 0. && fade < 1.);
        assert_eq!(motion.frame(Some(3), 12, mid), (offset, 0.));
        let after = mid + Duration::from_millis(310);
        assert_eq!(motion.frame(Some(3), 12, after), (2., 1.));
        assert_eq!(motion.frame(Some(11), 12, after).0, 9.);
        assert_eq!(motion.frame(None, 12, after).0, 0.);
        assert_eq!(PreviewMotion::top(Some(1), 2), 0.);
    }

    #[test]
    fn palette_preserves_contrast_and_retargets_without_flashing() {
        let mut motion = LyricMotion::default();
        let start = Instant::now();
        assert_eq!(motion.background(0x941138, start), (0x941138, false));
        assert_eq!(motion.background(0x175fa1, start), (0x941138, true));
        let mid = start + Duration::from_millis(100);
        let (between, moving) = motion.background(0x175fa1, mid);
        assert!(moving && between != 0x941138 && between != 0x175fa1);
        assert_eq!(motion.background(0xfcda75, mid), (between, true));
        assert_eq!(
            motion.background(0xfcda75, mid + Duration::from_millis(250)),
            (0xfcda75, false)
        );
        let light = Theme::new(
            0xfcda75,
            Some(LyricColors {
                background: 0xfcda75,
                text: Some(0x403010),
                highlight: Some(INK),
            }),
        );
        assert_eq!(light.active, 0);
        assert_eq!(light.upcoming, 0x403010);
        let dark = Theme::new(0x101010, None);
        assert_eq!(dark.active, INK);
        assert_ne!(dark.past, dark.upcoming);
    }
}
