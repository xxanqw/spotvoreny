use super::*;
use crate::canvas_video::Stream;
use std::time::Instant;
use tokio::sync::{mpsc, watch};

// Keep the reveal with the stream so switching tracks resets it, while
// pausing, replacing frames and opening the large player preserve it.
#[derive(Default)]
struct CanvasReveal {
    expanded: bool,
    start: Option<Instant>,
    from: f32,
}

impl CanvasReveal {
    fn amount(&self, now: Instant) -> f32 {
        let Some(start) = self.start else { return 0. };
        let target = if self.expanded { 1. } else { 0. };
        let t = (now.saturating_duration_since(start).as_secs_f32() / 0.48).min(1.);
        target + (self.from - target) * (1. - t).powi(3)
    }

    fn toggle(&mut self, now: Instant) {
        self.from = self.amount(now);
        self.start = Some(now);
        self.expanded = !self.expanded;
    }
}

pub(crate) struct CanvasView {
    uri: String,
    pub(super) frames: Entity<VideoLayer>,
    reveal: CanvasReveal,
    playing: watch::Sender<bool>,
}

impl CanvasView {
    fn new(uri: String, live: &live::Live, cx: &mut Cx) -> Self {
        let (playing, active) = watch::channel(true);
        let (frames, input) = mpsc::channel(1);
        live.request(account::Request::Canvas(
            uri.clone(),
            Stream {
                frames,
                playing: active,
            },
        ));
        Self {
            uri,
            frames: VideoLayer::new(input, false, cx),
            reveal: CanvasReveal::default(),
            playing,
        }
    }
}

impl Spot {
    pub(super) fn music_video_label(&self, color: u32) -> Option<Div> {
        self.live
            .as_ref()?
            .has_music_video(&self.player.track().uri)
            .then(|| {
                row()
                    .debug_selector(|| "music-video".into())
                    .flex_none()
                    .gap(px(5.))
                    .child(icon("video", 15., color))
                    .child(label(tr::music_video(), 13., color))
            })
    }

    pub(super) fn sync_canvas(&mut self, window: &Window, cx: &mut Cx) {
        let open = self.web.stage == Setup::Player
            && !self.queue
            && !self.devices_open()
            && self.column_preview().is_none()
            && (self.large || !self.now_collapsed)
            && !self.player.prefs.settings.disable_now_playing
            && !self.live.as_ref().is_some_and(|l| l.full_lyrics);
        if self.web.stage == Setup::Player
            && let Some(l) = &mut self.live
        {
            let reading = self.page == Page::Episode(self.player.current)
                && self.podcast.tab == podcast::Tab::Transcript;
            l.sync_details(&self.player, open || reading);
            if self.large || (open && !l.side_lyrics) {
                l.request_music_video(&self.player.track().uri);
            }
            if reading || open && !l.side_lyrics {
                l.last_line = l.current_line(&self.player);
            }
        }
        let track = open.then_some(self.player.current);
        if self.now_track != track {
            self.motion[Pane::Now as usize].reset();
            self.now_track = track;
        }
        let uri = &self.player.track().uri;
        let live = self.live.as_ref().filter(|l| {
            open && !l.side_lyrics
                && l.metadata_ready
                && !self.player.prefs.settings.disable_canvas
                && account::track_id(uri).is_some()
        });
        if let Some(view) = &self.canvas_view {
            let keep = live.is_some() && &view.uri == uri;
            view.frames.update(cx, |layer, _| layer.reset(keep, window));
            if keep {
                if *view.playing.borrow() != self.player.playing {
                    view.playing.send_replace(self.player.playing);
                }
                return;
            }
        }
        let Some(live) = live else {
            self.canvas_view = None;
            return;
        };
        self.canvas_view = self
            .player
            .playing
            .then(|| CanvasView::new(uri.clone(), live, cx));
    }

    pub(super) fn ready_canvas(&self, cx: &App) -> Option<&CanvasView> {
        self.canvas_view
            .as_ref()
            .filter(|v| v.frames.read(cx).ready())
    }

