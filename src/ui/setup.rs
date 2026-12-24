use super::*;

fn note(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(14.))
        .line_height(px(20.))
        .text_color(rgb(SUB))
        .flex_none()
        .child(text.into())
}

fn link(id: &'static str, title: &'static str, cmd: Cmd, cx: &Cx) -> Stateful<Div> {
    clickable(id, cmd, cx)
        .debug_selector(move || id.into())
        .gap(px(6.))
        .flex_none()
        .child(bold(title, 14., GREEN).hover_underline(None))
        .child(icon("external", 14., GREEN))
}

fn primary(
    id: &'static str,
    text: &'static str,
    cmd: Cmd,
    compact: bool,
    cx: &Cx,
) -> Stateful<Div> {
    clickable(id, cmd, cx)
        .debug_selector(move || id.into())
        .mt(px(if compact { 3. } else { 10. }))
        .h(px(if compact { 42. } else { 50. }))
        .w_full()
        .rounded_full()
        .justify_center()
        .flex_none()
        .bg(rgb(GREEN))
        .hover(|e| e.bg(rgb(0x35e77c)))
        .active(|e| e.bg(rgb(0x18bb53)))
        .child(bold(text, 15., 0))
}

fn field(
    id: &'static str,
    name: &'static str,
    input: &Entity<TextInput>,
    compact: bool,
    focused: bool,
    cx: &Cx,
) -> Div {
    col()
        .gap(px(6.))
        .w_full()
        .flex_none()
        .child(bold(name, 13., INK))
        .child(
            row()
                .id(id)
                .debug_selector(move || id.into())
                .w_full()
                .h(px(if compact { 39. } else { 48. }))
                .rounded(px(7.))
                .bg(rgb(0x181818))
                .px(px(13.))
                .gap(px(8.))
                .border_1()
                .border_color(rgb(0x666666))
                .hover(|s| s.border_color(rgb(0xaaaaaa)))
                .when(focused, |s| s.border_color(rgb(GREEN)))
                .child(div().h_full().min_w_0().flex_1().child(input.clone()))
                .when(id == "web-redirect", |el| {
                    el.child(
                        clickable("copy-redirect", Cmd::CopyRedirect, cx)
                            .debug_selector(|| "copy-redirect".into())
                            .h_full()
                            .flex_none()
                            .child(bold("Копіювати", 13., GREEN).hover_underline(None)),
                    )
                }),
        )
}

