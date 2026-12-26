use super::emoji::biography;
use super::*;
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn bio_preview(text: &str, size: f32, line_height: f32, color: u32) -> Div {
    // GPUI clamps each paragraph separately. Flatten breaks in the preview
    // and cap shaping work without splitting emoji or changing the full bio.
    let mut clusters = text.graphemes(true);
    let prefix = clusters.by_ref().take(512).collect::<String>();
    let mut preview = prefix.split_whitespace().collect::<Vec<_>>().join(" ");
    if clusters.next().is_some() {
        preview.push('…');
    }
    div()
        .text_size(px(size))
        .line_height(px(line_height))
        .line_clamp(3)
        .max_h(px(3. * line_height))
        .overflow_hidden()
        .text_ellipsis()
        .child(biography(&preview, size, color))
}

pub(super) fn verified_badge(id: &'static str, size: f32, color: u32) -> Stateful<Div> {
    row()
        .id(id)
        .debug_selector(move || id.into())
        .relative()
        .size(px(size))
        .flex_none()
        .justify_center()
        // The check is a cutout. Keep it legible over light artist photos.
        .child(
            div()
                .absolute()
                .size(px(size * 0.66))
                .rounded_full()
                .bg(rgb(BG)),
        )
        .child(icon("verified", size, color))
        .tooltip(|_, cx| cx.new(|_| Tip(tr::verified_artist())).into())
}

pub(super) fn rank_badge(rank: u32) -> Div {
    bold(tr::world_rank(rank), 13., INK)
        .bg(rgb(0x125db2))
        .rounded_full()
        .px(px(11.))
        .py(px(4.))
        .flex_none()
}
fn photo(url: &str, w: f32, h: f32) -> Stateful<Img> {
    img(original_art(url))
        .id("artist-photo-image")
        .with_loading(|| skeleton::block(9.).size_full().into_any_element())
        .w(px(w))
        .h(px(h))
        .flex_none()
        .object_fit(ObjectFit::Contain)
        .rounded(px(9.))
        .with_fallback(move || {
            row()
                .justify_center()
                .w(px(w))
                .h(px(h))
                .child(label(tr::photo_unavailable(), 15., SUB))
                .into_any_element()
        })
}
fn controls(n: usize, d: &catalog::Details, cx: &Cx) -> Div {
    row()
        .w_full()
        .justify_center()
        .gap(px(18.))
        .child(
            button(
                "prev-photo",
                "left",
                18.,
                INK,
                Cmd::CyclePhoto(n, false),
                cx,
            )
            .debug_selector(|| "prev-photo".into())
            .bg(rgb(0x303030))
            .rounded_full(),
        )
        .child(label(
            format!("{} / {}", d.photo_index + 1, d.gallery.len()),
            14.,
            INK,
        ))
        .child(
            button(
                "next-photo",
                "right",
                18.,
                INK,
                Cmd::CyclePhoto(n, true),
                cx,
            )
            .debug_selector(|| "next-photo".into())
            .bg(rgb(0x303030))
            .rounded_full(),
        )
}
fn gallery_button(n: usize, next: bool, cx: &Cx) -> Stateful<Div> {
    let (id, arrow) = if next {
        ("next-photo", "right")
    } else {
        ("prev-photo", "left")
    };
    button(id, arrow, 21., INK, Cmd::CyclePhoto(n, next), cx)
        .debug_selector(move || id.into())
        .rounded_full()
        .bg(rgba(0x00000088))
}

fn fact_row(fact: &catalog::ArtistFact) -> Div {
    use catalog::ArtistFact::*;
    let (symbol, text) = match fact {
        Verified => ("verified", tr::verified_artist()),
        Releases(text) => ("album", text.as_str()),
        EditorialPlaylists(text) => ("list", text.as_str()),
        Tours(text) => ("ticket", text.as_str()),
        Registered(text) => ("artist", text.as_str()),
        FreshFinds(text) => ("note", text.as_str()),
    };
    let color = if matches!(fact, Verified) {
        0xbfeacb
    } else {
        SUB
    };
    row()
        .items_start()
        .w_full()
        .flex_none()
        .gap(px(12.))
        .child(icon(symbol, 16., color).mt(px(2.)))
        .child(
            space()
                .text_size(px(14.))
                .line_height(px(20.))
                .text_color(rgb(SUB))
                .whitespace_normal()
                .child(text.to_owned()),
        )
}

