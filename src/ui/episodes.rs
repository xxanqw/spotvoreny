use super::*;
use crate::podcast::{Action, Latest, video};

type OptionRow = (&'static str, String, Cmd, bool);

fn save_label(saved: bool) -> &'static str {
    if saved {
        tr::remove_library()
    } else {
        tr::add_library()
    }
}

pub(super) fn save(id: Id, saved: bool, cx: &Cx) -> Stateful<Div> {
    button(
        ("save-episode", id),
        if saved { "saved" } else { "save" },
        18.,
        if saved { GREEN } else { SUB },
        Cmd::Like(id),
        cx,
    )
    .debug_selector(move || format!("save-episode-{id}"))
    .tooltip(move |_, cx| cx.new(|_| Tip(save_label(saved))).into())
}

pub(super) fn progress(t: &Track, active: Option<u32>) -> Option<Div> {
    let fraction = if let Some(position) = active {
        position as f32 / t.seconds.max(1) as f32
    } else {
        let details = t.episode.as_ref()?;
        if details.finished {
            1.
        } else {
            details.resume_ms? as f32 / t.duration_ms().max(1) as f32
        }
    };
    (fraction > 0.).then(|| {
        div()
            .debug_selector(|| "episode-progress".into())
            .w_full()
            .h(px(3.))
            .mt(px(3.))
            .rounded_full()
            .bg(rgba(0xffffff33))
            .child(
                div()
                    .h_full()
                    .rounded_full()
                    .bg(rgb(GREEN))
                    .w(relative(fraction.min(1.))),
            )
    })
}

pub(super) fn skip(forward: bool, cx: &Cx) -> Stateful<Div> {
    let (id, icon_name) = if forward {
        ("skip-ahead", "forward-15")
    } else {
        ("skip-back", "back-15")
    };
    button(id, icon_name, 22., SUB, Cmd::SkipEpisode(forward), cx)
        .debug_selector(move || id.into())
        .tooltip(move |_, cx| {
            cx.new(|_| Tip(if forward { "+0:15" } else { "−0:15" }))
                .into()
        })
}

pub(super) fn show_options(id: usize, cx: &Cx) -> Stateful<Div> {
    button(
        ("show-options", id),
        "more",
        18.,
        INK,
        Cmd::Open(Popup::Media(Page::Media(id))),
        cx,
    )
    .debug_selector(move || format!("show-options-{id}"))
    .rounded_full()
    .bg(rgba(0x000000bb))
    .tooltip(|_, cx| cx.new(|_| Tip(tr::actions())).into())
}

fn video_label(l: &live::Live, id: Id) -> (&'static str, &'static str) {
    if l.watching(id) {
        ("speaker", tr::audio_only())
    } else if l.finding_video(id) {
        ("more", tr::connecting())
    } else {
        match l.video_source(id) {
            Some(podcast::video::Source::Native(_)) => ("video", tr::watch_video()),
            Some(podcast::video::Source::Spotify) => ("external", tr::open_in_spotify()),
            _ => ("video", tr::find_video()),
        }
    }
}

fn video_action_label(text: &'static str) -> String {
    if text == tr::open_in_spotify() {
        format!("{} · Spotify", tr::watch_video())
    } else {
        text.to_owned()
    }
}

pub(super) fn video_button(id: Id, l: &live::Live, color: u32, cx: &Cx) -> Stateful<Div> {
    let (name, text) = video_label(l, id);
    button(
        "watch-episode",
        name,
        20.,
        color,
        Cmd::Episode(id, Action::Watch),
        cx,
    )
    .debug_selector(|| "watch-episode".into())
    .map(|s| full_text_tip(s, &video_action_label(text)))
}

pub(super) fn video_switch(id: Id, l: &live::Live, cx: &Cx) -> Stateful<Div> {
    let (name, text) = video_label(l, id);
    clickable("switch-episode-video", Cmd::Episode(id, Action::Watch), cx)
        .debug_selector(|| "watch-episode".into())
        .rounded_full()
        .h(px(34.))
        .px(px(13.))
        .gap(px(8.))
        .bg(rgba(0x000000aa))
        .hover(|s| s.bg(rgba(0x000000dd)))
        .child(icon(name, 16., INK))
        .child(bold(video_action_label(text), 13., INK))
}