impl Spot {
    pub(super) fn setup_window(
        &self,
        width: f32,
        height: f32,
        window: &mut Window,
        cx: &Cx,
    ) -> Div {
        let live = self.live.as_ref().expect("live setup");
        let account = self.web.stage == Setup::Account;
        let restoring = self.web.stage == Setup::Restoring;
        let compact = height < 634.;
        let left = (width * 0.43).min(width - 442.);
        let inset = ((width - left - 444.) / 2.).max(26.);
        let field = |id, name, input: &Entity<TextInput>, compact| {
            field(
                id,
                name,
                input,
                compact,
                input.focus_handle(cx).is_focused(window),
                cx,
            )
        };
        let step = |n: u8, title: &'static str| {
            let done = n == 1 && !account && !restoring;
            let active = if n == 1 {
                account || restoring
            } else {
                !account && !restoring
            };
            let fg = if active { INK } else { 0xb2c4bc };
            row()
                .gap(px(12.))
                .child(
                    row()
                        .size(px(28.))
                        .justify_center()
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(if active || done { GREEN } else { 0x73847e }))
                        .when(active, |s| s.bg(rgb(GREEN)))
                        .when(done, |s| s.child(icon("check", 16., GREEN)))
                        .when(!done, |s| {
                            s.child(bold(n.to_string(), 14., if active { 0 } else { fg }))
                        }),
                )
                .child(bold(title, 15., fg))
        };
        let brand = col()
            .relative()
            .flex_none()
            .h_full()
            .w(px(left))
            .overflow_hidden()
            .child(gradient(153., 0x092e22ff, 0x04100eff))
            .child(intro::artwork())
            .child(
                row()
                    .px(px(20.))
                    .h(px(BAR))
                    .gap(px(10.))
                    .child(
                        icon("Spotvoreny-Mark-White.svg", intro::ICON, INK)
                            .when(self.intro.is_some(), |s| s.invisible()),
                    )
                    .child(bold("Spotvoreny", 20., INK)),
            )
            .child(space())
            .child(
                col()
                    .pl(px(if compact { 24. } else { 42. }))
                    .pb(px(if compact { 24. } else { 45. }))
                    .gap(px(14.))
                    .child(step(1, "Акаунт Spotify"))
                    .child(step(2, "Звук і тексти")),
            );
        let mut form = col()
            .w_full()
            .flex_none()
            .gap(px(if compact { 10. } else { 18. }));
        let heading = |text| bold(text, if compact { 28. } else { 35. }, INK).flex_none();
        if restoring
            && !live.busy
            && let Some(issue) = live.issue
        {
            form = form
                .child(heading("Сеанс Spotify"))
                .child(note(issue.message()))
                .when_some(self.web.error, |el, msg| {
                    el.child(note(msg).text_color(rgb(0xff9b93)))
                })
                .child(primary(
                    "retry-session",
                    if live.retrying {
                        "Підключаємося…"
                    } else {
                        "Спробувати зараз"
                    },
                    Cmd::RetrySession,
                    compact,
                    cx,
                ))
                .child(
                    row()
                        .gap(px(12.))
                        .child(
                            pill("restore-login", "Увійти знову", false, Cmd::Reauthorize, cx)
                                .debug_selector(|| "restore-login".into()),
                        )
                        .child(pill(
                            "other-app",
                            "Змінити дані",
                            false,
                            Cmd::CancelLogin,
                            cx,
                        )),
                );
        } else if restoring || (account && live.busy) {
            let (title, message) = if restoring && live.issue.is_none() {
                (
                    "Відновлюємо сеанс",
                    "Перевіряємо збережений вхід у Spotify.",
                )
            } else {
                (
                    "Підтвердь вхід",
                    "Дозволь доступ у браузері й повернись сюди. Налаштування продовжиться автоматично.",
                )
            };
            form = form
                .child(heading(title))
                .child(note(message))
                .when(restoring && live.issue.is_none(), |s| {
                    s.child(skeleton::line(0.82, 6.))
                })
                .child(row().child(pill(
                    "cancel-login",
                    "Скасувати",
                    false,
                    Cmd::CancelLogin,
                    cx,
                )));
        } else if account {
            form = form
                .child(heading("Вхід у Spotify"))
                .child(
                    col()
                        .gap(px(4.))
                        .child(note(
                            "Створи застосунок і скопіюй його дані з панелі розробника.",
                        ))
                        .child(link(
                            "api-dashboard",
                            "Spotify Dashboard",
                            Cmd::WebDashboard,
                            cx,
                        )),
                )
                .child(field("web-id", "Client ID", &self.web.id, compact))
                .child(field(
                    "web-secret",
                    "Client Secret",
                    &self.web.secret,
                    compact,
                ))
                .child(
                    col()
                        .gap(px(6.))
                        .child(field(
                            "web-redirect",
                            "Redirect URI",
                            &self.web.redirect,
                            compact,
                        ))
                        .child(note(
                            "Додай цю адресу до Redirect URIs у налаштуваннях застосунку.",
                        )),
                )
                .when_some(self.web.error, |el, error| {
                    el.child(note(error).text_color(rgb(0xff9b93)))
                })
                .child(primary(
                    "authorize",
                    "Увійти через Spotify",
                    Cmd::Authorize,
                    compact,
                    cx,
                ));
        } else {
            let status = &live.status;
            let external = std::env::var_os("SPOTVORENY_SOLOIST_ADDR").is_some();
            let ready = || {
                row()
                    .gap(px(5.))
                    .child(icon("check", 15., GREEN))
                    .child(bold("Підключено", 13., GREEN))
            };
            form = form
                .child(heading("Звук і тексти"))
                .child(
                    row()
                        .w_full()
                        .gap(px(10.))
                        .child(avatar(&live.profile, &live.avatar, 32.))
                        .child(bold(live.profile.clone(), 15., INK).flex_1().min_w_0())
                        .when(!live.busy && !self.web.key_pending, |el| {
                            el.child(
                                clickable("switch-user", Cmd::Logout, cx)
                                    .child(label("Змінити акаунт", 13., SUB).hover_underline(None)),
                            )
                        }),
                )
                .child(div().w_full().h(px(1.)).bg(rgb(LINE)))
                .child(
                    row()
                        .justify_between()
                        .child(bold("Soloist", 19., INK))
                        .when(status.logged_in, |el| el.child(ready()))
                        .when(!status.connected && !external, |el| {
                            el.child(link("get-key", "Отримати ключ", Cmd::Dashboard, cx))
                        }),
                );
            form = if self.web.key_pending {
                form.child(note("Налаштовуємо Soloist…"))
            } else if status.logged_in {
                form.child(note("Можна відтворювати музику на цьому комп’ютері."))
            } else if status.connected {
                form.child(note(
                    "Відкрий Spotify та вибери Spotvoreny у списку пристроїв Spotify Connect.",
                ))
            } else if external {
                form.child(note("Очікуємо з’єднання із зовнішнім Soloist."))
            } else {
                form.child(
                    col()
                        .gap(px(8.))
                        .child(note("Введи ключ Soloist для відтворення музики."))
                        .when_some(self.web.key_error, |el, msg| {
                            el.child(note(msg).text_color(rgb(0xff9b93)))
                        })
                        .child(
                            row()
                                .w_full()
                                .gap(px(8.))
                                .child(div().flex_1().min_w_0().child(field(
                                    "soloist-key",
                                    "API-ключ",
                                    &self.web.soloist,
                                    true,
                                )))
                                .child(
                                    pill("apply-key", "Підключити", false, Cmd::SetupKey, cx)
                                        .debug_selector(|| "apply-key".into())
                                        .mt(px(24.))
                                        .flex_none(),
                                ),
                        ),
                )
            };
            form = form
                .child(div().w_full().h(px(1.)).bg(rgb(LINE)))
                .child(
                    row()
                        .justify_between()
                        .child(bold("librespot", 19., INK))
                        .when(live.metadata_ready, |el| el.child(ready()))
                        .when(!live.metadata_ready, |el| {
                            el.child(
                                pill(
                                    "link-session",
                                    if live.busy {
                                        "Скасувати"
                                    } else {
                                        "Підключити"
                                    },
                                    false,
                                    Cmd::LinkSession,
                                    cx,
                                )
                                .debug_selector(|| "link-session".into()),
                            )
                        }),
                )
                .child(note(if live.busy {
                    "Підтвердь доступ до того самого акаунта в браузері."
                } else if live.metadata_ready {
                    "Доступ до персональних міксів і текстів пісень увімкнено."
                } else {
                    "Увійди в той самий акаунт для персональних міксів і текстів пісень."
                }))
                .when_some(self.web.error, |el, msg| {
                    el.child(note(msg).text_color(rgb(0xff9b93)))
                })
                .when(!live.busy && !self.web.key_pending, |el| {
                    el.child(primary(
                        "finish-setup",
                        "Відкрити Spotvoreny",
                        Cmd::FinishSetup,
                        compact,
                        cx,
                    ))
                });
        }
        let right = col()
            .id("setup-form")
            .flex_1()
            .h_full()
            .min_w_0()
            .px(px(inset))
            .py(px(if compact { 16. } else { 34. }))
            .overflow_y_scroll()
            .child(space())
            .child(form)
            .child(space());
        row()
            .debug_selector(|| "setup-window".into())
            .relative()
            .size_full()
            .bg(rgb(0x101010))
            .child(brand)
            .child(right)
            .when_some(self.notice.clone(), |el, (msg, _)| {
                el.child(
                    row()
                        .absolute()
                        .bottom(px(if compact { 108. } else { 135. }))
                        .w(px(left))
                        .px(px(12.))
                        .justify_center()
                        .child(
                            note(msg)
                                .text_color(rgb(INK))
                                .px(px(12.))
                                .py(px(8.))
                                .bg(rgb(0x28382f))
                                .rounded(px(6.)),
                        ),
                )
            })
    }
}
