use super::*;
use crate::canvas_video::{Picture, Stream};
use tokio::sync::{mpsc, watch};

pub(crate) struct CanvasView {
    uri: String,
    picture: Option<Picture>,
    displayed: Option<Picture>,
    playing: watch::Sender<bool>,
    _reader: Task<()>,
}

impl CanvasView {
    fn new(uri: String, live: &live::Live, parent: EntityId, cx: &mut Context<Self>) -> Self {
        let (playing, active) = watch::channel(true);
        let (frames, mut rx) = mpsc::channel(1);
        live.request(account::Request::Canvas(
            uri.clone(),
            Stream {
                frames,
                playing: active,
            },
        ));
        let reader = cx.spawn(async move |view, cx| {
            // The receiver and GPU texture belong to this track's view.
            // Late frames from a previous song cannot overwrite a new one.
            loop {
                let next = rx.recv().await;
                let done = next.is_none();
                let result = view.update(cx, |s, cx| {
                    // Only the first frame and a return to the cover change the panel layout.
                    if s.picture.is_some() != next.is_some() {
                        App::notify(cx, parent);
                    }
                    // The decoder can outrun presentation or run while minimized.
                    // Superseded frames that never rendered have no GPU resources.
                    s.picture = next;
                    cx.notify();
                });
                if done || result.is_err() {
                    break;
                }
            }
        });
        Self {
            uri,
            picture: None,
            displayed: None,
            playing,
            _reader: reader,
        }
    }

    fn retire(&mut self, window: &Window) {
        let Some(old) = self.displayed.take() else {
            return;
        };
        // GPUI 0.2.2 removes an empty atlas texture immediately. Blade only
        // waits for the previous submission when presenting its replacement.
        // Frame callbacks run *before* presentation, so leave a full frame
        // between replacing the image and removing it from this window's atlas.
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, _| {
                let _ = window.drop_image(old);
            });
        });
    }
}

impl Render for CanvasView {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if self.displayed != self.picture {
            self.retire(window);
            self.displayed = self.picture.clone();
        }
        div()
            .size_full()
            .overflow_hidden()
            .when_some(self.picture.clone(), |el, picture| {
                el.debug_selector(|| "canvas-video".into()).child(
                    img(picture)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .rounded(px(PANEL_RADIUS)),
                )
            })
    }
}

