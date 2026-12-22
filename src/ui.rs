use super::*;
use Command as Cmd;
use std::cell::Cell;
use std::rc::Rc;
type Cx<'a> = Context<'a, Spot>;
const BG: u32 = 0x121212;
const INK: u32 = 0xffffff;
const SUB: u32 = 0xb3b3b3;
const GREEN: u32 = 0x1ed760;
const SIDE: u32 = 0x000000;
const LINE: u32 = 0x2a2a2a;
const PAD: f32 = 26.;
const FOOT: f32 = 82.;
const BAR: f32 = 64.;

fn row() -> Div {
    div().flex().flex_row().items_center()
}
fn col() -> Div {
    div().flex().flex_col()
}
fn space() -> Div {
    div().flex_1().min_w_0()
}
fn label(text: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(size * 1.35))
        .text_color(rgb(color))
        .truncate()
        .child(text.into())
}
fn bold(text: impl Into<SharedString>, size: f32, color: u32) -> Div {
    label(text, size, color).font_weight(FontWeight::BOLD)
}
fn icon(name: &'static str, size: f32, color: u32) -> Svg {
    svg()
        .path(name)
        .size(px(size))
        .flex_none()
        .text_color(rgb(color))
}
fn cover(n: usize, size: f32) -> Img {
    img(format!("c{n}.webp"))
        .size(px(size))
        .object_fit(ObjectFit::Cover)
        .rounded(px(4.))
        .flex_none()
}
fn clickable(id: impl Into<ElementId>, cmd: Cmd, cx: &Cx) -> Stateful<Div> {
    row()
        .id(id)
        .cursor_pointer()
        .rounded(px(6.))
        .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
            cx.stop_propagation();
            if s.popup.is_none() {
                s.anchor = e.position()
            }
            s.dispatch(cmd, w, cx)
        }))
}
fn action(id: impl Into<ElementId>, cmd: Cmd, cx: &Cx) -> Stateful<Div> {
    clickable(id, cmd, cx).hover(|s| s.bg(rgba(0xffffff11)))
}
fn button(
    id: impl Into<ElementId>,
    name: &'static str,
    size: f32,
    color: u32,
    cmd: Cmd,
    cx: &Cx,
) -> Stateful<Div> {
    action(id, cmd, cx)
        .size(px(32.))
        .flex_none()
        .justify_center()
        .child(icon(name, size, color))
}
fn play(id: &'static str, active: bool, hero: bool, cx: &Cx) -> Stateful<Div> {
    let d = if hero { 56. } else { 34. };
    clickable(id, if hero { Cmd::Start } else { Cmd::Toggle }, cx)
        .debug_selector(|| id.to_string())
        .size(px(d))
        .flex_none()
        .justify_center()
        .rounded_full()
        .bg(rgb(if hero { GREEN } else { INK }))
        .hover(move |s| s.bg(rgb(if hero { 0x3cea77 } else { 0xdedee3 })))
        .child(icon(
            if active { "pause" } else { "play" },
            if hero { 24. } else { 19. },
            SIDE,
        ))
}
fn heart(id: Id, liked: bool, cx: &Cx) -> Stateful<Div> {
    button(
        ("like", id),
        if liked { "saved" } else { "save" },
        18.,
        if liked { GREEN } else { SUB },
        Cmd::Like(id),
        cx,
    )
}
fn song(t: &Track, size: f32, active: bool, dense: bool) -> Div {
    let name = label(
        t.title.clone(),
        if dense { 14. } else { 15. },
        if active { GREEN } else { INK },
    );
    let artist = label(t.artist.clone(), 13., SUB);
    row()
        .gap(px(12.))
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .child(track_art(t, size))
        .child(if dense {
            row()
                .gap(px(9.))
                .flex_1()
                .min_w_0()
                .child(name)
                .child(artist)
        } else {
            col().min_w_0().flex_1().child(name).child(artist)
        })
}
fn gradient(deg: f32, c1: u32, c2: u32) -> Div {
    div().absolute().inset_0().bg(linear_gradient(
        deg,
        linear_color_stop(rgba(c1), 0.),
        linear_color_stop(rgba(c2), 1.),
    ))
}
fn slider(volume: bool, percent: f32, cx: &Cx) -> Stateful<Div> {
    let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let track = bounds.clone();
    let update = move |s: &mut Spot, x: Pixels, cx: &mut Cx| {
        let rect = bounds.get();
        let value = ((x - rect.left()) / rect.size.width.max(px(1.))).clamp(0., 1.);
        if volume {
            s.volume(value)
        } else {
            s.seek(
                ((s.player.track().seconds as f32 * value) as u32)
                    .min(s.player.track().seconds - 1),
            )
        }
        cx.notify();
    };
    let drag = update.clone();
    let id = if volume { "volume" } else { "seek" };
    row()
        .on_children_prepainted(move |children, _, _| {
            if let Some(b) = children.first() {
                track.set(*b)
            }
        })
        .id(id)
        .debug_selector(|| id.into())
        .h(px(20.))
        .flex_1()
        .min_w_0()
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, e: &MouseDownEvent, _, cx| update(s, e.position.x, cx)),
        )
        .on_mouse_move(cx.listener(move |s, e: &MouseMoveEvent, _, cx| {
            if e.dragging() {
                drag(s, e.position.x, cx)
            }
        }))
        .child(
            div()
                .w_full()
                .h(px(4.))
                .rounded_full()
                .bg(rgb(0x47474c))
                .child(
                    div()
                        .h_full()
                        .rounded_full()
                        .w(relative(percent))
                        .bg(rgb(INK)),
                ),
        )
}