fn artist_details(facts: &catalog::ArtistFacts) -> Div {
    let section = col().w_full().flex_none().mt(px(10.)).gap(px(12.));
    if facts.rows.is_empty() {
        return section
            .debug_selector(|| "loading-artist-facts".into())
            .child(skeleton::line(0.52, 16.))
            .child(skeleton::line(0.95, 13.))
            .child(skeleton::line(0.78, 13.));
    }
    section
        .debug_selector(|| "artist-facts".into())
        .child(
            row()
                .flex_wrap()
                .gap(px(8.))
                .child(bold(tr::artist_details(), 16., INK))
                .child(
                    bold(tr::beta(), 11., SIDE)
                        .rounded(px(4.))
                        .px(px(6.))
                        .py(px(2.))
                        .bg(rgb(GREEN)),
                ),
        )
        .child(
            col()
                .w_full()
                .flex_none()
                .rounded(px(8.))
                .p(px(16.))
                .bg(rgb(0x1f1f1f))
                .gap(px(14.))
                .children(facts.rows.iter().map(fact_row)),
        )
}

fn audience(profile: &catalog::ArtistProfile) -> Div {
    let mut list = col()
        .w(px(186.))
        .flex_none()
        .gap(px(20.))
        .debug_selector(|| "artist-audience".into());
    for (number, title) in [
        (profile.followers, tr::artist_followers()),
        (profile.listeners, tr::artist_listeners()),
    ] {
        if let Some(value) = number {
            let size = if value >= 100_000_000 { 24. } else { 28. };
            list = list.child(
                col()
                    .child(bold(tr::grouped(value), size, INK))
                    .child(label(title, 14., SUB)),
            );
        }
    }
    if !profile.cities.is_empty() {
        list = list.child(
            col()
                .gap(px(13.))
                .debug_selector(|| "listener-cities".into())
                .child(bold(tr::listener_cities(), 14., INK))
                .children(profile.cities.iter().map(|city| {
                    col()
                        .child(bold(city.name.clone(), 14., INK).whitespace_normal())
                        .child(label(tr::city_count(tr::grouped(city.listeners)), 13., SUB))
                })),
        );
    }
    if !profile.links.is_empty() {
        list =
            list.child(col().items_start().children(
                profile.links.iter().enumerate().map(|(i, (name, url))| {
                    external_link(("social", i), name.clone(), url.clone())
                }),
            ));
    }
    list
}