    pub(super) fn now_playing(
        &mut self,
        width: f32,
        h: f32,
        window: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let p = &self.player;
        let t = p.track();
        let id = p.current;
        let episode = t.uri.starts_with("spotify:episode:");
        let valid = self.live.is_none() || !t.uri.is_empty();
        let liked = self.likes.contains(&id);
        let video = self.ready_canvas(cx);
        let has_video = video.is_some();
        let hover = window.use_keyed_state("now-hover", cx, |_, _| false);
        let reveal_controls = *hover.read(cx);
        let share = Link::Track(id).available(p) && (has_video || reveal_controls);
        let info_width = width - 30. - if valid { 32. } else { 0. } - if share { 32. } else { 0. };
        let show_label = episode.then(|| single_line(&t.artist, info_width, 14., window));
        let reveal = video.map_or(0., |v| {
            let motion = &v.reveal;
            let amount = motion.amount(cx.background_executor().now());
            if (motion.expanded && amount < 1.) || (!motion.expanded && amount > 0.) {
                window.request_animation_frame();
            }
            amount
        });
        let compact = (width * 1.37).min(h * 0.84);
        let full = width * 16. / 9.;
        // Preserve the video bounds while expanding if the caption still fits.
        let caption = (h - full).clamp(40., 48.);
        let fitted = full.min(h - caption);
        let height = compact + (fitted + caption - compact) * reveal;
        let m = &self.motion[Pane::Now as usize];
        let title_size = if episode {
            if width < 300. { 18. } else { 21. }
        } else {
            24.
        };
        let display_title = if episode {
            single_line_weight(&t.title, info_width, title_size, FontWeight::BOLD, window)
        } else {
            t.title.clone()
        };
        let wrapped = !episode
            && text_width_weight(&display_title, title_size, FontWeight::BOLD, window) > info_width;
        let title = clickable(
            "side-album",
            if episode {
                Cmd::Go(Page::Episode(id))
            } else {
                Cmd::Visit(id, Destination::Album)
            },
            cx,
        )
        .debug_selector(|| "side-album".into())
        .when(display_title != t.title, |s| full_text_tip(s, &t.title))
        .max_w_full()
        .child(
            bold(display_title, title_size, INK)
                .line_height(px(30.))
                .whitespace_normal()
                .line_clamp(2)
                .hover_underline(None),
        );
        let info = row()
            .flex_none()
            .ml(px(16.))
            .mr(px(8.))
            .child(
                col()
                    .debug_selector(|| "side-info-labels".into())
                    .flex_1()
                    .min_w_0()
                    .items_start()
                    .pr(px(6.))
                    .when(wrapped, |s| s.min_h(px(2. * 30. + 19.)))
                    .child(title)
                    .child(
                        artist_line(
                            t,
                            Some((id, cx)),
                            14.,
                            if has_video { INK } else { SUB },
                            show_label.as_deref(),
                        )
                        .flex_none()
                        .max_w_full(),
                    ),
            )
            .when(share, |el| {
                el.child(share_button("share-current", Link::Track(id), INK, cx).rounded_full())
            })
            .when(valid && episode, |el| {
                el.child(episodes::save(id, liked, cx))
            })
            .when(valid && !episode, |el| {
                el.child(
                    button(
                        "save-current",
                        if liked { "saved" } else { "save" },
                        if width < 350. { 18. } else { 24. },
                        if liked {
                            GREEN
                        } else if has_video {
                            INK
                        } else {
                            SUB
                        },
                        save_command(id, liked),
                        cx,
                    )
                    .debug_selector(|| "save-current".into())
                    .rounded_full()
                    .tooltip(move |_, cx| {
                        cx.new(|_| {
                            Tip(if liked {
                                tr::add_to_playlist()
                            } else {
                                tr::like()
                            })
                        })
                        .into()
                    }),
                )
            });
        let info =
            if let Some(video_label) = self.music_video_label(if has_video { INK } else { SUB }) {
                col()
                    .flex_none()
                    .gap(px(5.))
                    .child(video_label.ml(px(16.)))
                    .child(info)
            } else {
                info
            };
        let hero = div()
            .relative()
            .flex_none()
            .w_full()
            .overflow_hidden()
            .id("now-hero")
            .debug_selector(|| "now-hero".into())
            .when(valid, |el| track_menu(el, id, cx));
        let hero = if let Some(video) = &self.episode_video {
            hero.flex()
                .flex_col()
                .pt(px(60.))
                .pb(px(12.))
                .gap(px(14.))
                .child(
                    video
                        .element(cx)
                        .mx(px(16.))
                        .h(px(((width - 32.) * 9. / 16.).min(h * 0.6)))
                        .child(
                            row()
                                .absolute()
                                .right(px(8.))
                                .top(px(8.))
                                .gap(px(4.))
                                .opacity(0.)
                                .group_hover("now-panel", |s| s.opacity(1.))
                                .child(
                                    button(
                                        "episode-fullscreen",
                                        "expand",
                                        16.,
                                        INK,
                                        Cmd::Fullscreen,
                                        cx,
                                    )
                                    .bg(rgba(0x00000088)),
                                )
                                .child(
                                    button(
                                        "episode-expand",
                                        "open-panel",
                                        16.,
                                        INK,
                                        Cmd::Large,
                                        cx,
                                    )
                                    .debug_selector(|| "episode-expand".into())
                                    .bg(rgba(0x00000088)),
                                ),
                        ),
                )
                .when_some(self.live.as_ref(), |s, l| {
                    s.child(episodes::controls(id, l, width, window, cx))
                })
                .child(info)
        } else if let Some(video) = video {
            // Reveal the bottom of the same top-aligned frame. Only shrink
            // it when a short window can't fit a full-width portrait clip.
            let frame_h = full + (fitted - full) * reveal;
            let frame_w = frame_h * 9. / 16.;
            let blend = |a: f32, b: f32| a + (b - a) * reveal;
            let clear = blend((compact - 145.).min(full * 0.55), fitted * 0.80);
            let mid = blend((compact - 64.).min(full * 0.72), fitted * 0.9325);
            let solid = blend(compact, fitted * 0.99);
            hero.h(px(height))
                .child(
                    div()
                        .id("canvas-surface")
                        .absolute()
                        .inset_0()
                        .cursor_pointer()
                        .on_click(cx.listener(|s, e: &ClickEvent, _, cx| {
                            if !e.standard_click() {
                                return;
                            }
                            let Some(view) = s.canvas_view.as_mut() else {
                                return;
                            };
                            view.reveal.toggle(cx.background_executor().now());
                            if view.reveal.expanded {
                                s.motion[Pane::Now as usize].slide_to(0.);
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }))
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left(px((width - frame_w) * 0.5))
                                .w(px(frame_w))
                                .h(px(frame_h))
                                .child(video.frames.read(cx).slot()),
                        )
                        .child(at(clear, mid - clear).child(gradient(180., 0x12121200, 0x121212cc)))
                        .child(at(mid, solid - mid).child(gradient(180., 0x121212cc, 0x121212ff)))
                        .child(at(solid, frame_h - solid).bg(rgb(BG))),
                )
                .child(info.absolute().bottom(px(28.)).left_0().right_0())
        } else {
            hero.flex()
                .flex_col()
                .pt(px(64.))
                .pb(px(if episode { 14. } else { 28. }))
                .gap(px(16.))
                .child(
                    panel_cover(t, width - 32., window, cx)
                        .ml(px(16.))
                        .debug_selector(|| "panel-cover".into()),
                )
                .when_some(self.live.as_ref().filter(|_| episode), |s, l| {
                    s.child(episodes::controls(id, l, width, window, cx))
                })
                .child(info)
        };
        let mut content = col()
            .absolute()
            .left_0()
            .top(px(-m.y))
            .w_full()
            .pb(px(16.))
            .child(hero);
        if let Some(l) = &self.live {
            if episode {
                content = content.child(episodes::info(p, l, width, window, cx));
            }
            if let Some(words) = l.words.as_ref().filter(|w| !w.lines.is_empty()) {
                content = content.child(self.lyric_motion.preview(
                    words,
                    t,
                    l.last_line,
                    width,
                    window,
                    cx,
                ));
            } else if l.loading {
                content = content.child(lyric::preview_loading(width));
            }
        }
        if let Some(card) = self.live.as_ref().and_then(|l| l.card.as_ref()) {
            if !episode
                && (!card.name.is_empty() || !t.artist.is_empty())
                && t.artist_link(0).is_some()
                && !catalog::various_artists(&card.id, &card.name)
            {
                content = content.child(artist_card(card, &t.artist, width - 32., cx));
            }
            if !card.credits.is_empty() {
                let mut credits = col()
                    .mx(px(16.))
                    .mt(px(16.))
                    .p(px(16.))
                    .gap(px(14.))
                    .bg(rgb(0x242424))
                    .rounded(px(8.))
                    .child(bold(tr::credits(), 16., INK));
                for (name, role) in &card.credits {
                    credits =
                        credits.child(col().child(label(name.clone(), 15., INK)).child(label(
                            tr::credit(role).to_owned(),
                            13.,
                            SUB,
                        )));
                }
                content = content.child(credits);
            }
        }
        if !episode
            && self
                .live
                .as_ref()
                .is_some_and(|l| l.artist_loading && l.card.is_none())
        {
            content = content.child(
                col()
                    .debug_selector(|| "loading-artist".into())
                    .mx(px(16.))
                    .p(px(16.))
                    .bg(rgb(0x1f1f1f))
                    .rounded(px(8.))
                    .gap(px(14.))
                    .child(bold(tr::about_artist(), 16., INK))
                    .child(skeleton::block(40.).size(px(80.)))
                    .child(skeleton::line(0.6, 15.))
                    .child(skeleton::line(0.82, 12.))
                    .child(skeleton::line(0.95, 12.))
                    .child(skeleton::line(0.7, 12.)),
            );
        }
        let source = if episode { Page::Episode(id) } else { p.source };
        let context = match source {
            Page::Episode(i) => p.tracks.get(i).map(|episode| episode.title.as_str()),
            Page::Liked => Some(tr::liked_songs()),
            Page::List(i) => p.prefs.playlists.get(i).map(|list| list.title.as_str()),
            Page::Media(i) => p.catalog.entries.get(i).map(|e| e.item.name.as_str()),
            _ => None,
        }
        .filter(|title| !title.is_empty() && p.dj_uri(p.source).is_none());
        // The source owns the space between the visible buttons. An invisible
        // button would still occupy its 32 px and intercept clicks.
        let left = if reveal_controls { 8. + 32. + 4. } else { 16. };
        let actions = if reveal_controls {
            32. + if valid { 32. } else { 0. }
        } else {
            0.
        };
        let room = width - left - 16. - actions;
        let title = context.unwrap_or(tr::now_playing());
        let shown = single_line_weight(title, room, 16., FontWeight::BOLD, window);
        let shortened = shown != title;
        let caption = line_label(shown, 16., INK)
            .font_weight(FontWeight::BOLD)
            .debug_selector(|| "now-caption".into());
        let buttons = row()
            .absolute()
            .top(px(16.))
            .left(px(8.))
            .right(px(16.))
            .h(px(32.))
            .when(reveal_controls, |s| {
                s.child(
                    button("collapse-now", "hide-panel", 18., SUB, Cmd::CollapseNow, cx)
                        .debug_selector(|| "collapse-now".into())
                        .tooltip(|_, cx| cx.new(|_| Tip(tr::close_panel())).into()),
                )
            })
            .child(
                row()
                    .pl(px(if reveal_controls { 4. } else { 8. }))
                    .flex_1()
                    .min_w_0()
                    .debug_selector(|| "now-caption-slot".into())
                    .child(if context.is_some() {
                        clickable("now-source", Cmd::Go(source), cx)
                            .debug_selector(|| "now-source".into())
                            .when(shortened, |s| full_text_tip(s, title))
                            .max_w_full()
                            .child(caption.hover_underline(None))
                            .into_any_element()
                    } else {
                        caption.into_any_element()
                    }),
            )
            .when(reveal_controls && valid, |el| {
                el.child(
                    button(
                        "now-options",
                        "more",
                        20.,
                        INK,
                        Cmd::Open(Popup::Track(id)),
                        cx,
                    )
                    .debug_selector(|| "now-options".into())
                    .rounded_full()
                    .tooltip(|_, cx| cx.new(|_| Tip(tr::actions())).into()),
                )
            })
            .when(reveal_controls, |el| {
                el.child(
                    button("expand-now", "open-panel", 17., INK, Cmd::Large, cx)
                        .debug_selector(|| "expand-now".into())
                        .rounded_full()
                        .tooltip(|_, cx| cx.new(|_| Tip(tr::expand())).into()),
                )
            });
        let weak = cx.weak_entity();
        let fade_start = if has_video { height - 200. } else { 0. };
        let view = viewport(Pane::Now, h, cx)
            .group("now-panel")
            .on_children_prepainted(move |bounds, _, cx| {
                if let Some(body) = bounds.first() {
                    let _ = weak.update(cx, |s, cx| {
                        let m = &mut s.motion[Pane::Now as usize];
                        let before = m.y;
                        m.constrain(f32::from(body.size.height), h);
                        if m.y != before {
                            cx.notify()
                        }
                    });
                }
            })
            .id("now-panel")
            .on_hover(move |on, _, cx| {
                hover.update(cx, |v, cx| {
                    *v = *on;
                    cx.notify();
                })
            })
            .child(content)
            .when(has_video, |el| {
                el.child(at(0., 96.).child(gradient(180., 0x000000ad, 0x00000000)))
            })
            .when(m.y > fade_start, |el| {
                el.child(
                    at(0., 60.)
                        .bg(rgb(BG))
                        .occlude()
                        .opacity(((m.y - fade_start) / 32.).clamp(0., 1.)),
                )
            })
            .child(buttons)
            .child(thumb(m, h, Pane::Now, cx));
        panel(width)
            .when_some(self.ready_video(cx), |el, video| {
                el.bg(rgba(0))
                    .child(video.read(cx).backdrop(rgb(BG).into()))
            })
            .occlude()
            .child(view)
    }
}

