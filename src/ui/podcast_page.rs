//! Shows have browsable episode cards. An episode is a page in the navigation
//! history, independent of which item owns the player.
use super::*;
use crate::podcast::{Action, Tab};

// GPUI budgets a clamped paragraph as one long line of width × line count.
// Word wrapping and explicit breaks can use that space up much earlier.
pub(super) fn description_preview(
    text: &str,
    width: f32,
    size: f32,
    lines: usize,
    window: &Window,
) -> Option<String> {
    let width = (width.floor() - 2.).max(1.);
    let mut remaining = lines.max(1);
    let mut prefix = String::new();
    let mut paragraphs = text.lines().peekable();
    while let Some(paragraph) = paragraphs.next() {
        let mut run = window.text_style().to_run(paragraph.len());
        run.font = font("Inter");
        // GPUI caches wrapped lines by text and width without the line
        // limit. Measure once at full length for every preview of this size.
        let shaped = window
            .text_system()
            .shape_text(
                paragraph.to_owned().into(),
                px(size),
                &[run],
                Some(px(width)),
                None,
            )
            .ok()?;
        let line = shaped.first()?;
        let wraps = line.wrap_boundaries();
        if wraps.len() >= remaining || (wraps.len() + 1 == remaining && paragraphs.peek().is_some())
        {
            let start = if remaining == 1 {
                0
            } else {
                let at = &wraps[remaining - 2];
                line.runs()[at.run_ix].glyphs[at.glyph_ix].index
            };
            if start > 0 {
                prefix.push_str(paragraph[..start].trim_end());
                prefix.push('\n');
            }
            let last = format!("{}…", paragraph[start..].trim_end());
            prefix.push_str(&single_line(&last, width, size, window));
            return Some(prefix);
        }
        remaining -= wraps.len() + 1;
        prefix.push_str(paragraph);
        prefix.push('\n');
    }
    None
}

fn length(seconds: u32) -> String {
    if seconds >= 3600 {
        tr::hours_minutes(seconds / 3600, seconds / 60 % 60)
    } else {
        tr::minutes_seconds(seconds / 60, seconds % 60)
    }
}

pub(super) fn stamp(ms: u64) -> String {
    let secs = ms / 1000;
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        duration(secs as u32)
    }
}

fn play_episode(id: Id, track: &Player, large: bool, cx: &Cx) -> Stateful<Div> {
    let current = id == track.current;
    let playing = current && track.playing;
    let size = if large { 48. } else { 32. };
    clickable(
        ("play-episode", id),
        if current {
            Cmd::Toggle
        } else {
            Cmd::PlaySingle(id)
        },
        cx,
    )
    .debug_selector(move || format!("play-episode-{id}"))
    .flex_none()
    .size(px(size))
    .rounded_full()
    .justify_center()
    .bg(rgb(if large { GREEN } else { INK }))
    .hover(move |s| s.bg(rgb(if large { 0x3be477 } else { 0xe0e0e0 })))
    .child(icon(
        if playing { "pause" } else { "play" },
        size * 0.49,
        SIDE,
    ))
    .tooltip(|_, cx| cx.new(|_| Tip(tr::play_pause())).into())
}

fn row_menu(id: Id, index: usize, cx: &Cx) -> Stateful<Div> {
    button(
        ("episode-actions", id),
        "more",
        21.,
        SUB,
        Cmd::Open(Popup::Track(id)),
        cx,
    )
    .debug_selector(move || format!("track-menu-{index}"))
    .tooltip(|_, cx| cx.new(|_| Tip(tr::actions())).into())
}

