use super::*;
use tr::Language;

pub(crate) struct LanguagePicker {
    field: Entity<TextInput>,
    results: Vec<Language>,
    highlight: Option<usize>,
    scroll: ScrollHandle,
}

impl LanguagePicker {
    pub fn new(cx: &mut Cx) -> Self {
        let field = cx.new(|cx| TextInput::new(tr::search_language, cx));
        cx.subscribe(&field, |s, field, _: &input::TextChanged, cx| {
            s.languages.filter(&field.read(cx).content);
            cx.notify();
        })
        .detach();
        Self {
            field,
            results: vec![],
            highlight: None,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn open(&mut self, w: &mut Window, cx: &mut Cx) {
        self.field.update(cx, |f, _| f.reset());
        self.filter("");
        self.field.focus_handle(cx).focus(w);
    }

    fn filter(&mut self, input: &str) {
        let query = input.trim().to_lowercase().replace('_', "-");
        self.results = tr::LANGUAGES
            .iter()
            .copied()
            .filter(|l| l.matches(&query))
            .collect();
        let current = tr::current();
        self.results.sort_by_key(|&l| {
            let priority = if query.is_empty() {
                l == current
            } else {
                l.info().code.eq_ignore_ascii_case(&query)
                    || l.locale().eq_ignore_ascii_case(&query)
            };
            (!priority, l.info().english)
        });
        self.highlight = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
    }

    pub fn key(&mut self, key: &str) -> Option<Cmd> {
        match key {
            "escape" => return Some(Cmd::Close),
            "enter" => {
                return self
                    .results
                    .get(self.highlight.unwrap_or(0))
                    .copied()
                    .map(Cmd::SetLanguage);
            }
            "up" | "down" if !self.results.is_empty() => {
                let last = self.results.len() - 1;
                let index = match (key, self.highlight) {
                    ("down", None) => 0,
                    ("down", Some(i)) => (i + 1).min(last),
                    (_, None) => last,
                    (_, Some(i)) => i.saturating_sub(1),
                };
                self.highlight = Some(index);
                self.scroll.scroll_to_item(index);
            }
            _ => {}
        }
        None
    }
}

impl Spot {
    pub(super) fn language_picker(&self, cx: &Cx) -> Div {
        let info = self.player.prefs.settings.language.info();
        row().flex_none().child(
            clickable("language-picker", Cmd::Open(Popup::Languages), cx)
                .debug_selector(|| "language-picker".into())
                .gap(px(12.))
                .h(px(36.))
                .max_w(px(244.))
                .px(px(14.))
                .rounded_full()
                .bg(rgb(0x303030))
                .hover(|s| s.bg(rgb(0x404040)))
                .child(bold(info.name, 14., INK).min_w_0())
                .child(icon("down", 14., SUB)),
        )
    }

    pub(super) fn language_menu(&self, height: f32, cx: &Cx) -> Div {
        let picker = &self.languages;
        let mut list = col()
            .id("languages")
            .w_full()
            .flex_1()
            .min_h_0()
            .track_scroll(&picker.scroll)
            .overflow_y_scroll();
        if picker.results.is_empty() {
            list = list.child(note_empty(&picker.field.read(cx).content));
        }
        for (i, &lang) in picker.results.iter().enumerate() {
            let selected = lang == self.player.prefs.settings.language;
            let info = lang.info();
            let color = if selected { GREEN } else { INK };
            let id = info.code;
            list = list.child(
                clickable(("language", lang as usize), Cmd::SetLanguage(lang), cx)
                    .debug_selector(move || format!("language-{id}"))
                    .flex_none()
                    .w_full()
                    .h(px(56.))
                    .px(px(12.))
                    .gap(px(14.))
                    .when(picker.highlight == Some(i), |s| s.bg(rgb(0x393939)))
                    .hover(|s| s.bg(rgb(0x373737)))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .when(info.rtl, |s| s.text_right())
                            .child(bold(info.name, 15., color))
                            .child(label(info.english, 12., SUB)),
                    )
                    .when(selected, |s| s.child(icon("check", 16., GREEN)))
                    .child(label(id, 13., SUB).flex_none()),
            );
        }
        let card = col()
            .id("language-dialog")
            .occlude()
            .rounded(px(14.))
            .w(px(440.))
            .h(px((height - 48.).min(580.)))
            .bg(rgb(0x202020))
            .p(px(16.))
            .gap(px(12.))
            .shadow_lg()
            .child(
                row()
                    .justify_between()
                    .flex_none()
                    .child(bold(tr::language(), 22., INK))
                    .child(button("close-languages", "close", 18., SUB, Cmd::Close, cx)),
            )
            .child(
                row()
                    .w_full()
                    .h(px(40.))
                    .flex_none()
                    .px(px(12.))
                    .gap(px(10.))
                    .bg(rgb(BG))
                    .rounded(px(8.))
                    .child(icon("search", 18., SUB))
                    .child(space().h_full().child(picker.field.clone())),
            )
            .child(list);
        self.menu_overlay(card, true, cx)
    }
}

fn note_empty(query: &str) -> Div {
    settings::note(tr::nothing_found(query.trim())).p(px(12.))
}

#[cfg(test)]
mod tests {
    use super::{Language, Page, Player, Spot, tr};
    use gpui::{Modifiers, TestAppContext, VisualTestContext, px, size};
    #[gpui::test]
    fn search_select_cancel_and_switch_scripts(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut s = Spot::new(w, cx, Player::demo());
            s.page = Page::Settings;
            s
        });
        cx.simulate_resize(size(px(760.), px(490.)));
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let position = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(position, Modifiers::default());
            cx.run_until_parked();
        };
        click(cx, "language-picker");
        cx.simulate_keystrokes("d e enter");
        assert_eq!(
            spot.read_with(cx, |s, _| s.player.prefs.settings.language),
            Language::De
        );
        click(cx, "language-picker");
        cx.simulate_keystrokes("a r escape");
        assert_eq!(
            spot.read_with(cx, |s, _| s.player.prefs.settings.language),
            Language::De
        );
        for lang in tr::LANGUAGES {
            spot.update(cx, |s, cx| s.set_language(lang, cx));
            cx.run_until_parked();
            let page = cx.debug_bounds("settings-page").unwrap();
            for id in [
                "settings-general",
                "settings-playback",
                "settings-visualizer",
                "settings-connections",
                "settings-keyboard",
                "language-picker",
            ] {
                let b = cx.debug_bounds(id).unwrap();
                assert!(
                    b.left() >= page.left()
                        && b.right() <= page.right()
                        && b.bottom() <= page.bottom(),
                    "{lang:?} {id} {b:?} outside {page:?}"
                );
            }
            spot.read_with(cx, |s, _| {
                assert_eq!(s.page_title(Page::Settings), tr::settings())
            });
        }
        click(cx, "language-picker");
        cx.simulate_keystrokes("z h - h k enter");
        assert_eq!(
            spot.read_with(cx, |s, _| s.player.prefs.settings.language),
            Language::ZhHK
        );
    }
}