fn panel_cover(t: &Track, size: f32, window: &mut Window, cx: &mut Cx) -> Div {
    if t.image.is_empty() && t.thumbnail.is_empty() {
        return track_art(t, size);
    }
    // Reuse the player's small cover while the full image is in flight.
    let mut loading = false;
    let mut image = None;
    for url in [&t.image, &t.thumbnail] {
        if url.is_empty() {
            continue;
        }
        match assets::art::<assets::SquareArt>(window, &art_resource(url), cx) {
            Some(Ok(photo)) => {
                image = Some(photo);
                break;
            }
            None => loading = true,
            Some(Err(_)) => (),
        }
        if t.image == t.thumbnail {
            break;
        }
    }
    if image.is_none() && loading {
        return skeleton::block(8.).size(px(size));
    }
    row()
        .size(px(size))
        .flex_none()
        .rounded(px(8.))
        .justify_center()
        .bg(rgb(0x282828))
        .child(if let Some(photo) = image {
            img(photo).size_full().rounded(px(8.)).into_any_element()
        } else {
            icon("note", size * 0.42, SUB).into_any_element()
        })
}

fn artist_card(card: &account::Card, fallback: &str, width: f32, cx: &Cx) -> Div {
    let name = if card.name.is_empty() {
        fallback
    } else {
        &card.name
    };
    let banner = !card.banner.is_empty();
    let mut header = clickable("side-photo", Cmd::OpenArtist, cx)
        .relative()
        .w_full()
        .flex_none()
        .h(px(if banner {
            width * 2. / 3.
        } else if !card.photo.is_empty() {
            140.
        } else {
            38.
        }));
    if banner {
        let source = art_resource(&card.banner);
        let photo = ImageSource::from(move |window: &mut Window, cx: &mut App| {
            assets::art::<assets::CroppedArt<3, 2>>(window, &source, cx)
        });
        header = header
            .child(
                img(photo)
                    .id("now-banner")
                    .with_loading(|| skeleton::block(8.).size_full().into_any_element())
                    .size_full()
                    .rounded_t(px(8.)),
            )
            .child(at(0., 86.).child(gradient(180., 0x0000008c, 0x00000000).rounded_t(px(8.))));
    } else if !card.photo.is_empty() {
        header = header.child(
            avatar(name, &card.photo, 80.)
                .absolute()
                .left(px(16.))
                .top(px(54.))
                .debug_selector(|| "now-avatar".into()),
        );
    }
    let title = bold(tr::about_artist(), 16., INK)
        .absolute()
        .top(px(16.))
        .left(px(16.))
        .hover_underline(None);
    col()
        .mx(px(16.))
        .flex_none()
        .bg(rgb(0x1f1f1f))
        .rounded(px(8.))
        .debug_selector(|| "now-artist-card".into())
        .child(header.child(title))
        .child(
            col()
                .p(px(16.))
                .gap(px(9.))
                .child(
                    clickable("artist", Cmd::OpenArtist, cx)
                        .max_w_full()
                        .debug_selector(|| "side-artist".into())
                        .gap(px(6.))
                        .child(
                            bold(name.to_owned(), 16., INK)
                                .min_w_0()
                                .hover_underline(None),
                        )
                        .when(card.verified, |el| {
                            el.child(artist::verified_badge("side-verified", 16., 0xbfeacb))
                        }),
                )
                .when(!card.stats.is_empty(), |el| {
                    el.child(label(tr::artist_stats(&card.stats), 14., SUB))
                })
                .when(!card.bio.is_empty(), |el| {
                    el.child(
                        artist::bio_preview(&card.bio, 14., 21., SUB)
                            .debug_selector(|| "now-bio".into()),
                    )
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::{Page, Player, Spot, single_line_weight, text_width_weight};
    use gpui::{FontWeight, Modifiers, TestAppContext, point, px, size};

    #[gpui::test]
    fn source_reclaims_the_header_when_the_pointer_leaves(cx: &mut TestAppContext) {
        const TITLE: &str = "Музика на весь вечір 👩🏽‍🎤 • Київ та Львів";
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.prefs.playlists[0].title = TITLE.into();
            let mut s = Spot::new(w, cx, p);
            s.page = Page::Home;
            s
        });
        cx.simulate_resize(size(px(1600.), px(900.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("now-options").is_none());
        assert!(cx.debug_bounds("expand-now").is_none());
        let mut options = None;
        for width in [238, 375, 560, 238] {
            spot.update(cx, |s, cx| {
                s.player.prefs.settings.player_width = Some(width);
                cx.notify();
            });
            cx.run_until_parked();
            let hero = cx.debug_bounds("now-hero").unwrap();
            for hover in [false, true, false] {
                let pointer = if hover {
                    hero.center()
                } else {
                    point(px(4.), px(4.))
                };
                cx.simulate_mouse_move(pointer, None, Modifiers::default());
                cx.run_until_parked();
                let source = cx.debug_bounds("now-source").unwrap();
                let slot = cx.debug_bounds("now-caption-slot").unwrap();
                let left = hero.left() + px(if hover { 44. } else { 16. });
                let right = hero.right() - px(if hover { 80. } else { 16. });
                assert_eq!(source.left(), left);
                assert_eq!(slot.right(), right);
                assert_eq!(cx.debug_bounds("now-caption").unwrap(), source);
                assert!(source.right() <= right);
                if hover {
                    let button = cx.debug_bounds("now-options").unwrap();
                    assert_eq!(button.left(), right);
                    options = Some(button.center());
                    assert!(cx.debug_bounds("collapse-now").unwrap().right() < left);
                }
                cx.update(|window, _| {
                    let room = f32::from(right - left);
                    let shown = single_line_weight(TITLE, room, 16., FontWeight::BOLD, window);
                    let measured = text_width_weight(&shown, 16., FontWeight::BOLD, window);
                    assert!((source.size.width - px(measured.ceil())).abs() <= px(1.));
                    assert_eq!(
                        shown.ends_with('…'),
                        text_width_weight(TITLE, 16., FontWeight::BOLD, window) > room
                    );
                });
            }
        }
        // After leaving the panel, the source also owns the old options hit area.
        let source = cx.debug_bounds("now-source").unwrap();
        let previous_options = options.unwrap();
        assert!(source.contains(&previous_options));
        cx.simulate_click(previous_options, Modifiers::default());
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::List(0));
        assert!(spot.read_with(cx, |s, _| s.popup.is_none() && !s.large));
    }
}