fn facts(track: &Track, width: f32, position: Option<u32>) -> Div {
    let date = tr::short_date(&track.release_date);
    let elapsed = position
        .or_else(|| track.episode.as_ref()?.resume_ms.map(|x| (x / 1000) as u32))
        .unwrap_or_default();
    let remaining = if elapsed > 0 && elapsed < track.seconds {
        track.seconds - elapsed
    } else {
        track.seconds
    };
    let text = if date.is_empty() {
        length(remaining)
    } else {
        format!("{date}  ·  {}", length(remaining))
    };
    row()
        .min_w_0()
        .gap(px(9.))
        .child(bold(text, 12., SUB).min_w_0())
        .when_some(episodes::progress(track, position), |s, progress| {
            s.child(
                div()
                    .flex_none()
                    .w(px((width * 0.18).clamp(34., 92.)))
                    .child(progress),
            )
        })
}

impl Spot {
    pub(super) fn show_page(
        &mut self,
        n: usize,
        width: f32,
        h: f32,
        window: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let p = &self.player;
        let entry = &p.catalog.entries[n];
        let saved = entry.item.uri == catalog::EPISODES_URI;
        let pad = content_inset(width).min(24.);
        let short = h < 450.;
        let hero = (width * 0.34).clamp(144., 220.).min((h * 0.30).max(108.));
        let cover = (hero - 44.).min(width * 0.26);
        let gap = if width < 390. { 12. } else { 18. };
        let about = entry.details.bio.trim();
        let about_lines = if short
            || (!about.contains('\n') && text_width(about, 14., window) <= width - 2. * pad)
        {
            1
        } else {
            3
        };
        let about_h = if about.is_empty() {
            0.
        } else {
            (about_lines * 20 + 10) as f32
        };
        let controls = if saved {
            0.
        } else if short {
            52.
        } else {
            68.
        };
        let top = hero + controls + about_h;
        let start = top + 62.;
        let stride = if p.prefs.settings.dense { 152. } else { 202. };
        let count = self.rows.len();
        let more = entry.data.next.is_some() || entry.data.error.is_some() || entry.data.busy;
        let extent = start + count as f32 * stride + if more || count == 0 { 80. } else { 16. };
        let motion = &mut self.motion[Pane::Main as usize];
        motion.constrain(extent, h);
        if std::mem::take(&mut self.reveal_selection)
            && let Some(i) = self.selected
        {
            motion.jump(start + (i as f32 + 0.5) * stride - h * 0.55);
        }
        let y = motion.y;
        let mut v = viewport(Pane::Main, h, cx).debug_selector(|| "show-page".into());
        if y < hero + 200. {
            let tone = if saved {
                0x087459ff
            } else {
                cover_tone(
                    &entry.item.image,
                    entry.item.art,
                    self.live.is_some(),
                    window,
                    cx,
                )
                .unwrap_or(0x454545ff)
            };
            let dark = glow_base(tone);
            v = v.child(glow_tail(hero - y, dark));
            let title_width = width - 2. * pad - cover - gap;
            let name = &entry.item.name;
            let heading = page_heading(name, title_width, (width * 0.07).clamp(22., 56.), window);
            v = v.child(
                at(-y, hero).child(gradient(180., tone, dark)).child(
                    row()
                        .relative()
                        .size_full()
                        .px(px(pad))
                        .gap(px(gap))
                        .child(
                            discover::picture(&entry.item, cover, self.live.is_some()).shadow_lg(),
                        )
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(5.))
                                .child(label(
                                    if saved { tr::playlist() } else { tr::podcast() },
                                    13.,
                                    INK,
                                ))
                                .child(heading)
                                .when(!entry.item.subtitle.is_empty(), |r| {
                                    r.child(bold(entry.item.subtitle.clone(), 14., INK))
                                }),
                        ),
                ),
            );
        }
        if !saved && y < top {
            let followed = p.playlist_saved(n).unwrap_or_default();
            let saving = entry.details.saving;
            v = v.child(
                at(hero - y, controls).child(
                    row()
                        .size_full()
                        .gap(px(12.))
                        .px(px(pad))
                        .child(
                            clickable("follow-show", Cmd::SaveItem(n), cx)
                                .debug_selector(|| "save-playlist".into())
                                .h(px(33.))
                                .px(px(15.))
                                .rounded_full()
                                .border_1()
                                .border_color(rgb(0x858585))
                                .hover(|s| s.border_color(rgb(INK)))
                                .child(bold(
                                    if saving {
                                        tr::saving()
                                    } else if followed {
                                        tr::following()
                                    } else {
                                        tr::follow()
                                    },
                                    14.,
                                    INK,
                                )),
                        )
                        .child(
                            button(
                                "media-options",
                                "more",
                                24.,
                                SUB,
                                Cmd::Open(Popup::Media(Page::Media(n))),
                                cx,
                            )
                            .debug_selector(|| "media-options".into()),
                        ),
                ),
            );
            if !about.is_empty() {
                let summary =
                    description_preview(about, width - 2. * pad, 14., about_lines, window);
                v = v.child(
                    at(hero + controls - y, about_h).px(px(pad)).child(
                        clickable(
                            "show-about",
                            Cmd::Open(Popup::Description(Page::Media(n))),
                            cx,
                        )
                        .w_full()
                        .child(
                            line_label(summary.unwrap_or_else(|| about.to_owned()), 14., SUB)
                                .line_height(px(20.))
                                .whitespace_normal(),
                        ),
                    ),
                );
            }
        }
        let active_filter = self.podcast.filter;
        let filter = action("episode-filter", Cmd::Open(Popup::EpisodeFilter), cx)
            .debug_selector(|| "episode-filter".into())
            .min_w_0()
            .gap(px(5.))
            .h(px(34.))
            .px(px(6.))
            .child(bold(active_filter.label(), 14., INK).min_w_0())
            .child(icon("down", 13., SUB));
        let order = if self.podcast.oldest_first {
            tr::oldest_first()
        } else if saved {
            tr::date_added()
        } else {
            tr::newest_first()
        };
        let bar = row()
            .size_full()
            .px(px(pad))
            .gap(px(4.))
            .when(!self.filter_open || width >= 490., |s| s.child(filter))
            .child(space())
            .when(self.filter_open, |s| {
                s.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .max_w(px(220.))
                        .h(px(33.))
                        .rounded(px(5.))
                        .bg(rgb(0x2a2a2a))
                        .px(px(7.))
                        .child(self.filter.clone()),
                )
            })
            .child(
                button("filter", "search", 18., SUB, Cmd::Filter, cx)
                    .debug_selector(|| "playlist-filter".into()),
            )
            .child(
                action("episode-order", Cmd::Open(Popup::EpisodeOrder), cx)
                    .debug_selector(|| "episode-order".into())
                    .h(px(34.))
                    .gap(px(7.))
                    .min_w_0()
                    .px(px(5.))
                    .when(width >= 404. && !self.filter_open, |s| {
                        s.child(label(order, 13., SUB).min_w_0())
                    })
                    .child(icon(if width >= 404. { "down" } else { "sort" }, 14., SUB)),
            );
        for i in scroll::visible(start - y, h, stride, count) {
            let id = self.rows[i];
            let track = &p.tracks[id];
            let current = id == p.current;
            let description = track
                .episode
                .as_ref()
                .map(|e| e.description.trim())
                .unwrap_or_default();
            let unplayed = podcast::Filter::Unplayed.includes(track) && !current;
            let card_w = width - pad * 2. - 24.;
            let thumb = if width >= 440. { 86. } else { 60. };
            let title_color = if current { GREEN } else { INK };
            let poster = self.episode_poster.as_ref().filter(|(key, _)| *key == id);
            let cmd = self.card_command(Preview::Track(id), Cmd::Go(Page::Episode(id)));
            let card = track_menu(clickable(("episode-card", i), cmd, cx), id, cx)
                .debug_selector(move || format!("episode-card-{i}"))
                .flex_col()
                .items_start()
                .size_full()
                .p(px(12.))
                .gap(px(8.))
                .when(
                    self.selected == Some(i) || self.column_preview() == Some(Preview::Track(id)),
                    |v| v.bg(rgb(0x292929)),
                )
                .hover(|s| s.bg(rgb(0x242424)))
                .child(
                    row()
                        .w_full()
                        .h(px(54.))
                        .flex_none()
                        .gap(px(12.))
                        .child(
                            div()
                                .relative()
                                .overflow_hidden()
                                .rounded(px(6.))
                                .flex_none()
                                .h(px(54.))
                                .w(px(thumb))
                                .child(if let Some((_, still)) = poster {
                                    div().size_full().child(
                                        img(still.clone())
                                            .w(px(thumb))
                                            .h(px(54.))
                                            .object_fit(ObjectFit::Cover),
                                    )
                                } else if track.image.is_empty() {
                                    row()
                                        .justify_center()
                                        .size_full()
                                        .bg(rgb(0x282828))
                                        .child(icon("radio", 24., SUB))
                                } else {
                                    row().size_full().justify_center().bg(rgb(SIDE)).child(
                                        img(original_art(&track.image))
                                            .size(px(54.))
                                            .flex_none()
                                            .object_fit(ObjectFit::Contain),
                                    )
                                }),
                        )
                        .child(
                            col()
                                .min_w_0()
                                .flex_1()
                                .gap(px(4.))
                                .child(
                                    row()
                                        .gap(px(7.))
                                        .min_w_0()
                                        .when(unplayed, |r| {
                                            r.child(
                                                div()
                                                    .size(px(7.))
                                                    .flex_none()
                                                    .rounded_full()
                                                    .bg(rgb(0x3697ee)),
                                            )
                                        })
                                        .child(
                                            bold(track.title.clone(), 15., title_color)
                                                .min_w_0()
                                                .hover_underline(None),
                                        ),
                                )
                                .child(label(track.artist.clone(), 13., SUB)),
                        ),
                )
                .when(!p.prefs.settings.dense, |s| {
                    let summary = description_preview(description, card_w, 14., 2, window);
                    s.child(
                        div().h(px(40.)).flex_none().w_full().child(
                            line_label(summary.unwrap_or_else(|| description.to_owned()), 14., SUB)
                                .whitespace_normal()
                                .line_height(px(20.)),
                        ),
                    )
                })
                .child(facts(track, card_w, current.then_some(p.position)).w_full())
                .child(space())
                .child(
                    row()
                        .w_full()
                        .flex_none()
                        .gap(px(if width >= 440. { 11. } else { 3. }))
                        .child(episodes::save(id, self.likes.contains(&id), cx))
                        .child(
                            button(
                                ("episode-share", i),
                                "share",
                                18.,
                                SUB,
                                Cmd::CopyLink(Link::Track(id)),
                                cx,
                            )
                            .tooltip(|_, cx| cx.new(|_| Tip(tr::copy_link())).into()),
                        )
                        .child(row_menu(id, i, cx))
                        .child(space())
                        .child(play_episode(id, p, false, cx)),
                );
            v = v.child(
                at(start + i as f32 * stride - y, stride).px(px(pad)).child(
                    div()
                        .size_full()
                        .border_t_1()
                        .border_color(rgba(0xffffff21))
                        .py(px(2.))
                        .child(card),
                ),
            );
        }
        if more {
            v = v.child(discover::more(
                &entry.data,
                Target::Detail(n),
                start + stride * count as f32 - y,
                cx,
            ));
        } else if count == 0 {
            v = v.child(at(start - y + 18., 50.).px(px(pad)).child(label(
                tr::category_empty(),
                15.,
                SUB,
            )));
        }
        v = v.child(
            at((top - y).max(0.), 60.)
                .when(y >= top, |s| s.bg(rgb(BG)))
                .child(bar),
        );
        // Filtering and oldest-first ordering need matches from beyond the
        // first Spotify page. Otherwise only request the next page near its edge.
        if entry.data.next.is_some()
            && !entry.data.busy
            && entry.data.error.is_none()
            && (self.podcast.oldest_first
                || self.podcast.filter != podcast::Filter::All
                || self.filter_open && !self.filter.read(cx).content.is_empty()
                || y + h + stride >= start + stride * count as f32)
        {
            self.load_catalog(Target::Detail(n));
        }
        panel(width).child(v.child(thumb(&self.motion[0], h, Pane::Main, cx)))
    }
}

