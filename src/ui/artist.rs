use super::*;
use unicode_properties::emoji::UnicodeEmoji;
use unicode_segmentation::UnicodeSegmentation;

fn bio_runs(text: &str, color: u32) -> Vec<TextRun> {
    let mut runs: Vec<TextRun> = vec![];
    for cluster in text.graphemes(true) {
        let first = cluster.chars().next().unwrap();
        let emoji = first.is_emoji_char()
            && !cluster.contains('\u{fe0e}')
            && (cluster.contains(['\u{fe0f}', '\u{20e3}'])
                || (!first.is_ascii() && !matches!(first, '©' | '®' | '™')));
        // GPUI 0.2 on Linux drops primary fonts without a Latin 'm'. Use
        // Noto Sans as the base so Cosmic Text can select Noto Color Emoji
        // via fallback, preserving the whole grapheme (flags, skin tones, ZWJ).
        let family = if emoji { "Noto Sans" } else { "Inter" };
        if let Some(last) = runs.last_mut()
            && last.font.family.as_ref() == family
        {
            last.len += cluster.len()
        } else {
            runs.push(TextRun {
                len: cluster.len(),
                font: font(family),
                color: rgb(color).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            });
        }
    }
    runs
}

fn biography(text: &str, color: u32) -> StyledText {
    StyledText::new(text.to_owned()).with_runs(bio_runs(text, color))
}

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
        .child(biography(&preview, color))
}

pub(super) fn rank_badge(rank: u32) -> Div {
    bold(format!("№ {rank} у світі"), 13., INK)
        .bg(rgb(0x125db2))
        .rounded_full()
        .px(px(11.))
        .py(px(4.))
        .flex_none()
}
fn photo(url: &str, w: f32, h: f32) -> Img {
    img(original_art(url))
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
                .child(label("Фото недоступне", 15., SUB))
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
impl Spot {
    pub(super) fn about(&self, n: usize, width: f32, cx: &Cx) -> Div {
        let entry = &self.player.catalog.entries[n];
        let item = &entry.item;
        let d = &entry.details;
        let wide = width >= 740.;
        let size = if wide {
            (width * 0.39).min(484.)
        } else {
            (width - 48.).min(320.)
        };
        let portrait = col()
            .flex_none()
            .w(px(size))
            .gap(px(12.))
            .when_some(d.gallery.get(d.photo_index), |el, url| {
                el.child(
                    clickable("artist-photo", Cmd::Open(Popup::Photo(n)), cx)
                        .debug_selector(|| "artist-photo".into())
                        .relative()
                        .size(px(size))
                        .bg(rgb(0x191919))
                        .rounded(px(9.))
                        .child(photo(url, size, size))
                        .child(
                            row()
                                .absolute()
                                .bottom(px(12.))
                                .right(px(12.))
                                .size(px(34.))
                                .bg(rgba(0x000000aa))
                                .rounded_full()
                                .justify_center()
                                .child(icon("expand", 16., INK)),
                        ),
                )
            })
            .when(d.gallery.len() > 1, |el| el.child(controls(n, d, cx)))
            .when(d.gallery.is_empty(), |el| {
                el.child(art_shape(
                    &item.image,
                    item.art,
                    size,
                    self.live.is_some(),
                    true,
                ))
            });
        let info = col()
            .min_w_0()
            .gap(px(14.))
            .items_start()
            .when(wide, |el| el.flex_1())
            .when(!wide, |el| el.w_full().flex_none())
            .child(
                row()
                    .gap(px(12.))
                    .child(bold("Про виконавця", 15., SUB))
                    .when_some(d.world_rank, |el, rank| el.child(rank_badge(rank))),
            )
            .child(
                bold(item.name.clone(), if wide { 38. } else { 30. }, INK)
                    .whitespace_normal()
                    .line_clamp(3),
            )
            .when(
                !item.subtitle.is_empty() && item.subtitle != item.kind.title(),
                |el| el.child(label(item.subtitle.clone(), 15., SUB)),
            )
            .when(!d.bio.is_empty(), |el| {
                el.child(
                    div()
                        .w_full()
                        .flex_none()
                        .mt(px(6.))
                        .text_size(px(16.))
                        .line_height(px(25.))
                        .debug_selector(|| "full-bio".into())
                        .child(biography(&d.bio, 0xe5e5e5)),
                )
            });
        panel(width).child(
            col()
                .id(("about", n))
                .overflow_y_scroll()
                .min_h_0()
                .size_full()
                .p(px(24.))
                .gap(px(22.))
                .child(
                    clickable("artist-back", Cmd::History(false), cx)
                        .flex_none()
                        .gap(px(10.))
                        .child(icon("left", 15., SUB))
                        .child(bold("До виконавця", 14., SUB).hover(|s| s.text_color(rgb(INK)))),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .w_full()
                        .gap(px(if wide { 30. } else { 18. }))
                        .when(wide, |s| s.flex_row().items_start())
                        .when(!wide, |s| s.flex_col().items_center())
                        .when(!d.gallery.is_empty() || self.live.is_none(), |s| {
                            s.child(portrait)
                        })
                        .child(info),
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

#[cfg(test)]
mod tests {
    use super::{INK, bio_runs};
    #[test]
    fn emoji_runs_keep_clusters_and_do_not_style_numbers() {
        let runs = bio_runs("Топ 10 🇺🇦👩🏽‍🎤🔥 2026", INK);
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[1].len, "🇺🇦👩🏽‍🎤🔥".len());
        assert_eq!(runs[0].font.family.as_ref(), "Inter");
        assert_eq!(runs[2].font.family.as_ref(), "Inter");
    }
}