pub(super) fn controls(id: Id, live: &live::Live, width: f32, window: &Window, cx: &Cx) -> Div {
    let (name, text) = video_label(live, id);
    let video =
        live.metadata_ready && !matches!(live.video_source(id), Some(video::Source::Missing));
    let (key, action, glyph, caption) = if live.chapters(id).is_empty() {
        (
            "side-episode-transcript",
            Action::Transcript,
            "lyrics",
            tr::transcript(),
        )
    } else {
        (
            "side-episode-chapters",
            Action::Chapters,
            "list",
            tr::chapters(),
        )
    };
    let room = width - 32. - if video { 8. } else { 0. };
    let measure =
        |label: &str, size| text_width_weight(label, size, FontWeight::BOLD, window).ceil();
    let labels = measure(caption, 13.) + if video { measure(text, 13.) } else { 0. };
    let count = if video { 2. } else { 1. };
    // Keep the action names readable at fractional scales. On very narrow
    // panels use the video icon with a tooltip before clipping either label.
    let icons = labels + count * 46. <= room;
    let tight = labels + count * 22. > room;
    let size = if tight { 12. } else { 13. };
    let pad = if tight { 8. } else { 11. };
    let video_icon = video && measure(text, size) + measure(caption, size) + 4. * pad > room;
    let caption_icon = measure(caption, size) + 2. * pad + if video_icon { 32. } else { 0. } > room;
    let chip = |key: &'static str, cmd: Action, glyph: &'static str, label: &'static str| {
        let icon_only = if cmd == Action::Watch {
            video_icon
        } else {
            caption_icon
        };
        clickable(key, Cmd::Episode(id, cmd), cx)
            .debug_selector(move || key.into())
            .rounded_full()
            .min_w_0()
            .gap(px(7.))
            .h(px(32.))
            .px(px(if icon_only { 8. } else { pad }))
            .bg(rgba(0xffffff1a))
            .hover(|r| r.bg(rgba(0xffffff29)))
            .when(icons || icon_only, |el| el.child(icon(glyph, 16., INK)))
            .when(!icon_only, |el| el.child(bold(label, size, INK).min_w_0()))
    };
    row()
        .mx(px(16.))
        .flex_none()
        .gap(px(8.))
        .when(video, |r| {
            r.child(full_text_tip(
                chip("side-episode-video", Action::Watch, name, text),
                &video_action_label(text),
            ))
        })
        .child(full_text_tip(chip(key, action, glyph, caption), caption))
}