pub(super) fn chapter(
    id: Id,
    index: usize,
    ch: &podcast::Chapter,
    active: bool,
    compact: bool,
    cx: &Cx,
) -> Stateful<Div> {
    let color = if active { GREEN } else { INK };
    let size = if compact { 42. } else { 57. };
    let pos = stamp(ch.start);
    action(
        (
            if compact {
                "side-chapter"
            } else {
                "episode-chapter"
            },
            index,
        ),
        Cmd::Episode(id, Action::Jump(ch.start)),
        cx,
    )
    .debug_selector(move || {
        format!(
            "{}-chapter-{index}",
            if compact { "side" } else { "episode" }
        )
    })
    .w_full()
    .flex_none()
    .gap(px(12.))
    .p(px(8.))
    .child(
        row()
            .w(px(size * 1.25))
            .h(px(size))
            .relative()
            .overflow_hidden()
            .justify_center()
            .rounded(px(5.))
            .bg(rgb(0x2a2a2a))
            .flex_none()
            .when(!ch.image.is_empty(), |r| {
                r.child(
                    img(original_art(&ch.image))
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
                .child(div().absolute().inset_0().bg(rgba(0x00000088)))
            })
            .child(bold(pos, if compact { 11. } else { 12. }, color).relative()),
    )
    .child(
        col()
            .flex_1()
            .min_w_0()
            .gap(px(4.))
            .child(
                bold(ch.title.clone(), if compact { 14. } else { 15. }, color)
                    .whitespace_normal()
                    .line_height(px(19.))
                    .line_clamp(2),
            )
            .child(label(length(((ch.end - ch.start) / 1000) as u32), 12., SUB)),
    )
}

impl Spot {
    pub(super) fn episode_page(
        &mut self,
        id: Id,
        width: f32,
        h: f32,
        window: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let p = &self.player;
        let t = &p.tracks[id];
        let current = p.current == id;
        let pad = content_inset(width).min(24.);
        let w = width - 2. * pad;
        let short = h < 480.;
        let reading = short && self.podcast.tab != Tab::Description;
        let hero = if reading {
            58.
        } else if short {
            104.
        } else {
            (width * 0.32).clamp(136., 204.).min(h * 0.28)
        };
        let title_size = if reading {
            17.
        } else if short {
            20.
        } else {
            (width * 0.047).clamp(22., 40.)
        };
        let tone =
            cover_tone(&t.image, t.art, self.live.is_some(), window, cx).unwrap_or(0x3e454cff);
        let poster = self
            .episode_poster
            .as_ref()
            .filter(|(key, _)| *key == id)
            .map(|(_, still)| ImageSource::from(still.clone()))
            .or_else(|| (!t.image.is_empty()).then(|| original_art(&t.image)));
        let mut view = panel(width)
            .debug_selector(|| "episode-page".into())
            .child(
                col()
                    .relative()
                    .flex_none()
                    .h(px(hero))
                    .w_full()
                    .overflow_hidden()
                    .justify_end()
                    .bg(rgba(tone))
                    .when_some(poster, |s, image| {
                        s.child(
                            img(image)
                                .absolute()
                                .inset_0()
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        )
                    })
                    .child(gradient(180., 0x00000067, 0x000000e5))
                    .child(
                        col()
                            .relative()
                            .px(px(pad))
                            .pb(px(if short { 10. } else { 16. }))
                            .gap(px(5.))
                            .when(!short, |v| v.child(label(tr::episode(), 13., INK)))
                            .child(
                                bold(
                                    if reading {
                                        single_line_weight(
                                            &t.title,
                                            w,
                                            title_size,
                                            FontWeight::BOLD,
                                            window,
                                        )
                                    } else {
                                        t.title.clone()
                                    },
                                    title_size,
                                    INK,
                                )
                                .whitespace_normal()
                                .line_clamp(2)
                                .line_height(px(title_size * 1.14))
                                .debug_selector(|| "episode-title".into()),
                            )
                            .child(
                                clickable("episode-show", Cmd::Visit(id, Destination::Show), cx)
                                    .debug_selector(|| "episode-show".into())
                                    .child(
                                        bold(t.artist.clone(), 14., INK)
                                            .min_w_0()
                                            .hover_underline(None),
                                    ),
                            ),
                    ),
            )
            .child(
                col()
                    .flex_none()
                    .w_full()
                    .gap(px(7.))
                    .px(px(pad))
                    .pt(px(11.))
                    .when(!reading, |r| {
                        r.child(facts(t, w, current.then_some(p.position)))
                    })
                    .child(
                        row()
                            .w_full()
                            .gap(px(9.))
                            .child(play_episode(id, p, true, cx))
                            .child(episodes::save(id, self.likes.contains(&id), cx))
                            .when_some(
                                self.live.as_ref().filter(|l| {
                                    !matches!(
                                        l.video_source(id),
                                        Some(podcast::video::Source::Missing)
                                    )
                                }),
                                |r, l| r.child(episodes::video_button(id, l, SUB, cx)),
                            )
                            .child(share_button("share-episode", Link::Track(id), SUB, cx))
                            .child(row_menu(id, 0, cx)),
                    ),
            );
        let Some(l) = self.live.as_ref() else {
            return view;
        };
        let details = l.episode_details(id);
        let chapters = l.chapters(id);
        let show_chapters = !chapters.is_empty();
        let tab = self.podcast.tab;
        let mut tabs = row()
            .flex_none()
            .px(px(pad))
            .h(px(if reading { 40. } else { 50. }))
            .w_full()
            .gap(px(if width < 400. { 11. } else { 22. }));
        for (kind, name, key) in [
            (
                Tab::Description,
                tr::episode_description(),
                "episode-description",
            ),
            (Tab::Transcript, tr::transcript(), "episode-transcript"),
            (Tab::Chapters, tr::chapters(), "episode-chapters"),
        ] {
            if kind == Tab::Chapters && !show_chapters && tab != kind {
                continue;
            }
            let on = tab == kind;
            tabs = tabs.child(
                clickable(key, Cmd::Episode(id, Action::Tab(kind)), cx)
                    .debug_selector(move || key.into())
                    .h(px(38.))
                    .min_w_0()
                    .rounded_none()
                    .border_b_2()
                    .border_color(if on {
                        rgb(GREEN).into()
                    } else {
                        transparent_black()
                    })
                    .child(
                        bold(
                            name,
                            if width < 390. { 13. } else { 14. },
                            if on { INK } else { SUB },
                        )
                        .min_w_0()
                        .hover_underline(Some(INK)),
                    ),
            );
        }
        let words = details.and_then(|data| data.words.as_ref());
        if tab == Tab::Transcript
            && !self.podcast.follow
            && current
            && words.is_some_and(|w| w.synced)
        {
            tabs = tabs.child(space()).child(
                button(
                    "follow-episode",
                    "lyrics",
                    17.,
                    INK,
                    Cmd::Episode(id, Action::Transcript),
                    cx,
                )
                .debug_selector(|| "follow-episode".into())
                .tooltip(|_, cx| cx.new(|_| Tip(tr::follow_line())).into()),
            );
        }
        view = view.child(tabs);
        if tab != Tab::Description && details.is_none() {
            let text = if !l.metadata_ready {
                tr::connect_librespot()
            } else if l.finding_video(id) {
                tr::connecting()
            } else {
                tr::request_failed()
            };
            return view.child(
                col()
                    .p(px(pad))
                    .gap(px(14.))
                    .items_start()
                    .child(label(text, 15., SUB).whitespace_normal())
                    .when(l.metadata_ready && !l.finding_video(id), |v| {
                        v.child(pill(
                            "retry-episode",
                            tr::retry(),
                            false,
                            Cmd::Episode(id, Action::Retry),
                            cx,
                        ))
                    }),
            );
        }
        match tab {
            Tab::Description => {
                let text = t
                    .episode
                    .as_ref()
                    .map(|e| e.description.trim())
                    .unwrap_or_default();
                let expanded = self.podcast.expanded;
                let summary = description_preview(text, w, 15., 4, window);
                let long = summary.is_some();
                let shown = if expanded {
                    text
                } else {
                    summary.as_deref().unwrap_or(text)
                };
                view.child(
                    col()
                        .id(("episode-info", id))
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px(px(pad))
                        .pt(px(9.))
                        .pb(px(25.))
                        .items_start()
                        .when(!text.is_empty(), |v| {
                            v.child(
                                div()
                                    .w_full()
                                    .flex_none()
                                    .text_color(rgb(SUB))
                                    .text_size(px(15.))
                                    .line_height(px(22.))
                                    .whitespace_normal()
                                    .child(shown.to_owned()),
                            )
                        })
                        .when(long, |v| {
                            v.child(
                                clickable(
                                    "expand-description",
                                    Cmd::Episode(id, Action::ExpandDescription),
                                    cx,
                                )
                                .debug_selector(|| "expand-description".into())
                                .h(px(34.))
                                .flex_none()
                                .child(
                                    bold(
                                        if expanded {
                                            tr::collapse()
                                        } else {
                                            tr::show_more()
                                        },
                                        14.,
                                        INK,
                                    )
                                    .hover_underline(None),
                                ),
                            )
                        })
                        .child(
                            pill(
                                "episode-all",
                                tr::go_show(),
                                false,
                                Cmd::Visit(id, Destination::Show),
                                cx,
                            )
                            .debug_selector(|| "episode-all".into())
                            .mt(px(22.))
                            .flex_none(),
                        ),
                )
            }
            Tab::Chapters => {
                let active = if current { l.active_chapter(p) } else { None };
                view.child(
                    col()
                        .id(("chapters", id))
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px(px(pad - 6.))
                        .pb(px(16.))
                        .children(
                            chapters
                                .iter()
                                .enumerate()
                                .map(|(i, ch)| chapter(id, i, ch, active == Some(i), false, cx)),
                        )
                        .when(!show_chapters, |el| {
                            el.child(label(tr::category_empty(), 15., SUB))
                        }),
                )
            }
            Tab::Transcript => {
                let Some(words) = words.filter(|w| !w.lines.is_empty()) else {
                    return view.child(
                        label(tr::no_transcript(), 15., SUB)
                            .whitespace_normal()
                            .px(px(pad))
                            .pt(px(12.)),
                    );
                };
                let active = current.then(|| l.current_line(p)).flatten();
                let synced = words.synced;
                let count = words.lines.len();
                let state = self.podcast.transcript.get_or_insert_with(|| {
                    let list = ListState::new(count, ListAlignment::Top, px(160.));
                    let weak = cx.weak_entity();
                    list.set_scroll_handler(move |_, _, cx| {
                        let _ = weak.update(cx, |spot, cx| {
                            if spot.podcast.follow {
                                spot.podcast.follow = false;
                                cx.notify();
                            }
                        });
                    });
                    list
                });
                if state.item_count() != count {
                    state.reset(count);
                    self.podcast.active_line = None;
                }
                if self.podcast.follow
                    && self.podcast.active_line != active
                    && let Some(i) = active
                {
                    let before = if h - hero > 460. && w > 420. {
                        i.saturating_sub(1)
                    } else {
                        i
                    };
                    state.scroll_to(ListOffset {
                        item_ix: before,
                        offset_in_item: px(0.),
                    });
                    self.podcast.active_line = active;
                }
                let weak = cx.weak_entity();
                let cues = list(state.clone(), move |i, _, cx| {
                    weak.update(cx, |s, cx| {
                        let Some(info) = s.live.as_ref().and_then(|l| l.episode_details(id)) else {
                            return div().into_any_element();
                        };
                        let Some(words) = &info.words else {
                            return div().into_any_element();
                        };
                        let Some((ms, text)) = words.lines.get(i) else {
                            return div().into_any_element();
                        };
                        let prev = i.checked_sub(1).map(|p| words.lines[p].0);
                        let heading = info
                            .headings
                            .partition_point(|(start, _)| start <= ms)
                            .checked_sub(1)
                            .map(|index| &info.headings[index])
                            .filter(|(at, _)| prev.is_none_or(|last| last < *at));
                        let on = active == Some(i);
                        let mut content = col()
                            .min_w_0()
                            .w_full()
                            .px(px(9.))
                            .py(px(9.))
                            .gap(px(4.))
                            .rounded(px(6.))
                            .when(on, |v| v.bg(rgba(0xffffff12)));
                        if synced || heading.is_some() {
                            content = content.child(
                                row()
                                    .gap(px(6.))
                                    .w_full()
                                    .when(synced, |r| {
                                        r.child(
                                            bold(stamp(*ms), 12., if on { GREEN } else { SUB })
                                                .flex_none(),
                                        )
                                    })
                                    .when_some(heading, |r, (_, name)| {
                                        r.child(bold(name.clone(), 12., INK).min_w_0())
                                    }),
                            );
                        }
                        content = content.child(
                            div()
                                .text_size(px(15.))
                                .line_height(px(21.))
                                .whitespace_normal()
                                .text_color(rgb(if active.is_some_and(|index| index > i) {
                                    SUB
                                } else {
                                    INK
                                }))
                                .child(text.clone()),
                        );
                        div()
                            .w_full()
                            .px(px(pad - 8.))
                            .child(if synced {
                                action(("episode-cue", i), Cmd::Episode(id, Action::Jump(*ms)), cx)
                                    .debug_selector(move || format!("transcript-{i}"))
                                    .w_full()
                                    .child(content)
                                    .into_any_element()
                            } else {
                                content.into_any_element()
                            })
                            .into_any_element()
                    })
                    .unwrap_or_else(|_| div().into_any_element())
                });
                view.child(
                    div()
                        .debug_selector(|| "transcript-lines".into())
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(cues.size_full()),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{description_preview, text_width};
    use gpui::{TestAppContext, font, px};

    #[gpui::test]
    fn episode_preview_accounts_for_wrapped_words_and_paragraphs(cx: &mut TestAppContext) {
        let cx = cx.add_empty_window();
        cx.update(|window, _| {
            let preview =
                |text: &str, width, lines| description_preview(text, width, 15., lines, window);
            assert!(preview("Опис\n\nТретій рядок", 320., 3).is_none());
            assert_eq!(
                preview("Перший\nДругий\nТретій", 320., 2).unwrap(),
                "Перший\nДругий…"
            );
            assert!(
                preview("Опис\n\nТретій рядок", 320., 2)
                    .unwrap()
                    .ends_with("\n…")
            );
            for width in [138., 212., 384., 610.] {
                let text = "Новий випуск 🎙️ Розмова про програмування й застосунки. ".repeat(20);
                for lines in [1, 2, 4] {
                    let shown = preview(&text, width, lines).unwrap();
                    assert!(shown.ends_with('…'));
                    let mut run = window.text_style().to_run(shown.len());
                    run.font = font("Inter");
                    let layout = window
                        .text_system()
                        .shape_text(shown.clone().into(), px(15.), &[run], Some(px(width)), None)
                        .unwrap();
                    let height: usize = layout
                        .iter()
                        .map(|line| line.wrap_boundaries().len() + 1)
                        .sum();
                    assert!(height <= lines, "{height} lines at {width}: {shown}");
                    let last = shown.lines().last().unwrap();
                    assert!(text_width(last, 15., window) <= width, "{last} at {width}");
                }
            }
        });
    }
}