impl Spot {
    pub(super) fn artist_preview(
        &self,
        n: usize,
        width: f32,
        height: f32,
        cx: &Cx,
    ) -> Stateful<Div> {
        let entry = &self.player.catalog.entries[n];
        let d = &entry.details;
        let inset = (width * 0.065).clamp(20., 40.);
        let image = d.gallery.first().unwrap_or(&entry.item.image);
        let mut card = clickable("about", Cmd::About(n), cx)
            .debug_selector(|| "artist-card".into())
            .relative()
            .mt(px(12.))
            .w(px(width))
            .h(px(height))
            .overflow_hidden()
            .rounded(px(9.))
            .bg(rgb(0x242424));
        if !image.is_empty() {
            card = card.child(
                img(original_art(image))
                    .id("about-cover")
                    .with_loading(|| skeleton::block(9.).size_full().into_any_element())
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .rounded(px(9.)),
            );
        } else if self.live.is_none() {
            card = card.child(cover(entry.item.art, width).h(px(height)).rounded(px(9.)));
        }
        let profile = d.artist_profile.as_deref();
        let stats = if let Some(value) = profile.and_then(|p| p.listeners) {
            tr::artist_monthly(tr::grouped(value))
        } else if entry.item.has_subtitle() {
            entry.item.subtitle_text()
        } else {
            entry.item.name.clone()
        };
        card.child(gradient(180., 0x0000000a, 0x000000dc).rounded(px(9.)))
            .child(
                col()
                    .absolute()
                    .left(px(inset))
                    .right(px(inset))
                    .bottom(px(inset))
                    .gap(px(9.))
                    .child(bold(stats, 16., INK))
                    .when(!d.bio.is_empty(), |s| {
                        s.child(
                            bio_preview(&d.bio, 15., 22., INK)
                                .debug_selector(|| "artist-preview".into()),
                        )
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(9.))
                    .hover(|s| s.bg(rgba(0xffffff0a))),
            )
            .child(corners_on(BG))
    }

    pub(super) fn about(&self, n: usize, width: f32, height: f32, cx: &Cx) -> Div {
        let entry = &self.player.catalog.entries[n];
        let d = &entry.details;
        let w = (width - 72.).min(768.);
        let h = (height - 72.).min(780.);
        let photo_h = (w * 0.5625).min(h * 0.56);
        let mut body = col().id(("about", n)).size_full().overflow_y_scroll();
        if let Some(url) = d.gallery.get(d.photo_index) {
            body = body.child(
                row()
                    .relative()
                    .flex_none()
                    .w_full()
                    .h(px(photo_h))
                    .bg(rgb(SIDE))
                    .child(
                        clickable("artist-photo", Cmd::Open(Popup::Photo(n)), cx)
                            .debug_selector(|| "artist-photo".into())
                            .size_full()
                            .tooltip(|_, cx| cx.new(|_| Tip(tr::photos())).into())
                            .child(photo(url, w, photo_h)),
                    )
                    .when(d.gallery.len() > 1, |s| {
                        s.child(
                            gallery_button(n, false, cx)
                                .absolute()
                                .left(px(16.))
                                .top(px(photo_h * 0.5 - 16.)),
                        )
                        .child(
                            gallery_button(n, true, cx)
                                .absolute()
                                .right(px(16.))
                                .top(px(photo_h * 0.5 - 16.)),
                        )
                        .child(
                            label(
                                format!("{} / {}", d.photo_index + 1, d.gallery.len()),
                                13.,
                                INK,
                            )
                            .absolute()
                            .bottom(px(12.))
                            .right(px(16.))
                            .px(px(9.))
                            .py(px(4.))
                            .rounded_full()
                            .bg(rgba(0x000000aa)),
                        )
                    }),
            );
        }
        let info = col()
            .debug_selector(|| "artist-info".into())
            .min_w_0()
            .flex_1()
            .gap(px(14.))
            .child(
                row()
                    .gap(px(7.))
                    .child(bold(entry.item.name.clone(), 22., INK).min_w_0())
                    .when(d.verified, |s| {
                        s.child(verified_badge("about-verified", 18., 0xbfeacb))
                    }),
            )
            .when_some(d.world_rank, |s, rank| {
                s.child(row().child(rank_badge(rank)))
            })
            .when(!d.bio.is_empty(), |s| {
                s.child(
                    div()
                        .w_full()
                        .flex_none()
                        .text_size(px(16.))
                        .line_height(px(25.))
                        .debug_selector(|| "full-bio".into())
                        .child(biography(&d.bio, 16., 0xe5e5e5)),
                )
            })
            .when_some(
                d.artist_facts.as_deref().filter(|facts| {
                    !facts.rows.is_empty() || (facts.page.busy && !facts.page.loaded)
                }),
                |s, facts| s.child(artist_details(facts)),
            );
        body = body.child(
            row()
                .items_start()
                .w_full()
                .flex_none()
                .p(px(32.))
                .gap(px(26.))
                .when_some(d.artist_profile.as_deref(), |s, p| s.child(audience(p)))
                .child(info),
        );
        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_center()
            .child(
                clickable("artist-backdrop", Cmd::History(false), cx)
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(rgba(0x000000b5))
                    .cursor_default(),
            )
            .child(
                col()
                    .relative()
                    .w(px(w))
                    .h(px(h))
                    .occlude()
                    .rounded(px(10.))
                    .overflow_hidden()
                    .bg(rgb(BG))
                    .shadow_lg()
                    .child(body)
                    .child(
                        button("artist-back", "close", 16., INK, Cmd::History(false), cx)
                            .occlude()
                            .debug_selector(|| "artist-back".into())
                            .absolute()
                            .top(px(12.))
                            .right(px(12.))
                            .bg(rgba(0x000000b0))
                            .rounded_full()
                            .tooltip(|_, cx| cx.new(|_| Tip(tr::view_artist())).into()),
                    ),
            )
    }
    pub(super) fn photo_view(&self, n: usize, width: f32, height: f32, cx: &Cx) -> Div {
        let entry = &self.player.catalog.entries[n];
        let d = &entry.details;
        col()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x050505f7))
            .items_center()
            .justify_between()
            .p(px(18.))
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .px(px(10.))
                    .child(bold(entry.item.name.clone(), 18., INK))
                    .child(
                        button("close-photo", "close", 21., INK, Cmd::Close, cx)
                            .rounded_full()
                            .bg(rgb(0x292929)),
                    ),
            )
            .when_some(d.gallery.get(d.photo_index), |el, url| {
                el.child(photo(url, width - 50., height - 132.))
            })
            .child(if d.gallery.len() > 1 {
                controls(n, d, cx)
            } else {
                div().h(px(32.))
            })
    }
}