pub(super) fn info(
    player: &Player,
    live: &live::Live,
    width: f32,
    window: &Window,
    cx: &Cx,
) -> Div {
    let id = player.current;
    let chapters = live.chapters(id);
    let active = live.active_chapter(player);
    let start = active
        .unwrap_or(0)
        .saturating_sub(1)
        .min(chapters.len().saturating_sub(3));
    let mut details = col().mx(px(16.)).gap(px(14.)).flex_none();
    if !chapters.is_empty() {
        let all = format!("{} ({})", tr::show_all(), chapters.len());
        let room = width - 64. - 12.;
        let full = text_width_weight(&all, 13., FontWeight::BOLD, window).ceil();
        let compact =
            full + text_width_weight(tr::chapters(), 16., FontWeight::BOLD, window) > room;
        let action = if compact {
            chapters.len().to_string()
        } else {
            all.clone()
        };
        let reserved = if compact {
            text_width_weight(&action, 13., FontWeight::BOLD, window).ceil() + 16.
        } else {
            full
        };
        let heading = single_line_weight(
            tr::chapters(),
            room - reserved,
            16.,
            FontWeight::BOLD,
            window,
        );
        details = details.child(
            col()
                .p(px(8.))
                .gap(px(4.))
                .rounded(px(9.))
                .bg(rgb(0x1f1f1f))
                .child(
                    row()
                        .w_full()
                        .h(px(36.))
                        .gap(px(6.))
                        .px(px(8.))
                        .child(bold(heading, 16., INK).min_w_0())
                        .child(space())
                        .child(
                            clickable(
                                "all-episode-chapters",
                                Cmd::Episode(id, Action::Chapters),
                                cx,
                            )
                            .debug_selector(|| "all-episode-chapters".into())
                            .flex_none()
                            .map(|s| full_text_tip(s, &all))
                            .child(bold(action, 13., SUB).hover_underline(Some(INK)))
                            .when(compact, |s| s.child(icon("right", 14., SUB))),
                        ),
                )
                .children(
                    chapters
                        .iter()
                        .enumerate()
                        .skip(start)
                        .take(3)
                        .map(|(i, ch)| {
                            podcast_page::chapter(id, i, ch, active == Some(i), true, cx)
                        }),
                ),
        );
    }
    details
        .when_some(
            player
                .track()
                .episode
                .as_ref()
                .filter(|e| !e.description.is_empty()),
            |v, e| {
                let description = e.description.trim();
                let summary =
                    podcast_page::description_preview(description, width - 64., 14., 4, window);
                v.child(
                    clickable(
                        "side-episode-description",
                        Cmd::Episode(id, Action::Tab(podcast::Tab::Description)),
                        cx,
                    )
                    .debug_selector(|| "side-episode-description".into())
                    .w_full()
                    .rounded(px(9.))
                    .p(px(16.))
                    .bg(rgb(0x1f1f1f))
                    .child(
                        col()
                            .w_full()
                            .gap(px(10.))
                            .child(bold(tr::episode_description(), 15., INK))
                            .child(
                                line_label(
                                    summary.unwrap_or_else(|| description.to_owned()),
                                    14.,
                                    SUB,
                                )
                                .whitespace_normal()
                                .line_height(px(20.)),
                            )
                            .child(bold(tr::show_more(), 13., INK).hover_underline(None)),
                    ),
                )
            },
        )
        .mb(px(16.))
}

impl Spot {
    pub(super) fn episode_actions(&self, id: Id, rows: &mut Vec<OptionRow>) {
        let current = self.player.current == id;
        let playing = current && self.playing_or_buffering();
        let saved = self.likes.contains(&id);
        let t = &self.player.tracks[id];
        rows.push((
            if playing { "pause" } else { "play" },
            tr::play_pause().into(),
            if current {
                Cmd::Toggle
            } else {
                Cmd::PlaySingle(id)
            },
            false,
        ));
        if let Some(l) = &self.live {
            rows.push((
                "lyrics",
                tr::transcript().into(),
                Cmd::Episode(id, Action::Transcript),
                self.page == Page::Episode(id) && self.podcast.tab == podcast::Tab::Transcript,
            ));
            if !matches!(l.video_source(id), Some(video::Source::Missing)) {
                let (icon, text) = video_label(l, id);
                rows.push((
                    icon,
                    video_action_label(text),
                    Cmd::Episode(id, Action::Watch),
                    l.watching(id),
                ));
            }
        }
        rows.push((
            if saved { "saved" } else { "save" },
            save_label(saved).into(),
            Cmd::Like(id),
            saved,
        ));
        if !matches!(self.page, Page::Media(n) if self.player.catalog.entries[n].item.uri == t.album_uri)
        {
            rows.push((
                "radio",
                tr::go_show().into(),
                Cmd::Visit(id, Destination::Show),
                false,
            ));
        }
    }

    pub(super) fn show_actions(&self, n: usize, rows: &mut Vec<OptionRow>) {
        let page = Page::Media(n);
        if self.page != page {
            rows.push(("radio", tr::go_show().into(), Cmd::Go(page), false));
        }
        rows.push((
            "play",
            tr::play_latest().into(),
            Cmd::Latest(n, Latest::Play),
            false,
        ));
        if !self.live.as_ref().is_some_and(live::Live::dj_active) {
            rows.push((
                "add",
                tr::queue_latest().into(),
                Cmd::Latest(n, Latest::Queue),
                false,
            ));
        }
    }
}