impl Spot {
    pub(super) fn sync_canvas(&mut self, window: &Window, cx: &mut Cx) {
        let open = self.web.stage == Setup::Player
            && !self.queue
            && !self.player.prefs.settings.disable_now_playing
            && !self.live.as_ref().is_some_and(|l| l.full_lyrics);
        if self.web.stage == Setup::Player
            && let Some(l) = &mut self.live
        {
            l.sync_details(&self.player, open);
            if open && !l.side_lyrics {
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
            let state = view.read(cx);
            let keep = live.is_some() && &state.uri == uri;
            // A closed panel, a new track and end-of-stream all remove the
            // child from the scene without calling CanvasView::render again.
            if (!keep || state.picture.is_none()) && state.displayed.is_some() {
                view.update(cx, |state, _| state.retire(window));
            }
            if keep {
                let state = view.read(cx);
                if *state.playing.borrow() != self.player.playing {
                    state.playing.send_replace(self.player.playing);
                }
                return;
            }
        }
        let Some(live) = live else {
            self.canvas_view = None;
            return;
        };
        let parent = cx.entity_id();
        self.canvas_view = self
            .player
            .playing
            .then(|| cx.new(|cx| CanvasView::new(uri.clone(), live, parent, cx)));
    }

    pub(super) fn ready_canvas(&self, cx: &App) -> Option<&Entity<CanvasView>> {
        self.canvas_view
            .as_ref()
            .filter(|v| v.read(cx).picture.is_some())
    }

    pub(super) fn now_playing(&self, width: f32, h: f32, window: &mut Window, cx: &mut Cx) -> Div {
        let p = &self.player;
        let t = p.track();
        let id = p.current;
        let episode = t.uri.starts_with("spotify:episode:");
        let valid = self.live.is_none() || !t.uri.is_empty();
        let liked = self.likes.contains(&id);
        let video = self.ready_canvas(cx);
        let height = (width * 1.37).min((h - 12.).max(306.));
        let m = &self.motion[Pane::Now as usize];
        let title = clickable(
            "side-album",
            if episode {
                Cmd::OpenTrack(id)
            } else {
                Cmd::Visit(id, Destination::Album)
            },
            cx,
        )
        .debug_selector(|| "side-album".into())
        .max_w_full()
        .child(
            bold(t.title.clone(), 24., INK)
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
                    .flex_1()
                    .min_w_0()
                    .items_start()
                    .pr(px(6.))
                    .child(title)
                    .child(
                        artist_line(
                            t,
                            Some((id, cx)),
                            14.,
                            if video.is_some() { INK } else { SUB },
                        )
                        .max_w_full(),
                    ),
            )
            .when(Link::Track(id).available(p), |el| {
                el.child(
                    share_button("share-current", Link::Track(id), INK, cx)
                        .rounded_full()
                        .when(video.is_none(), |el| {
                            el.opacity(0.).group_hover("now-panel", |s| s.opacity(1.))
                        }),
                )
            })
            .when(valid && !episode, |el| {
                el.child(
                    button(
                        "save-current",
                        if liked { "saved" } else { "save" },
                        19.,
                        if liked { GREEN } else { INK },
                        Cmd::Like(id),
                        cx,
                    )
                    .debug_selector(|| "save-current".into())
                    .rounded_full()
                    .tooltip(move |_, cx| {
                        cx.new(|_| Tip(if liked { tr::unlike() } else { tr::like() }))
                            .into()
                    }),
                )
            });
        let hero = div()
            .relative()
            .flex_none()
            .w_full()
            .overflow_hidden()
            .id("now-hero")
            .debug_selector(|| "now-hero".into())
            .when(valid, |el| track_menu(el, id, cx));
        let hero = if let Some(video) = video {
            hero.h(px(height))
                .child(div().absolute().inset_0().child(video.clone()))
                .child(at(height - 192., 192.).child(gradient(180., 0x12121200, 0x121212ff)))
                .child(at(height - 124., 124.).child(gradient(180., 0x12121200, 0x121212ff)))
                .child(info.absolute().bottom(px(28.)).left_0().right_0())
        } else {
            hero.flex()
                .flex_col()
                .pt(px(64.))
                .pb(px(28.))
                .gap(px(16.))
                .child(
                    panel_cover(t, width - 32., window, cx)
                        .ml(px(16.))
                        .debug_selector(|| "panel-cover".into()),
                )
                .child(info)
        };
        let mut content = col()
            .absolute()
            .left_0()
            .top(px(-m.y))
            .w_full()
            .pb(px(16.))
            .child(hero);
        if let Some(l) = &self.live
            && !episode
        {
            if let Some(words) = l.words.as_ref().filter(|w| !w.lines.is_empty()) {
                let tone = if words.colors.is_none() {
                    cover_tone(track_image(t, 300.), t.art, true, window, cx)
                } else {
                    None
                };
                content = content.child(lyric::preview(words, l.last_line, tone, width, cx));
            } else if l.loading {
                content = content.child(
                    col()
                        .mx(px(16.))
                        .mb(px(16.))
                        .p(px(16.))
                        .flex_none()
                        .gap(px(14.))
                        .rounded(px(8.))
                        .bg(rgb(0x202020))
                        .child(skeleton::line(0.5, 15.))
                        .child(skeleton::line(0.85, 16.))
                        .child(skeleton::line(0.65, 16.)),
                );
            }
        }
        if let Some(card) = self.live.as_ref().and_then(|l| l.card.as_ref()) {
            if !episode && (!card.name.is_empty() || !t.artist.is_empty()) {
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
        let buttons = row()
            .absolute()
            .top(px(16.))
            .left(px(8.))
            .right(px(16.))
            .child(
                bold(tr::now_playing(), 15., INK)
                    .pl(px(8.))
                    .flex_1()
                    .min_w_0(),
            )
            .when(valid, |el| {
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
            .child(
                button("expand-now", "open-panel", 17., INK, Cmd::Large, cx)
                    .debug_selector(|| "expand-now".into())
                    .rounded_full()
                    .tooltip(|_, cx| cx.new(|_| Tip(tr::expand())).into()),
            );
        let weak = cx.weak_entity();
        let fade_start = if video.is_some() { height - 200. } else { 0. };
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
            .child(content)
            .when(video.is_some(), |el| {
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
        panel(width).occlude().child(view)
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
        match window.use_asset::<assets::SquareArt>(&art_resource(url), cx) {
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
            window.use_asset::<assets::CroppedArt<3, 2>>(&source, cx)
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
