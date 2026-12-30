use super::*;
use std::time::Instant;

pub(crate) struct FooterText {
    parent: WeakEntity<Spot>,
    current: Option<Id>,
    since: Instant,
    hovered: bool,
    tick: Option<Task<()>>,
}

impl FooterText {
    pub fn new(parent: WeakEntity<Spot>) -> Self {
        Self {
            parent,
            current: None,
            since: Instant::now(),
            hovered: false,
            tick: None,
        }
    }
}

// Pause at each end so the first and last words stay readable.
fn offset(extra: f32, elapsed: f32) -> f32 {
    const PAUSE: f32 = 1.5;
    const SPEED: f32 = 28.;
    let half = PAUSE + extra / SPEED;
    let phase = elapsed.rem_euclid(half * 2.);
    let travel = ((phase % half - PAUSE) * SPEED).clamp(0., extra);
    if phase < half { travel } else { extra - travel }
}

impl Render for FooterText {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(parent) = self.parent.upgrade() else {
            return div().into_any_element();
        };
        let p = &parent.read(cx).player;
        let id = p.current;
        let t = p.track();
        if self.current != Some(id) {
            self.current = Some(id);
            self.since = Instant::now();
        }
        let elapsed = self.since.elapsed().as_secs_f32();
        let width = f32::from(window.viewport_size().width).max(760.);
        let side = (width - 32. - player_controls_width(width)) * 0.5;
        let cover = if width >= 900. { 56. } else { 48. };
        let limit = ((width * 0.24 - 42.).min(side - 48.) - 16. - cover)
            .floor()
            .max(40.);
        let episode = t.uri.starts_with("spotify:episode:");
        let hovered = self.hovered;
        let mut widest = 0_f32;
        let mut line = |key: &'static str, size: f32, color, parts: Vec<(&str, Option<Cmd>)>| {
            let mut strip = row().absolute().top_0().h_full();
            let mut total = 0.;
            let count = parts.len();
            for (i, (name, cmd)) in parts.into_iter().enumerate() {
                let mut name = name.replace(['\n', '\r'], " ");
                let w = text_width(&name, size, window).ceil();
                let available = limit - total;
                let overflow = !hovered && w + if i + 1 == count { 0. } else { size } > available;
                total += w;
                if overflow {
                    if w <= available {
                        name.push('…');
                    }
                    name = single_line(&name, available, size, window);
                    total = limit + 1.;
                }
                let part = div()
                    .flex_none()
                    .w(px(if overflow { available } else { w }))
                    .whitespace_nowrap()
                    .text_size(px(size))
                    .line_height(px(size * 1.35))
                    .text_color(rgb(color))
                    .child(name);
                strip = if let Some(cmd) = cmd {
                    strip.child(
                        row()
                            .id((key, i))
                            .flex_none()
                            .child(part.hover_underline(Some(INK)))
                            .cursor_pointer()
                            .on_click(window.listener_for(
                                &parent,
                                move |s, e: &ClickEvent, w, cx| {
                                    cx.stop_propagation();
                                    s.anchor = e.position();
                                    s.dispatch(cmd, w, cx)
                                },
                            )),
                    )
                } else {
                    strip.child(part)
                };
                if overflow {
                    break;
                }
            }
            widest = widest.max(total);
            let shift = if hovered {
                offset((total - limit).max(0.), elapsed)
            } else {
                0.
            };
            div()
                .debug_selector(move || key.into())
                .relative()
                .overflow_hidden()
                .flex_none()
                .w(px(total.min(limit)))
                .h(px(size * 1.35))
                .child(strip.w(px(total)).left(px(-shift)))
        };
        let title = line(
            "now-album",
            13.,
            INK,
            vec![(
                &t.title,
                Some(if episode {
                    Cmd::Go(Page::Episode(id))
                } else {
                    Cmd::Visit(id, Destination::Album)
                }),
            )],
        );
        let mut artists = Vec::new();
        if episode || t.artists.is_empty() {
            artists.push((
                t.artist.as_str(),
                if episode {
                    Some(Cmd::Visit(id, Destination::Show))
                } else {
                    t.artist_link(0)
                        .map(|_| Cmd::Visit(id, Destination::Artist(0)))
                },
            ));
        } else {
            for (i, (_, name)) in t.artists.iter().enumerate() {
                if i > 0 {
                    artists.push((", ", None));
                }
                artists.push((
                    name.as_str(),
                    t.artist_link(i)
                        .map(|_| Cmd::Visit(id, Destination::Artist(i))),
                ));
            }
        }
        let byline = line("now-artists", 12., SUB, artists);
        // A long title used to invalidate the whole app at the monitor's
        // refresh rate even on pause. Scroll on demand, one pixel per tick.
        if hovered && widest > limit && self.tick.is_none() {
            let delay = Duration::from_secs_f32((1.5 - elapsed).max(1. / 28.));
            self.tick = Some(cx.spawn(async move |view, cx| {
                cx.background_executor().timer(delay).await;
                let _ = view.update(cx, |s, cx| {
                    s.tick = None;
                    cx.notify();
                });
            }));
        }
        col()
            .id("footer-labels")
            .on_hover(cx.listener(|s, on: &bool, _, cx| {
                s.hovered = *on;
                s.since = Instant::now();
                s.tick = None;
                cx.notify();
            }))
            .items_start()
            .flex_none()
            .w(px(widest.min(limit)))
            .child(title)
            .child(byline)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::offset;
    #[test]
    fn short_labels_stay_still_and_long_labels_reverse() {
        assert_eq!(offset(0., 12.), 0.);
        for (elapsed, expected) in [(1., 0.), (2., 14.), (3., 28.), (4.5, 14.), (5., 0.)] {
            assert_eq!(offset(28., elapsed), expected);
        }
    }
}
