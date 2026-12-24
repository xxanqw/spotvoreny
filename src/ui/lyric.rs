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

pub(super) fn preview(
    words: &account::Words,
    current: Option<usize>,
    cover: Option<u32>,
    width: f32,
    cx: &Cx,
) -> Div {
    let bg = words
        .colors
        .map(|c| c.background)
        .or_else(|| cover.map(|c| c >> 8))
        .unwrap_or(0x314453);
    let theme = Theme::new(bg, words.colors);
    let start = current
        .unwrap_or(0)
        .saturating_sub(1)
        .min(words.lines.len().saturating_sub(3));
    let mut body = clickable("preview-text", Cmd::Lyrics, cx)
        .debug_selector(|| "preview-text".into())
        .flex_col()
        .items_start()
        .w_full()
        .gap(px(7.));
    for (i, (_, text)) in words.lines.iter().enumerate().skip(start).take(3) {
        let color = if words.synced {
            theme.line(i, current)
        } else {
            theme.active
        };
        body = body.child(
            bold(
                if text.is_empty() {
                    "♪".to_owned()
                } else {
                    text.clone()
                },
                (width * 0.057).clamp(15., 20.),
                color,
            )
            .debug_selector(move || format!("preview-line-{i}"))
            .w_full()
            .whitespace_normal()
            .line_clamp(2),
        );
    }
    col()
        .mx(px(16.))
        .mb(px(16.))
        .rounded(px(8.))
        .bg(rgb(bg))
        .p(px(16.))
        .pt(px(10.))
        .gap(px(9.))
        .flex_none()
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

#[derive(Default)]
pub(crate) struct LyricMotion {
    background: Option<(u32, u32, Instant)>,
    scroll: ScrollHandle,
    pub(crate) paused: bool,
    transition: Option<(Option<usize>, Instant)>,
    slide: Option<(f32, f32, Instant)>,
}

impl LyricMotion {
    pub fn reset_lines(&mut self) {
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
    use super::{Duration, INK, Instant, LyricColors, LyricMotion, Theme};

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