fn artwork(image: &str, art: usize, d: f32, remote: bool) -> Div {
    row()
        .justify_center()
        .size(px(d))
        .flex_none()
        .rounded(px(5.))
        .overflow_hidden()
        .bg(rgb(0x282828))
        .when(!image.is_empty(), |el| {
            el.child(
                img(ImageSource::Resource(Resource::Embedded(
                    format!("art/{image}").into(),
                )))
                .size(px(d))
                .object_fit(ObjectFit::Contain),
            )
        })
        .when(image.is_empty() && !remote, |el| el.child(cover(art, d)))
        .when(image.is_empty() && remote, |el| {
            el.child(icon("note", d * 0.42, SUB))
        })
}
fn track_art(t: &Track, size: f32) -> Div {
    artwork(
        &t.image,
        t.art,
        size,
        !t.uri.is_empty() || t.title == "Нічого не грає",
    )
}
fn liked_cover(d: f32) -> Div {
    row()
        .relative()
        .size(px(d))
        .flex_none()
        .justify_center()
        .rounded(px(5.))
        .overflow_hidden()
        .child(gradient(135., 0x450af5ff, 0xb9f9e3ff))
        .child(icon("liked", d * 0.42, INK))
}
fn panel(width: f32) -> Div {
    col()
        .relative()
        .w(px(width))
        .h_full()
        .flex_none()
        .bg(rgb(BG))
        .rounded(px(8.))
        .overflow_hidden()
}
fn viewport(pane: Pane, h: f32, cx: &Cx) -> Div {
    div()
        .relative()
        .h(px(h))
        .w_full()
        .flex_none()
        .overflow_hidden()
        .on_scroll_wheel(cx.listener(move |s, e: &ScrollWheelEvent, _, cx| {
            s.motion[pane as usize].wheel(e.delta);
            cx.stop_propagation();
            cx.notify()
        }))
}
fn thumb(m: &Motion, h: f32, pane: Pane, cx: &Cx) -> Div {
    div()
        .absolute()
        .right_0()
        .top_0()
        .when_some(m.thumb(h), |s, (y, len)| {
            s.top(px(y))
                .w(px(9.))
                .h(px(len))
                .bg(rgba(0xffffff44))
                .rounded(px(3.))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                        s.drag_scroll = Some((pane, e.position.y - px(y), (h - len).max(1.)));
                        cx.stop_propagation()
                    }),
                )
        })
}
fn at(y: f32, h: f32) -> Div {
    div().absolute().top(px(y)).left_0().w_full().h(px(h))
}
fn pill(id: &'static str, name: &str, on: bool, cmd: Cmd, cx: &Cx) -> Stateful<Div> {
    clickable(id, cmd, cx)
        .rounded_full()
        .px(px(13.))
        .h(px(32.))
        .bg(rgb(if on { INK } else { 0x2a2a2a }))
        .hover(move |e| e.bg(rgb(if on { 0xeeeeee } else { 0x373737 })))
        .child(label(name.to_owned(), 13., if on { 0 } else { INK }))
}
impl Spot {
    fn header(&self, width: f32, cx: &Cx) -> Div {
        let user = self
            .live
            .as_ref()
            .map(|l| l.profile.as_str())
            .unwrap_or("Демо");
        let busy = self.live.as_ref().is_some_and(|l| l.busy);
        let search = row()
            .id("search")
            .debug_selector(|| "search".into())
            .h(px(46.))
            .w(px((width * 0.358).min(490.)))
            .rounded_full()
            .bg(rgb(0x1f1f1f))
            .hover(|e| e.bg(rgb(0x2a2a2a)))
            .px(px(14.))
            .gap(px(11.))
            .child(icon("search", 23., SUB))
            .child(div().h_full().min_w_0().flex_1().child(self.search.clone()))
            .when(width > 970., |s| {
                s.child(div().w(px(1.)).h(px(24.)).bg(rgb(0x737373)))
                    .child(button(
                        "browse",
                        "library",
                        21.,
                        SUB,
                        Cmd::Go(Page::Library),
                        cx,
                    ))
            });
        row()
            .h(px(BAR))
            .w_full()
            .flex_none()
            .px(px(20.))
            .gap(px(8.))
            .child(
                row()
                    .flex_1()
                    .gap(px(6.))
                    .child(
                        clickable("brand", Cmd::Go(Page::Home), cx)
                            .mr(px(10.))
                            .child(
                                img(ImageSource::Resource(Resource::Embedded("spotify".into())))
                                    .size(px(33.)),
                            ),
                    )
                    .child(button(
                        "back",
                        "left",
                        19.,
                        if self.back.is_empty() { 0x535353 } else { INK },
                        Cmd::History(false),
                        cx,
                    ))
                    .child(button(
                        "forward",
                        "right",
                        19.,
                        if self.forward.is_empty() {
                            0x535353
                        } else {
                            INK
                        },
                        Cmd::History(true),
                        cx,
                    )),
            )
            .child(
                clickable("home", Cmd::Go(Page::Home), cx)
                    .rounded_full()
                    .size(px(46.))
                    .justify_center()
                    .bg(rgb(0x202020))
                    .hover(|e| e.bg(rgb(0x333333)))
                    .child(icon(
                        "home",
                        24.,
                        if self.page == Page::Home { INK } else { SUB },
                    )),
            )
            .child(search)
            .child(
                row()
                    .flex_1()
                    .gap(px(12.))
                    .justify_end()
                    .child(button(
                        "history",
                        "history",
                        20.,
                        SUB,
                        Cmd::Go(Page::Recent),
                        cx,
                    ))
                    .when(user.is_empty(), |s| {
                        s.child(pill(
                            "login",
                            if busy { "Вхід…" } else { "Увійти" },
                            true,
                            Cmd::Login,
                            cx,
                        ))
                    })
                    .child(
                        clickable("settings", Cmd::Open(Popup::Settings), cx)
                            .size(px(42.))
                            .justify_center()
                            .rounded_full()
                            .bg(rgb(0x222222))
                            .when(user.is_empty(), |s| s.child(icon("settings", 20., SUB)))
                            .when(!user.is_empty(), |s| {
                                s.child(
                                    row()
                                        .size(px(30.))
                                        .rounded_full()
                                        .bg(rgb(0xc3b4ff))
                                        .justify_center()
                                        .child(bold(
                                            user.chars().take(1).collect::<String>().to_uppercase(),
                                            15.,
                                            0x171717,
                                        )),
                                )
                            }),
                    ),
            )
    }
    fn sidebar(&mut self, width: f32, height: f32, cx: &Cx) -> Div {
        let folded = self.player.prefs.folded;
        let lists = &self.player.prefs.playlists;
        let h = height - if folded { 60. } else { 108. };
        let m = &mut self.motion[Pane::Library as usize];
        let stride = 64.;
        m.constrain((lists.len() + 1) as f32 * stride, h);
        let mut content = viewport(Pane::Library, h, cx).debug_selector(|| "playlists".into());
        for i in scroll::visible(-m.y, h, stride, lists.len() + 1) {
            let (page, name, description, cover) = if i == 0 {
                (
                    Page::Liked,
                    "Вподобані треки",
                    format!("Плейліст • {}", count(self.player.prefs.liked.len())),
                    liked_cover(48.),
                )
            } else {
                let pl = &lists[i - 1];
                (
                    Page::List(i - 1),
                    pl.title.as_str(),
                    if pl.owner.is_empty() {
                        format!("Плейліст • {}", count(pl.tracks.len()))
                    } else {
                        format!("Плейліст • {}", pl.owner)
                    },
                    artwork(&pl.image, pl.art, 48., self.live.is_some()),
                )
            };
            let active = self.player.source == page && self.player.playing;
            let item = action(("side", i), Cmd::Go(page), cx)
                .size_full()
                .gap(px(12.))
                .px(px(8.))
                .debug_selector(|| {
                    if i == 0 {
                        "liked".into()
                    } else {
                        format!("side-{}", i - 1)
                    }
                })
                .when(self.page == page, |s| s.bg(rgb(0x292929)))
                .child(cover)
                .when(!folded, |s| {
                    s.child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .gap(px(3.))
                            .child(label(
                                name.to_owned(),
                                15.,
                                if active { GREEN } else { INK },
                            ))
                            .child(
                                row()
                                    .gap(px(5.))
                                    .when(i == 0, |s| s.child(icon("pin", 13., GREEN)))
                                    .child(label(description, 13., SUB).flex_1()),
                            ),
                    )
                    .when(active, |s| s.child(icon("eq", 16., GREEN)))
                });
            content = content.child(
                at(i as f32 * stride - m.y, stride)
                    .px(px(if folded { 4. } else { 8. }))
                    .child(item),
            );
        }
        panel(width)
            .child(
                row()
                    .w_full()
                    .flex_none()
                    .h(px(60.))
                    .px(px(if folded { 20. } else { 14. }))
                    .gap(px(6.))
                    .child(button("fold", "panel", 20., SUB, Cmd::Fold, cx))
                    .when(!folded, |s| {
                        s.child(
                            clickable("library", Cmd::Go(Page::Library), cx)
                                .debug_selector(|| "library".into())
                                .flex_1()
                                .child(bold("Медіатека", 16., INK)),
                        )
                        .child(
                            button("create", "plus", 19., INK, Cmd::Open(Popup::Edit(None)), cx)
                                .rounded_full()
                                .bg(rgb(0x252525)),
                        )
                    }),
            )
            .when(!folded, |s| {
                s.child(
                    row()
                        .flex_none()
                        .h(px(48.))
                        .pb(px(10.))
                        .pl(px(14.))
                        .gap(px(7.))
                        .child(pill(
                            "lists",
                            "Плейлісти",
                            self.page == Page::Library,
                            Cmd::Go(Page::Library),
                            cx,
                        ))
                        .child(pill(
                            "recent",
                            "Нещодавні",
                            self.page == Page::Recent,
                            Cmd::Go(Page::Recent),
                            cx,
                        )),
                )
            })
            .child(content.child(thumb(m, h, Pane::Library, cx)))
    }
    fn hero(&self, width: f32, height: f32) -> Div {
        let d = height - 44.;
        let name = self.page_title(self.page);
        let profile = self
            .live
            .as_ref()
            .map(|l| l.profile.as_str())
            .unwrap_or("Демо");
        let (cover, owner, kind) = match self.page {
            Page::Liked => (liked_cover(d), profile, "Плейліст"),
            Page::List(i) => {
                let pl = &self.player.prefs.playlists[i];
                (
                    artwork(&pl.image, pl.art, d, self.live.is_some()),
                    if pl.owner.is_empty() {
                        profile
                    } else {
                        &pl.owner
                    },
                    "Плейліст",
                )
            }
            _ => (
                row()
                    .size(px(d))
                    .bg(rgb(0x303030))
                    .justify_center()
                    .child(icon("history", d * 0.4, INK)),
                profile,
                "Медіатека",
            ),
        };
        let duration = if self.total >= 3600 {
            format!("{} год {} хв", self.total / 3600, self.total / 60 % 60)
        } else {
            format!("{} хв", self.total / 60)
        };
        let title_size = ((width - d - 80.) / (name.chars().count().max(1) as f32 * 0.59))
            .clamp(23., (d * 0.43).min(84.));
        let color = match self.page {
            Page::Liked => 0x5841aaff,
            Page::Recent => 0x22615bff,
            _ => 0x354968ff,
        };
        row()
            .relative()
            .w_full()
            .h(px(height))
            .items_end()
            .p(px(22.))
            .gap(px(23.))
            .child(gradient(180., color, 0x151920ff))
            .child(div().shadow_lg().flex_none().child(cover))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(5.))
                    .child(label(kind, 13., INK))
                    .child(bold(name.to_owned(), title_size, INK))
                    .child(
                        row()
                            .gap(px(6.))
                            .when(!owner.is_empty(), |s| {
                                s.child(bold(owner.to_owned(), 13., INK))
                                    .child(label("•", 13., INK))
                            })
                            .child(label(
                                format!("{} • {duration}", count(self.rows.len())),
                                13.,
                                0xd5d5d5,
                            )),
                    ),
            )
    }
    fn toolbar(&self, width: f32, cx: &Cx) -> Div {
        let active = self.player.playing && self.player.source == self.page;
        row()
            .h(px(82.))
            .px(px(22.))
            .gap(px(if width > 650. { 15. } else { 7. }))
            .w_full()
            .child(play("start", active, true, cx))
            .child(button(
                "mix",
                "shuffle",
                24.,
                if self.player.shuffle { GREEN } else { SUB },
                Cmd::Shuffle,
                cx,
            ))
            .child(button(
                "list-options",
                "more",
                23.,
                SUB,
                Cmd::Open(Popup::List),
                cx,
            ))
            .child(space())
            .when(self.filter_open, |s| {
                s.child(
                    div()
                        .h(px(33.))
                        .w(px((width * 0.23).min(210.)))
                        .bg(rgb(0x292929))
                        .rounded(px(4.))
                        .px(px(7.))
                        .child(self.filter.clone()),
                )
            })
            .child(button("filter", "search", 18., SUB, Cmd::Filter, cx))
            .child(
                action("sort", Cmd::Open(Popup::Sort), cx)
                    .gap(px(10.))
                    .when(width > 680. && !self.filter_open, |s| {
                        s.child(label(self.sort.name(), 13., SUB))
                    })
                    .child(icon("list", 19., SUB)),
            )
    }
    fn library(&mut self, width: f32, h: f32, cx: &Cx) -> Div {
        let lists = &self.player.prefs.playlists;
        let cols = (((width - 32.) / 177.) as usize).max(2);
        let stride = (width - 32.) / cols as f32;
        let size = stride - 24.;
        let step = stride + 49.;
        let m = &mut self.motion[0];
        m.constrain(80. + step * (lists.len() + 1).div_ceil(cols) as f32, h);
        let mut v = viewport(Pane::Main, h, cx).child(
            at(-m.y, 76.)
                .px(px(26.))
                .pt(px(22.))
                .child(bold("Плейлісти", 26., INK)),
        );
        for r in scroll::visible(76. - m.y, h, step, (lists.len() + 1).div_ceil(cols)) {
            for c in 0..cols {
                let i = r * cols + c;
                if i > lists.len() {
                    break;
                }
                let (page, title, cover) = if i == 0 {
                    (Page::Liked, "Вподобані треки".to_owned(), liked_cover(size))
                } else {
                    let pl = &lists[i - 1];
                    (
                        Page::List(i - 1),
                        pl.title.clone(),
                        artwork(&pl.image, pl.art, size, self.live.is_some()),
                    )
                };
                v = v.child(
                    action(("tile", i), Cmd::Go(page), cx)
                        .absolute()
                        .top(px(76. + step * r as f32 - m.y))
                        .left(px(16. + stride * c as f32))
                        .debug_selector(|| {
                            if i > 0 {
                                format!("playlist-{}", i - 1)
                            } else {
                                "liked-tile".into()
                            }
                        })
                        .w(px(stride))
                        .h(px(step))
                        .flex_col()
                        .items_start()
                        .p(px(12.))
                        .gap(px(5.))
                        .child(cover)
                        .child(bold(title, 15., INK).w_full())
                        .child(label("Плейліст", 13., SUB)),
                );
            }
        }
        v.child(thumb(m, h, Pane::Main, cx))
    }
    fn content(&mut self, width: f32, h: f32, cx: &Cx) -> Div {
        if self.page == Page::Library {
            return panel(width).child(self.library(width, h, cx));
        }
        if self.page == Page::Home
            && let Some(l) = &self.live
            && l.profile.is_empty()
        {
            return panel(width)
                .justify_center()
                .items_center()
                .gap(px(16.))
                .child(gradient(180., 0x20362eff, 0x121212ff))
                .child(bold("Spotvoreny", 36., INK))
                .child(label(
                    "Підключи власний застосунок Spotify Web API",
                    15.,
                    SUB,
                ))
                .child(
                    clickable("signin", Cmd::Login, cx)
                        .debug_selector(|| "signin".into())
                        .rounded_full()
                        .h(px(46.))
                        .px(px(24.))
                        .bg(rgb(GREEN))
                        .child(bold(
                            if l.busy {
                                "Вхід…"
                            } else {
                                "Увійти в Spotify"
                            },
                            15.,
                            0,
                        )),
                )
                .child(pill(
                    "setup",
                    if l.status.logged_in {
                        "Soloist підключено"
                    } else {
                        "Налаштувати Soloist"
                    },
                    false,
                    Cmd::Open(Popup::Device),
                    cx,
                ));
        }
        let compact = matches!(self.page, Page::Home | Page::Search);
        let hero = if compact {
            0.
        } else if h < 465. {
            154.
        } else if h < 610. {
            204.
        } else {
            264.
        };
        let cols = if width >= 890. {
            4
        } else if width >= 680. {
            3
        } else {
            2
        };
        let quick = (self.player.prefs.playlists.len() + 1).min(cols * 2);
        let shortcuts = if self.page == Page::Home {
            quick.div_ceil(cols) as f32 * 64. + 30.
        } else {
            0.
        };
        let header = if compact { 77. + shortcuts } else { hero + 82. };
        let stride = if self.player.prefs.dense { 40. } else { 56. };
        let m = &mut self.motion[0];
        m.constrain(header + 51. + self.rows.len() as f32 * stride + 26., h);
        let y = m.y;
        let mut v = viewport(Pane::Main, h, cx);
        if y < header {
            if compact {
                if shortcuts > 0. && y < shortcuts {
                    v = v.child(
                        at(-y, shortcuts + 76.).child(gradient(180., 0x263e58ff, 0x121212ff)),
                    );
                    let w = (width - 48. + 8.) / cols as f32;
                    for i in 0..quick {
                        let (page, cover, title) = if i == 0 {
                            (Page::Liked, liked_cover(56.), "Вподобані треки".to_string())
                        } else {
                            let list = &self.player.prefs.playlists[i - 1];
                            (
                                Page::List(i - 1),
                                artwork(&list.image, list.art, 56., self.live.is_some()),
                                list.title.clone(),
                            )
                        };
                        v = v.child(
                            clickable(("quick", i), Cmd::Go(page), cx)
                                .absolute()
                                .left(px(24. + (i % cols) as f32 * w))
                                .top(px(24. - y + (i / cols) as f32 * 64.))
                                .bg(rgba(0xffffff18))
                                .hover(|e| e.bg(rgba(0xffffff32)))
                                .h(px(56.))
                                .w(px(w - 8.))
                                .gap(px(10.))
                                .pr(px(6.))
                                .child(cover)
                                .child(bold(title, 13., INK).flex_1()),
                        );
                    }
                }
                v = v.child(at(shortcuts - y, 77.).px(px(25.)).pt(px(21.)).child(bold(
                    if self.page == Page::Home {
                        "Нещодавно прослухане"
                    } else {
                        "Результати пошуку"
                    },
                    25.,
                    INK,
                )));
            } else {
                v = v
                    .child(at(-y, hero).child(self.hero(width, hero)))
                    .child(at(hero - y, 82.).child(self.toolbar(width, cx)))
            }
        }
        panel(width).child(
            v.child(self.table(width, h, header - y, stride, cx))
                .child(thumb(&self.motion[0], h, Pane::Main, cx)),
        )
    }

    fn table(&self, width: f32, h: f32, start: f32, stride: f32, cx: &Cx) -> Div {
        let p = &self.player;
        let dense = p.prefs.dense;
        let album = width > 720.;
        let dates = width > 940.;
        let album_width = width * 0.24;
        let base = || row().w_full().px(px(10.)).gap(px(14.)).flex_none();
        let heading = |sort: Sort| {
            action(sort.name(), Cmd::Sort(sort), cx)
                .gap(px(5.))
                .child(label(sort.name(), 13., SUB))
                .when(self.sort == sort, |s| {
                    s.child(label(if self.desc { "↓" } else { "↑" }, 13., GREEN))
                })
        };
        let head = base()
            .h(px(45.))
            .border_b_1()
            .border_color(rgb(LINE))
            .mb(px(6.))
            .child(label("#", 13., SUB).w(px(26.)).text_center())
            .child(heading(Sort::Title).flex_1())
            .when(album, |s| s.child(heading(Sort::Album).w(px(album_width))))
            .when(dates, |s| s.child(heading(Sort::Date).w(px(154.))))
            .child(div().w(px(32.)))
            .child(button("length", "time", 16., SUB, Cmd::Sort(Sort::Duration), cx).w(px(45.)))
            .child(div().w(px(32.)));
        let mut table = div().absolute().inset_0();
        if self.rows.is_empty() {
            let status = if self.live.as_ref().is_some_and(|l| l.loading_list.is_some())
                && matches!(self.page, Page::List(_))
            {
                "Завантаження…"
            } else if self.page == Page::Search && self.live.is_some() {
                "Натисни Enter для пошуку в Spotify"
            } else {
                "Треків не знайдено"
            };
            table = table.child(at(start + 72., 34.).child(label(status, 15., SUB).text_center()))
        }
        for index in scroll::visible(start + 51., h, stride, self.rows.len()) {
            let id = self.rows[index];
            let t = &p.tracks[id];
            let active = p.current == id;
            let number = row()
                .justify_center()
                .w(px(26.))
                .flex_none()
                .when(active && p.playing, |s| s.child(icon("eq", 18., GREEN)))
                .when(!(active && p.playing), |s| {
                    s.child(label(
                        (index + 1).to_string(),
                        14.,
                        if active { GREEN } else { SUB },
                    ))
                });
            let tr = base()
                .id(("track", index))
                .h(px(stride))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(rgba(0xffffff0f)))
                .debug_selector(|| format!("track-{id}"))
                .on_click(cx.listener(move |s, _e, w, cx| {
                    s.dispatch(
                        if active && s.player.source == s.page {
                            Cmd::Toggle
                        } else {
                            Cmd::Choose(id)
                        },
                        w,
                        cx,
                    )
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                        s.anchor = e.position;
                        s.dispatch(Cmd::Open(Popup::Track(id)), w, cx)
                    }),
                )
                .child(number)
                .child(song(t, if dense { 29. } else { 41. }, active, dense))
                .when(album, |s| {
                    s.child(
                        label(t.album.clone(), 14., SUB)
                            .w(px(album_width))
                            .flex_none(),
                    )
                })
                .when(dates, |s| {
                    s.child(label(t.date.clone(), 13., SUB).w(px(154.)).flex_none())
                })
                .child(heart(id, self.likes.contains(&id), cx))
                .child(
                    label(duration(t.seconds), 14., SUB)
                        .w(px(45.))
                        .text_right()
                        .flex_none(),
                )
                .child(button(
                    "more",
                    "more",
                    18.,
                    SUB,
                    Cmd::Open(Popup::Track(id)),
                    cx,
                ));
            table = table.child(
                at(start + 51. + index as f32 * stride, stride)
                    .px(px(PAD - 10.))
                    .child(tr),
            );
        }
        table.child(
            at(start.max(0.), 45.)
                .px(px(PAD - 10.))
                .bg(rgb(if start < 0. { 0x1f1f1f } else { BG }))
                .occlude()
                .child(head),
        )
    }
    fn footer(&self, width: f32, cx: &Cx) -> Div {
        let p = &self.player;
        let t = p.track();
        let wide = width >= 1090.;
        let controls = row()
            .gap(px(if wide { 13. } else { 5. }))
            .justify_center()
            .child(button(
                "shuffle",
                "shuffle",
                18.,
                if p.shuffle { GREEN } else { SUB },
                Cmd::Shuffle,
                cx,
            ))
            .child(button("prev", "prev", 18., INK, Cmd::Prev, cx))
            .child(play("play", p.playing, false, cx))
            .child(button("next", "next", 18., INK, Cmd::Next, cx).debug_selector(|| "next".into()))
            .child(
                button(
                    "repeat",
                    "repeat",
                    19.,
                    if p.repeat == Repeat::Off { SUB } else { GREEN },
                    Cmd::Repeat,
                    cx,
                )
                .when(p.repeat == Repeat::One, |s| s.child(label("1", 10., GREEN))),
            );
        let meter = row()
            .w_full()
            .gap(px(10.))
            .child(label(duration(p.position), 12., SUB))
            .child(slider(false, p.position as f32 / t.seconds as f32, cx))
            .child(label(duration(t.seconds), 12., SUB));
        let (device, color) = match p.device {
            Device::Soloist => ("Soloist", GREEN),
            Device::Phone => ("iPhone", GREEN),
            Device::Offline => ("Офлайн", 0xffad73),
        };
        let right = row()
            .flex_1()
            .min_w_0()
            .justify_end()
            .gap(px(if wide { 6. } else { 1. }))
            .when_some(self.live.as_ref(), |s, l| {
                s.when(width >= 1000., |s| {
                    s.child(button(
                        "info",
                        "mini",
                        18.,
                        if l.panel == Some(live::Panel::Artist) {
                            GREEN
                        } else {
                            SUB
                        },
                        Cmd::Artist,
                        cx,
                    ))
                })
                .child(
                    button(
                        "lyrics",
                        "lyrics",
                        18.,
                        if l.panel == Some(live::Panel::Lyrics) {
                            GREEN
                        } else {
                            SUB
                        },
                        Cmd::Lyrics,
                        cx,
                    )
                    .debug_selector(|| "lyrics".into()),
                )
            })
            .child(
                button(
                    "queue",
                    "queue",
                    19.,
                    if self.queue { GREEN } else { SUB },
                    Cmd::Queue,
                    cx,
                )
                .debug_selector(|| "queue".into()),
            )
            .child(
                action("device", Cmd::Open(Popup::Device), cx)
                    .debug_selector(|| "device".into())
                    .h(px(32.))
                    .gap(px(7.))
                    .px(px(5.))
                    .child(icon(
                        if p.device == Device::Phone {
                            "phone"
                        } else {
                            "devices"
                        },
                        19.,
                        color,
                    ))
                    .when(width > 1260., |s| s.child(label(device, 13., color))),
            )
            .child(
                row()
                    .gap(px(3.))
                    .w(px(if wide { 114. } else { 78. }))
                    .child(button(
                        "mute",
                        if p.volume > 0. { "vol" } else { "mute" },
                        19.,
                        SUB,
                        Cmd::Mute,
                        cx,
                    ))
                    .child(slider(true, p.volume, cx)),
            )
            .child(button(
                "large",
                "expand",
                18.,
                if self.large { GREEN } else { SUB },
                Cmd::Large,
                cx,
            ));
        row()
            .flex_none()
            .h(px(FOOT))
            .w_full()
            .px(px(if wide { 24. } else { 14. }))
            .gap(px(16.))
            .bg(rgb(0x000000))
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .gap(px(9.))
                    .child(
                        action(
                            "now",
                            if self.live.is_some() {
                                Cmd::Artist
                            } else {
                                Cmd::Large
                            },
                            cx,
                        )
                        .debug_selector(|| "now".into())
                        .max_w(px(width * 0.24 - 42.))
                        .min_w_0()
                        .child(song(
                            t,
                            if wide { 56. } else { 46. },
                            false,
                            false,
                        )),
                    )
                    .child(heart(p.current, self.likes.contains(&p.current), cx)),
            )
            .child(
                col()
                    .items_center()
                    .gap(px(7.))
                    .w(px((width * 0.38).min(660.)))
                    .flex_none()
                    .child(controls)
                    .child(meter),
            )
            .child(right)
    }
    fn queue_panel(&mut self, width: f32, h: f32, cx: &Cx) -> Div {
        let p = &self.player;
        let count = p.manual.len() + p.upcoming.len();
        let m = &mut self.motion[Pane::Queue as usize];
        let h = h - 184.;
        m.constrain(56. * count as f32, h);
        let mut v = viewport(Pane::Queue, h, cx);
        for i in scroll::visible(-m.y, h, 56., count) {
            let id = if i < p.manual.len() {
                p.manual[i]
            } else {
                p.upcoming[i - p.manual.len()]
            };
            v = v.child(
                at(56. * i as f32 - m.y, 56.).px(px(8.)).child(
                    action(("queued", i), Cmd::QueueJump(i), cx)
                        .debug_selector(|| format!("queued-{i}"))
                        .size_full()
                        .px(px(8.))
                        .child(song(&p.tracks[id], 41., false, false))
                        .when(self.live.is_none(), |s| {
                            s.child(button("remove", "close", 15., SUB, Cmd::QueueRemove(i), cx))
                        }),
                ),
            )
        }
        panel(width)
            .occlude()
            .child(
                row()
                    .h(px(58.))
                    .w_full()
                    .px(px(16.))
                    .justify_between()
                    .child(bold("Черга", 18., INK))
                    .child(button("dismiss", "close", 19., SUB, Cmd::Queue, cx)),
            )
            .child(bold("Зараз грає", 15., INK).pl(px(16.)).h(px(26.)))
            .child(
                action("current", Cmd::Toggle, cx)
                    .h(px(60.))
                    .px(px(16.))
                    .child(song(p.track(), 44., true, false)),
            )
            .child(
                bold("Далі в черзі", 15., INK)
                    .pl(px(16.))
                    .pt(px(9.))
                    .h(px(40.)),
            )
            .child(v.child(thumb(m, h, Pane::Queue, cx)))
    }
    fn details(&mut self, width: f32, h: f32, cx: &Cx) -> Div {
        let l = self.live.as_mut().unwrap();
        let t = self.player.track();
        let lyrics = l.panel == Some(live::Panel::Lyrics);
        let mut view = panel(width).occlude().child(
            row()
                .h(px(58.))
                .flex_none()
                .w_full()
                .px(px(16.))
                .justify_between()
                .child(bold(
                    if lyrics {
                        "Текст пісні"
                    } else {
                        "Зараз грає"
                    },
                    17.,
                    INK,
                ))
                .child(button(
                    "hide",
                    "close",
                    18.,
                    SUB,
                    if lyrics { Cmd::Lyrics } else { Cmd::Artist },
                    cx,
                )),
        );
        let head = action("open-track", Cmd::OpenTrack(self.player.current), cx)
            .px(px(16.))
            .h(px(60.))
            .flex_none()
            .child(song(t, 46., false, false));
        let hint = if t.uri.is_empty() {
            Some("Спершу увімкни трек")
        } else if l.profile.is_empty() {
            Some("Увійди в Spotify")
        } else if l.loading {
            Some("Завантаження…")
        } else {
            None
        };
        if let Some(hint) = hint {
            return view.child(head).child(label(hint, 15., SUB).m(px(18.)));
        }
        if lyrics {
            view = view.child(head);
            let Some(words) = &l.words else {
                return view.child(label("Текст пісні недоступний", 15., SUB).m(px(18.)));
            };
            let time = l.status.millis(self.player.playing).unwrap_or_default();
            let index = if words.synced {
                words
                    .lines
                    .partition_point(|(start, _)| *start <= time)
                    .checked_sub(1)
            } else {
                None
            };
            let m = &mut self.motion[Pane::Lyrics as usize];
            let h = h - 164.;
            let step = 74.;
            m.constrain(words.lines.len() as f32 * step, h);
            if l.last_line != index {
                l.last_line = index;
                if let Some(i) = index {
                    m.jump(i as f32 * step - (h - step) * 0.4)
                }
            }
            let mut list = viewport(Pane::Lyrics, h, cx);
            for i in scroll::visible(-m.y, h, step, words.lines.len()) {
                let (ms, line) = &words.lines[i];
                let text = div()
                    .text_size(px(17.))
                    .line_height(px(22.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(if !words.synced || Some(i) == index {
                        INK
                    } else {
                        SUB
                    }))
                    .child(if line.is_empty() {
                        "♫".to_owned()
                    } else {
                        line.clone()
                    });
                let line = at(i as f32 * step - m.y, step)
                    .overflow_hidden()
                    .px(px(16.));
                list = list.child(if words.synced {
                    line.child(
                        action(("line", i), Cmd::SeekMs(*ms), cx)
                            .debug_selector(|| format!("lyric-{i}"))
                            .size_full()
                            .child(text),
                    )
                } else {
                    line.child(text)
                });
            }
            return view
                .child(list.child(thumb(m, h, Pane::Lyrics, cx)))
                .child(label(words.provider.clone(), 12., SUB).m(px(13.)));
        }
        let Some(card) = &l.card else {
            return view.child(head);
        };
        let d = width - 32.;
        let mut body = col()
            .id("artist-info")
            .overflow_y_scroll()
            .min_h_0()
            .flex_1()
            .gap(px(14.))
            .px(px(16.))
            .pb(px(18.))
            .child(
                clickable("spotify-track", Cmd::OpenTrack(self.player.current), cx)
                    .child(track_art(t, d)),
            )
            .child(bold(t.title.clone(), 21., INK).flex_none())
            .child(label(t.artist.clone(), 15., SUB).flex_none())
            .child(bold("Про виконавця", 16., INK).flex_none())
            .when(!card.photo.is_empty(), |el| {
                el.child(artwork(&card.photo, 0, d, true))
            })
            .child(
                action("artist", Cmd::OpenArtist, cx)
                    .flex_none()
                    .gap(px(8.))
                    .child(icon("spotify", 19., INK))
                    .child(
                        bold(
                            if card.name.is_empty() {
                                t.artist.clone()
                            } else {
                                card.name.clone()
                            },
                            16.,
                            INK,
                        )
                        .flex_1(),
                    )
                    .child(icon("right", 16., SUB)),
            )
            .when(!card.bio.is_empty(), |el| {
                el.child(
                    div()
                        .flex_none()
                        .text_size(px(14.))
                        .line_height(px(21.))
                        .text_color(rgb(SUB))
                        .child(card.bio.clone()),
                )
            });
        if !card.credits.is_empty() {
            body = body.child(bold("Учасники запису", 16., INK).flex_none());
            for (name, role) in &card.credits {
                body = body.child(
                    col()
                        .flex_none()
                        .child(label(name.clone(), 15., INK))
                        .child(label(role.clone(), 13., SUB)),
                )
            }
        }
        view.child(body)
    }

    fn large_view(&self, h: f32, cx: &Cx) -> Div {
        let t = self.player.track();
        col()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgb(SIDE))
            .items_center()
            .justify_center()
            .child(gradient(180., 0x273446ff, 0x080809ff))
            .child(
                button("collapse", "down", 25., INK, Cmd::Large, cx)
                    .absolute()
                    .top(px(22.))
                    .left(px(24.)),
            )
            .child(track_art(t, (h * 0.56).min(490.)).rounded(px(9.)))
            .child(bold(t.title.clone(), 32., INK).mt(px(23.)))
            .child(label(format!("{} · {}", t.artist, t.album), 17., SUB))
    }

    fn web_api_dialog(&self, cx: &Cx) -> Div {
        let field =
            |name: &'static str, selector: &'static str, entry: &Entity<TextInput>, copy: bool| {
                col()
                    .w_full()
                    .gap(px(5.))
                    .flex_none()
                    .child(bold(name, 13., INK))
                    .child(
                        row()
                            .debug_selector(|| selector.into())
                            .w_full()
                            .h(px(38.))
                            .rounded(px(5.))
                            .bg(rgb(0x121212))
                            .px(px(10.))
                            .border_1()
                            .border_color(rgb(0x505050))
                            .child(div().h_full().min_w_0().flex_1().child(entry.clone()))
                            .when(copy, |s| {
                                s.child(
                                    action("copy-redirect", Cmd::CopyRedirect, cx)
                                        .px(px(6.))
                                        .h(px(28.))
                                        .child(bold("Копіювати", 12., GREEN)),
                                )
                            }),
                    )
            };
        let busy = self.live.as_ref().is_some_and(|l| l.busy);
        let card=col().id("web-api").occlude().w(px(484.)).bg(rgb(0x202020)).p(px(22.)).gap(px(12.)).rounded(px(12.)).shadow_lg()
            .child(row().w_full().gap(px(10.)).child(icon("spotify",22.,GREEN)).child(bold("Spotify Web API",21.,INK)).child(space()).child(button("close-api","close",18.,SUB,Cmd::Close,cx)))
            .when(busy,|s|s.child(label("Очікуємо на підтвердження Spotify…",15.,SUB)).child(pill("cancel-login","Скасувати",false,Cmd::Close,cx)))
            .when(!busy,|s|s
                .child(row().gap(px(6.)).child(label("Створи застосунок у",13.,SUB)).child(clickable("api-dashboard",Cmd::WebDashboard,cx).child(bold("Spotify Dashboard ↗",13.,GREEN))))
                .child(field("Client ID","web-id",&self.web.id,false))
                .child(field("Client Secret","web-secret",&self.web.secret,false))
                .child(field("Redirect URI","web-redirect",&self.web.redirect,true))
                .child(div().w_full().text_size(px(13.)).line_height(px(17.)).text_color(rgb(if self.web.error.is_some(){0xff9b93}else{SUB})).child(self.web.error.unwrap_or("Додай таку саму адресу в Redirect URIs у Dashboard. Ключ Soloist налаштовується окремо.")))
                .child(clickable("authorize",Cmd::Authorize,cx).debug_selector(||"authorize".into()).h(px(42.)).w_full().justify_center().rounded_full().bg(rgb(GREEN)).hover(|e|e.bg(rgb(0x39e777))).child(bold("Увійти через Spotify",15.,0))));
        row()
            .absolute()
            .inset_0()
            .justify_center()
            .child(
                div()
                    .id("web-mask")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(rgba(0x000000aa))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, _, w, cx| s.dispatch(Cmd::Close, w, cx)),
                    ),
            )
            .child(card)
    }

    fn overlay(&mut self, menu: Popup, width: f32, height: f32, cx: &Cx) -> Div {
        let p = &self.player;
        let modal = matches!(menu, Popup::Edit(_) | Popup::Settings);
        let mut lines: Vec<(&'static str, String, Cmd, bool)> = vec![];
        let mut note = None;
        let mut custom_note = None;
        let title = match menu {
            Popup::WebApi => return self.web_api_dialog(cx),
            Popup::Settings => {
                lines.push((
                    "compact",
                    "Компактний список".into(),
                    Cmd::Dense,
                    p.prefs.dense,
                ));
                lines.push((
                    "devices",
                    "Пристрої".into(),
                    Cmd::Open(Popup::Device),
                    false,
                ));
                if let Some(l) = &self.live {
                    if l.profile.is_empty() {
                        lines.push(("spotify", "Увійти в Spotify".into(), Cmd::Login, false))
                    } else {
                        lines.push((
                            "close",
                            format!("Вийти · {}", l.profile),
                            Cmd::Logout,
                            false,
                        ))
                    }
                    note = Some(if !l.profile.is_empty() {
                        "Spotify Web API · Вийди, щоб змінити застосунок"
                    } else {
                        "Вхід через браузер · Spotify Web API"
                    });
                } else {
                    note = Some(
                        "Ctrl K — пошук  ·  Q — черга  ·  Пробіл — пауза\n← / → — перемотати на 5 с\n\nДемо без аудіо. Підключення до Soloist і бібліотека змодельовані.",
                    );
                }
                "Налаштування"
            }
            Popup::Device if self.live.is_some() => {
                let status = &self.live.as_ref().unwrap().status;
                if status.logged_in {
                    lines.push((
                        "speaker",
                        if status.name.is_empty() {
                            "Soloist".into()
                        } else {
                            status.name.clone()
                        },
                        Cmd::Activate,
                        status.active,
                    ));
                }
                if std::env::var_os("SPOTVORENY_SOLOIST_ADDR").is_none() {
                    lines.push((
                        "spotify",
                        "Отримати ключ Soloist ↗".into(),
                        Cmd::Dashboard,
                        false,
                    ));
                    lines.push((
                        "add",
                        "Вставити ключ із буфера".into(),
                        Cmd::PasteKey,
                        false,
                    ));
                    lines.push(("reload", "Перевірити оновлення".into(), Cmd::Update, false));
                    if engine::directory().join("enabled").exists() {
                        lines.push(("play", "Перезапустити Soloist".into(), Cmd::Restart, false));
                    }
                }
                custom_note = Some(if status.logged_in {
                    format!(
                        "Soloist {} · {}",
                        status.version,
                        if status.quality.is_empty() {
                            "Spotify Connect"
                        } else {
                            &status.quality
                        }
                    )
                } else if status.connected {
                    "Відкрий Spotify і вибери Spotvoreny у Spotify Connect.".into()
                } else {
                    "Скопіюй персональний API-ключ Soloist і встав його тут.".into()
                });
                "Пристрій відтворення"
            }
            Popup::Device => {
                lines.push((
                    "devices",
                    "Цей комп’ютер · Soloist".into(),
                    Cmd::Connect(Device::Soloist),
                    p.device == Device::Soloist,
                ));
                lines.push((
                    "phone",
                    "iPhone".into(),
                    Cmd::Connect(Device::Phone),
                    p.device == Device::Phone,
                ));
                if p.device == Device::Soloist {
                    lines.push((
                        "close",
                        "Від’єднати Soloist".into(),
                        Cmd::Connect(Device::Offline),
                        false,
                    ))
                }
                lines.push((
                    "reload",
                    "Підключити Soloist знову".into(),
                    Cmd::Connect(Device::Soloist),
                    false,
                ));
                note = Some(if p.device == Device::Offline {
                    "Зв’язок втрачено. Чергу й позицію збережено."
                } else {
                    "Демо · пристрої змодельовано"
                });
                "Пристрій відтворення"
            }
            Popup::Track(id) => {
                if self.live.is_some() {
                    lines.push((
                        "spotify",
                        "Відкрити в Spotify ↗".into(),
                        Cmd::OpenTrack(id),
                        false,
                    ))
                }
                lines.push(("add", "Додати до черги".into(), Cmd::QueueAdd(id), false));
                lines.push((
                    "plus",
                    "Додати до плейліста".into(),
                    Cmd::Open(Popup::Add(id)),
                    false,
                ));
                lines.push((
                    "heart",
                    if self.likes.contains(&id) {
                        "Прибрати з уподобаних"
                    } else {
                        "Вподобати"
                    }
                    .into(),
                    Cmd::Like(id),
                    false,
                ));
                if matches!(self.page, Page::List(_)) {
                    lines.push((
                        "close",
                        "Прибрати з плейліста".into(),
                        Cmd::Remove(id),
                        false,
                    ))
                }
                &p.tracks[id].title
            }
            Popup::List => {
                if let Page::List(i) = self.page {
                    lines.push((
                        "pencil",
                        "Перейменувати".into(),
                        Cmd::Open(Popup::Edit(Some(i))),
                        false,
                    ))
                }
                if self.live.is_none() {
                    lines.push((
                        "add",
                        "Додати список до черги".into(),
                        Cmd::AppendList,
                        false,
                    ));
                }
                lines.push((
                    "compact",
                    "Компактний список".into(),
                    Cmd::Dense,
                    p.prefs.dense,
                ));
                self.page_title(self.page)
            }
            Popup::Add(_) => "Додати до плейліста",
            Popup::Sort => {
                for sort in Sort::ALL {
                    let selected = self.sort == sort;
                    lines.push((
                        "sort",
                        format!(
                            "{}{}",
                            sort.name(),
                            if selected && self.desc { " ↓" } else { "" }
                        ),
                        Cmd::Sort(sort),
                        selected,
                    ))
                }
                "Сортування"
            }
            Popup::Edit(i) => {
                if i.is_some() {
                    "Перейменувати"
                } else {
                    "Новий плейліст"
                }
            }
        };
        let note = custom_note.or_else(|| note.map(str::to_owned));
        let menu_h = (height - 110.).min(p.prefs.playlists.len() as f32 * 40.);
        let mw = if modal { 390. } else { 294. };
        let mh = if matches!(menu, Popup::Add(_)) {
            menu_h + 60.
        } else if modal {
            320.
        } else {
            (61. + lines.len() as f32 * 41. + if note.is_some() { 62. } else { 0. })
                .min(height - 22.)
        };
        let x = (f32::from(self.anchor.x) - mw / 2.).clamp(10., (width - mw - 10.).max(10.));
        let y = f32::from(self.anchor.y);
        let y = if y + mh + 14. > height {
            (y - mh - 6.).max(10.)
        } else {
            y + 8.
        };
        let mut card = col()
            .id("popup")
            .debug_selector(|| "menu".into())
            .occlude()
            .max_h(px((height - 22.).max(100.)))
            .overflow_y_scroll()
            .bg(rgb(0x232326))
            .border_1()
            .border_color(rgb(0x36363b))
            .p(px(if modal { 16. } else { 7. }))
            .w(px(mw))
            .rounded(px(11.))
            .shadow_lg()
            .when(!modal, |s| s.absolute().left(px(x)).top(px(y)))
            .child(
                row()
                    .h(px(42.))
                    .flex_none()
                    .pl(px(10.))
                    .justify_between()
                    .child(bold(title.to_owned(), if modal { 19. } else { 15. }, INK).flex_1())
                    .child(button("close", "close", 17., SUB, Cmd::Close, cx)),
            );
        if let Popup::Add(id) = menu {
            let m = &mut self.motion[Pane::Menu as usize];
            let n = p.prefs.playlists.len();
            m.constrain(n as f32 * 40., menu_h);
            let mut list = viewport(Pane::Menu, menu_h, cx);
            for i in scroll::visible(-m.y, menu_h, 40., n) {
                let pl = &p.prefs.playlists[i];
                list = list.child(
                    at(i as f32 * 40. - m.y, 40.).child(
                        action(("add-to", i), Cmd::AddTo(id, i), cx)
                            .size_full()
                            .px(px(10.))
                            .gap(px(12.))
                            .child(icon("note", 18., SUB))
                            .child(label(pl.title.clone(), 14., INK).flex_1()),
                    ),
                );
            }
            card = card
                .child(list.child(thumb(m, menu_h, Pane::Menu, cx)))
                .when(n == 0, |s| {
                    s.child(pill(
                        "new",
                        "Створити плейліст",
                        true,
                        Cmd::Open(Popup::Edit(None)),
                        cx,
                    ))
                })
        }
        for (i, (name, title, cmd, on)) in lines.into_iter().enumerate() {
            let color = if on { GREEN } else { INK };
            card = card.child(
                action(("option", i), cmd, cx)
                    .debug_selector(|| format!("option-{i}"))
                    .px(px(10.))
                    .gap(px(12.))
                    .h(px(40.))
                    .flex_none()
                    .child(icon(name, 18., color))
                    .child(label(title, 14., color).flex_1())
                    .when(on, |s| s.child(icon("check", 16., GREEN))),
            );
        }
        if let Some(text) = note {
            card = card.child(
                div()
                    .flex_none()
                    .p(px(10.))
                    .text_size(px(13.))
                    .line_height(px(19.))
                    .text_color(rgb(SUB))
                    .child(text),
            )
        }
        if matches!(menu, Popup::Edit(_)) {
            card = card
                .child(
                    div()
                        .h(px(41.))
                        .px(px(10.))
                        .my(px(15.))
                        .rounded(px(6.))
                        .bg(rgb(BG))
                        .child(self.editor.clone()),
                )
                .child(
                    clickable("submit", Cmd::Submit, cx)
                        .justify_center()
                        .bg(rgb(GREEN))
                        .hover(|s| s.bg(rgb(0x3cea77)))
                        .h(px(40.))
                        .child(bold("Зберегти", 15., SIDE)),
                );
        }
        row()
            .absolute()
            .inset_0()
            .justify_center()
            .child(
                div()
                    .id("mask")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .when(modal, |s| s.bg(rgba(0x00000088)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, _, w, cx| s.dispatch(Cmd::Close, w, cx)),
                    ),
            )
            .child(card)
    }
}
impl Render for Spot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let width = f32::from(viewport.width).max(760.);
        let height = f32::from(viewport.height).max(490.);
        let now = std::time::Instant::now();
        for m in &mut self.motion {
            if m.step(now) {
                window.request_animation_frame()
            }
        }
        self.refresh(cx);
        let side = if self.player.prefs.folded {
            72.
        } else {
            (width * 0.225).clamp(224., 360.)
        };
        let panel = (width * 0.24).clamp(298., 395.);
        let float = width < 1150.;
        let details = self.live.as_ref().is_some_and(|l| l.panel.is_some());
        let mid = width
            - side
            - 24.
            - if (self.queue || details) && !float {
                panel + 8.
            } else {
                0.
            };
        let h = height - FOOT - BAR;
        let body = row()
            .relative()
            .flex_none()
            .h(px(h))
            .w_full()
            .px(px(8.))
            .gap(px(8.))
            .child(self.sidebar(side, h, cx))
            .child(self.content(mid, h, cx))
            .when(self.queue || details, |s| {
                s.child(
                    (if self.queue {
                        self.queue_panel(panel, h, cx)
                    } else {
                        self.details(panel, h, cx)
                    })
                    .when(float, |q| q.absolute().right(px(8.)).top_0().shadow_lg()),
                )
            })
            .when(self.large, |s| s.child(self.large_view(h, cx)));
        col()
            .size_full()
            .relative()
            .bg(rgb(0))
            .text_color(rgb(INK))
            .font_family("Inter")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                if !e.dragging() {
                    s.drag_scroll = None
                }
                if let Some((pane, offset, span)) = s.drag_scroll {
                    s.motion[pane as usize].jump_fraction(f32::from(e.position.y - offset) / span);
                    cx.notify()
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _, _, _| s.drag_scroll = None),
            )
            .child(self.header(width, cx))
            .child(body)
            .child(self.footer(width, cx))
            .when_some(self.notice.clone(), |s, (text, _)| {
                s.child(
                    row()
                        .absolute()
                        .bottom(px(FOOT + 16.))
                        .w_full()
                        .justify_center()
                        .child(
                            bold(text.clone(), 14., SIDE)
                                .bg(rgb(INK))
                                .rounded(px(7.))
                                .px(px(16.))
                                .py(px(9.)),
                        ),
                )
            })
            .when_some(self.popup, |s, m| {
                s.child(self.overlay(m, width, height, cx))
            })
    }
}
