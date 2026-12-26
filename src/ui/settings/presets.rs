use super::*;
use crate::equalizer::{Choice, Dialog, Gains, Preset, builtins};

fn curve(gains: Gains, color: u32) -> Div {
    row()
        .flex_none()
        .items_end()
        .gap(px(2.))
        .h(px(24.))
        .children(gains.into_iter().map(|value| {
            div()
                .w(px(3.))
                .h(px(12. + value.clamp(-12., 12.) * 0.85))
                .rounded_full()
                .bg(rgb(color))
        }))
}

impl Spot {
    fn eq_choices(&self) -> impl Iterator<Item = (Choice, &str, Gains)> {
        self.player
            .prefs
            .settings
            .eq_presets
            .iter()
            .enumerate()
            .map(|(i, p)| (Choice::Saved(i), p.name.as_str(), p.gains))
            .chain(
                builtins()
                    .into_iter()
                    .enumerate()
                    .map(|(i, (name, gains))| (Choice::BuiltIn(i), name, gains)),
            )
    }

    fn eq_current(&self, gains: Gains) -> (Option<Choice>, &str) {
        self.eq_choices()
            .filter(|(_, _, g)| *g == gains)
            .min_by_key(|(id, _, _)| self.eq_selected != Some(*id))
            .map_or((None, tr::eq_manual()), |(id, name, _)| (Some(id), name))
    }

    pub(crate) fn pick_eq(&mut self, choice: Choice) {
        let gains = self
            .eq_choices()
            .find(|(id, _, _)| *id == choice)
            .map(|(_, _, g)| g);
        if let Some(gains) = gains
            && self.audio.apply_preset(gains)
        {
            self.eq_selected = Some(choice);
        }
    }

    pub(crate) fn confirm_eq(&mut self, dialog: Dialog, w: &mut Window, cx: &mut Cx) {
        let Some(gains) = self.audio.gains() else {
            return;
        };
        let mut presets = self.player.prefs.settings.eq_presets.clone();
        let selection = match dialog {
            Dialog::Picker => return,
            Dialog::Save => {
                let name = self.eq_input.read(cx).content.trim();
                if name.is_empty() || name.chars().any(char::is_control) {
                    self.popup = Some(Popup::Eq(dialog));
                    self.eq_input.focus_handle(cx).focus(w);
                    return;
                }
                let key = name.to_lowercase();
                if let Some(i) = presets.iter().position(|p| p.name.to_lowercase() == key) {
                    self.popup = Some(Popup::Eq(Dialog::Replace(i)));
                    return;
                }
                presets.push(Preset {
                    name: name.to_owned(),
                    gains,
                });
                Some(Choice::Saved(presets.len() - 1))
            }
            Dialog::Replace(i) => {
                let Some(preset) = presets.get_mut(i) else {
                    return;
                };
                preset.gains = gains;
                Some(Choice::Saved(i))
            }
            Dialog::Delete(i) => {
                if i >= presets.len() {
                    return;
                }
                presets.remove(i);
                self.popup = Some(Popup::Eq(Dialog::Picker));
                match self.eq_selected {
                    Some(Choice::Saved(j)) if j == i => None,
                    Some(Choice::Saved(j)) if j > i => Some(Choice::Saved(j - 1)),
                    other => other,
                }
            }
        };
        let previous = std::mem::replace(&mut self.player.prefs.settings.eq_presets, presets);
        if let Err(err) = self.persist_preferences() {
            self.player.prefs.settings.eq_presets = previous;
            eprintln!("{err}");
            self.message(tr::save_failed());
        } else {
            self.eq_selected = selection;
        }
    }

    pub(super) fn eq_controls(&self, gains: Gains, cx: &Cx) -> Div {
        let (_, name) = self.eq_current(gains);
        let picker = clickable("eq-picker", Cmd::Open(Popup::Eq(Dialog::Picker)), cx)
            .debug_selector(|| "eq-picker".into())
            .flex_1()
            .min_w_0()
            .h(px(34.))
            .px(px(12.))
            .gap(px(10.))
            .rounded(px(8.))
            .bg(rgb(0x303030))
            .hover(|s| s.bg(rgb(0x404040)))
            .child(curve(gains, GREEN))
            .child(bold(name.to_owned(), 14., INK).flex_1().min_w_0())
            .child(icon("down", 14., SUB));
        row()
            .w_full()
            .h(px(48.))
            .flex_none()
            .gap(px(8.))
            .child(full_text_tip(picker, name))
            .child(full_text_tip(
                action_button(
                    "eq-save-preset",
                    tr::eq_save(),
                    Cmd::Open(Popup::Eq(Dialog::Save)),
                    cx,
                )
                .max_w(relative(0.52))
                .overflow_hidden(),
                tr::eq_save(),
            ))
            .when(self.audio.pending.is_some(), |s| {
                s.relative().child(
                    div()
                        .absolute()
                        .inset_0()
                        .id("busy-presets")
                        .block_mouse_except_scroll(),
                )
            })
    }

