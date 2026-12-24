use super::*;
use std::time::Instant;

pub(crate) struct FooterText {
    parent: WeakEntity<Spot>,
    current: Option<Id>,
    since: Instant,
}

impl FooterText {
    pub fn new(parent: WeakEntity<Spot>) -> Self {
        Self {
            parent,
            current: None,
            since: Instant::now(),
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
            return div();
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
        let wide = width >= 1090.;
        let side = (width - if wide { 48. } else { 28. } - 32. - (width * 0.38).min(660.)) / 2.;
        let limit = ((width * 0.24 - 42.).min(side - 41.) - 12. - if wide { 56. } else { 46. })
            .floor()
            .max(40.);
        let episode = t.uri.starts_with("spotify:episode:");
        let mut widest = 0_f32;
        let mut line = |key: &'static str, size: f32, color, parts: Vec<(&str, Option<Cmd>)>| {
            let mut strip = row().absolute().top_0().h_full();
            let mut total = 0.;
            for (i, (name, cmd)) in parts.into_iter().enumerate() {
                let name = name.replace(['\n', '\r'], " ");
                let w = text_width(&name, size, window).ceil();
                total += w;
                let part = div()
                    .flex_none()
                    .w(px(w))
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
            }
            widest = widest.max(total);
            let shift = offset((total - limit).max(0.), elapsed);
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
            15.,
            INK,
            vec![(
                &t.title,
                Some(if episode {
                    Cmd::OpenTrack(id)
                } else {
                    Cmd::Visit(id, Destination::Album)
                }),
            )],
        );
        let mut artists = Vec::new();
        if episode || t.artists.is_empty() {
            artists.push((
                t.artist.as_str(),
                (!episode).then_some(Cmd::Visit(id, Destination::Artist(0))),
            ));
        } else {
            for (i, (_, name)) in t.artists.iter().enumerate() {
                if i > 0 {
                    artists.push((", ", None));
                }
                artists.push((name.as_str(), Some(Cmd::Visit(id, Destination::Artist(i)))));
            }
        }
        let byline = line("now-artists", 13., SUB, artists);
        if widest > limit {
            window.request_animation_frame();
        }
        col()
            .items_start()
            .flex_none()
            .w(px(widest.min(limit)))
            .child(title)
            .child(byline)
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