    pub(in crate::ui) fn eq_dialog(&self, dialog: Dialog, height: f32, cx: &Cx) -> Div {
        let title = match dialog {
            Dialog::Picker => tr::eq_presets(),
            Dialog::Save => tr::eq_save(),
            Dialog::Replace(_) => tr::eq_replace(),
            Dialog::Delete(_) => tr::eq_delete(),
        };
        let mut card = col()
            .id("eq-dialog")
            .occlude()
            .rounded(px(14.))
            .w(px(420.))
            .bg(rgb(0x202020))
            .p(px(16.))
            .gap(px(14.))
            .shadow_lg()
            .child(
                row()
                    .justify_between()
                    .flex_none()
                    .child(bold(title, 22., INK))
                    .child(button("close-eq", "close", 18., SUB, Cmd::Close, cx)),
            );
        if dialog == Dialog::Picker {
            let selected = self
                .audio
                .gains()
                .and_then(|gains| self.eq_current(gains).0);
            let mut list = col()
                .id("eq-list")
                .w_full()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll();
            for (id, name, gains) in self.eq_choices() {
                let current = selected == Some(id);
                let color = if current { GREEN } else { INK };
                if id == Choice::BuiltIn(0) && !self.player.prefs.settings.eq_presets.is_empty() {
                    list = list.child(divider().my(px(6.)));
                }
                let key = match id {
                    Choice::Saved(i) => ("eq-saved", i),
                    Choice::BuiltIn(i) => ("eq-stock", i),
                };
                let pick = action(key, Cmd::PickEq(id), cx)
                    .debug_selector(move || format!("{}-{}", key.0, key.1))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px(px(10.))
                    .gap(px(14.))
                    .child(curve(gains, if current { GREEN } else { SUB }))
                    .child(bold(name.to_owned(), 14., color).flex_1().min_w_0())
                    .when(current, |s| s.child(icon("check", 16., GREEN)));
                let mut line = row()
                    .w_full()
                    .flex_none()
                    .h(px(42.))
                    .child(full_text_tip(pick, name));
                if let Choice::Saved(i) = id {
                    line = line.child(
                        button(
                            ("eq-delete", i),
                            "close",
                            15.,
                            SUB,
                            Cmd::Open(Popup::Eq(Dialog::Delete(i))),
                            cx,
                        )
                        .debug_selector(move || format!("eq-delete-{i}"))
                        .tooltip(|_, cx| cx.new(|_| Tip(tr::eq_delete())).into()),
                    );
                }
                list = list.child(line);
            }
            card = card.h(px((height - 48.).min(520.))).child(list);
        } else {
            let deleting = matches!(dialog, Dialog::Delete(_));
            if let Dialog::Replace(i) | Dialog::Delete(i) = dialog {
                if let Some(preset) = self.player.prefs.settings.eq_presets.get(i) {
                    card = card.child(
                        row()
                            .gap(px(14.))
                            .child(curve(preset.gains, SUB))
                            .child(bold(preset.name.clone(), 16., INK).min_w_0()),
                    );
                }
            } else {
                card = card.child(
                    row()
                        .w_full()
                        .h(px(40.))
                        .flex_none()
                        .px(px(12.))
                        .bg(rgb(BG))
                        .rounded(px(8.))
                        .child(space().h_full().child(self.eq_input.clone())),
                );
            }
            card = card.child(
                row()
                    .justify_end()
                    .gap(px(10.))
                    .child(action_button("eq-cancel", tr::cancel(), Cmd::Close, cx))
                    .child(
                        clickable("eq-confirm", Cmd::ConfirmEq, cx)
                            .debug_selector(|| "eq-confirm".into())
                            .h(px(34.))
                            .px(px(18.))
                            .rounded_full()
                            .bg(rgb(if deleting { 0xff807b } else { GREEN }))
                            .hover(|s| s.opacity(0.9))
                            .child(bold(
                                if dialog == Dialog::Save {
                                    tr::save()
                                } else {
                                    title
                                },
                                14.,
                                SIDE,
                            )),
                    ),
            );
        }
        self.menu_overlay(card, true, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::{Dialog, Page, Player, Popup, Spot, builtins};
    use gpui::{Modifiers, TestAppContext, VisualTestContext, px, size};

    #[gpui::test]
    fn pick_save_replace_recall_and_delete(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut s = Spot::new(w, cx, Player::demo());
            s.page = Page::Settings;
            s
        });
        cx.simulate_resize(size(px(1360.), px(1080.)));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let pos = cx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("missing {id}"))
                .center();
            cx.simulate_click(pos, Modifiers::default());
            cx.run_until_parked();
        };
        click(cx, "settings-playback");
        let before = cx.debug_bounds("eq-60").unwrap();
        click(cx, "eq-picker");
        click(cx, "eq-stock-2");
        assert_eq!(before, cx.debug_bounds("eq-60").unwrap());
        let bass = builtins()[2].1;
        assert_eq!(spot.read_with(cx, |s, _| s.audio.gains()), Some(bass));
        click(cx, "eq-save-preset");
        cx.simulate_keystrokes("enter");
        assert_eq!(
            spot.read_with(cx, |s, _| s.popup),
            Some(Popup::Eq(Dialog::Save))
        );
        cx.simulate_keystrokes("b a s s enter");
        cx.run_until_parked();
        spot.read_with(cx, |s, _| {
            assert_eq!(s.popup, None);
            assert_eq!(s.eq_current(bass).1, "bass");
            assert_eq!(s.player.prefs.settings.eq_presets[0].gains, bass);
        });
        click(cx, "audio-cancel");
        assert!(spot.read_with(cx, |s, _| s.audio.changes().is_empty()));
        spot.update(cx, |s, cx| {
            let bytes = serde_json::to_vec(&s.player.prefs).unwrap();
            s.player.prefs = serde_json::from_slice(&bytes).unwrap();
            s.eq_selected = None;
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "eq-picker");
        click(cx, "eq-saved-0");
        assert_eq!(spot.read_with(cx, |s, _| s.audio.gains()), Some(bass));
        click(cx, "eq-picker");
        click(cx, "eq-stock-1");
        click(cx, "eq-save-preset");
        cx.simulate_keystrokes("shift-b a s s enter");
        cx.run_until_parked();
        spot.read_with(cx, |s, _| {
            assert_eq!(s.popup, Some(Popup::Eq(Dialog::Replace(0))));
            assert_eq!(s.player.prefs.settings.eq_presets[0].gains, bass);
        });
        click(cx, "eq-confirm");
        spot.read_with(cx, |s, _| {
            assert_eq!(s.player.prefs.settings.eq_presets.len(), 1);
            assert_eq!(s.player.prefs.settings.eq_presets[0].gains, builtins()[1].1);
        });
        click(cx, "eq-picker");
        click(cx, "eq-delete-0");
        click(cx, "eq-cancel");
        assert_eq!(
            spot.read_with(cx, |s, _| s.player.prefs.settings.eq_presets.len()),
            1
        );
        click(cx, "eq-picker");
        click(cx, "eq-delete-0");
        click(cx, "eq-confirm");
        spot.read_with(cx, |s, _| {
            assert!(s.player.prefs.settings.eq_presets.is_empty());
            assert_eq!(s.audio.gains(), Some(builtins()[1].1));
        });
        cx.simulate_keystrokes("escape");
        cx.simulate_resize(size(px(760.), px(860.)));
        for lang in crate::tr::LANGUAGES {
            spot.update(cx, |s, cx| s.set_language(lang, cx));
            cx.run_until_parked();
            let page = cx.debug_bounds("settings-page").unwrap();
            let picker = cx.debug_bounds("eq-picker").unwrap();
            let save = cx.debug_bounds("eq-save-preset").unwrap();
            assert!(
                picker.left() >= page.left()
                    && picker.size.width > px(95.)
                    && picker.right() <= save.left()
                    && save.right() <= page.right(),
                "{lang:?}: {picker:?} {save:?} outside {page:?}"
            );
        }
    }
}
