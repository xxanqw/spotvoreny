use super::*;
use Command as Cmd;
use std::cell::Cell;
use std::rc::Rc;
type Cx<'a> = Context<'a, Spot>;
const BG: u32 = 0x111113;
const INK: u32 = 0xf8f8fb;
const SUB: u32 = 0xaaaab3;
const GREEN: u32 = 0x1ed760;
const SIDE: u32 = 0x0b0b0d;
const LINE: u32 = 0x28282c;
const PAD: f32 = 34.;
const FOOT: f32 = 90.;
const BAR: f32 = 68.;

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
    let d = if hero { 50. } else { 37. };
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
        if liked { "liked" } else { "heart" },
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
        .child(cover(t.art, size))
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
            s.player.volume = value
        } else {
            s.player.position =
                ((s.player.track().seconds as f32 * value) as u32).min(s.player.track().seconds - 1)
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

impl Spot {
    fn sidebar(&self, width: f32, short: bool, cx: &Cx) -> Div {
        let small = width < 100.;
        let mut top = row()
            .h(px(if short { 49. } else { BAR }))
            .flex_none()
            .justify_between()
            .px(px(6.));
        if !small {
            top = top.child(
                action("brand", Cmd::Go(Page::Home), cx)
                    .gap(px(6.))
                    .child(img("spotify").size(px(32.)))
                    .child(bold("Spotify", 23., INK)),
            )
        }
        top = top.child(
            button("fold", "panel", 19., SUB, Cmd::Fold, cx).debug_selector(|| "fold".into()),
        );
        let mut nav = col()
            .gap(px(2.))
            .mt(px(if short { 1. } else { 10. }))
            .mb(px(if short { 5. } else { 19. }))
            .flex_none();
        for (page, name) in [
            (Page::Home, "home"),
            (Page::Library, "library"),
            (Page::Liked, "heart"),
            (Page::Recent, "history"),
        ] {
            let active = self.page == page;
            nav = nav.child(
                action(name, Cmd::Go(page), cx)
                    .debug_selector(|| name.into())
                    .h(px(if short { 33. } else { 41. }))
                    .px(px(12.))
                    .gap(px(14.))
                    .when(active, |s| s.bg(rgb(LINE)))
                    .child(icon(name, 21., 0xc6c6cc))
                    .when(!small, |s| {
                        s.child(label(
                            self.page_title(page).to_owned(),
                            15.,
                            if active { INK } else { 0xc6c6cc },
                        ))
                    }),
            );
        }
        let mut lists = col()
            .id("playlists")
            .debug_selector(|| "playlists".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        for (i, list) in self.player.prefs.playlists.iter().enumerate() {
            let active = self.page == Page::List(i);
            lists = lists.child(
                action(("list", i), Cmd::Go(Page::List(i)), cx)
                    .debug_selector(|| format!("playlist-{i}"))
                    .px(px(if small { 6. } else { 10. }))
                    .gap(px(12.))
                    .h(px(48.))
                    .flex_none()
                    .when(active, |s| s.bg(rgb(0x202023)))
                    .child(cover(list.art, 34.))
                    .when(!small, |s| {
                        s.child(if active {
                            bold(list.title.clone(), 14., INK).flex_1()
                        } else {
                            label(list.title.clone(), 14., 0xc5c5ce).flex_1()
                        })
                        .when(
                            self.player.source == Page::List(i) && self.player.playing,
                            |s| s.child(icon("eq", 18., GREEN)),
                        )
                    }),
            );
        }
        col()
            .w(px(width))
            .h_full()
            .flex_none()
            .px(px(13.))
            .border_r_1()
            .border_color(rgb(LINE))
            .bg(rgb(SIDE))
            .child(top)
            .child(nav)
            .child(
                row()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .h(px(if short { 39. } else { 57. }))
                    .flex_none()
                    .px(px(7.))
                    .justify_between()
                    .when(!small, |s| s.child(bold("ПЛЕЙЛІСТИ", 12., SUB)))
                    .child(button(
                        "create",
                        "plus",
                        19.,
                        SUB,
                        Cmd::Open(Popup::Edit(None)),
                        cx,
                    )),
            )
            .child(lists)
            .child(
                div()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .py(px(if short { 2. } else { 10. }))
                    .child(
                        action("settings", Cmd::Open(Popup::Settings), cx)
                            .h(px(40.))
                            .gap(px(13.))
                            .px(px(12.))
                            .child(icon("settings", 20., SUB))
                            .when(!small, |s| s.child(label("Налаштування", 14., SUB))),
                    ),
            )
    }
    fn header(&self, width: f32, cx: &Cx) -> Div {
        let solid = matches!(self.page, Page::Library | Page::Search | Page::Home)
            || self.scroll.offset().y < px(-12.);
        let has_text = !self.search.read(cx).content.is_empty();
        row()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(px(BAR))
            .px(px(PAD - 6.))
            .gap(px(5.))
            .bg(if solid {
                linear_gradient(
                    180.,
                    linear_color_stop(rgb(BG), 0.),
                    linear_color_stop(rgb(BG), 1.),
                )
            } else {
                linear_gradient(
                    180.,
                    linear_color_stop(rgba(0x00000066), 0.),
                    linear_color_stop(rgba(0), 1.),
                )
            })
            .child(button(
                "back",
                "left",
                19.,
                if self.back.is_empty() { 0x65656a } else { INK },
                Cmd::History(false),
                cx,
            ))
            .child(button(
                "forward",
                "right",
                19.,
                if self.forward.is_empty() {
                    0x65656a
                } else {
                    INK
                },
                Cmd::History(true),
                cx,
            ))
            .child(
                row()
                    .ml(px(14.))
                    .px(px(11.))
                    .gap(px(10.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgba(0xffffff12))
                    .w(px((width * 0.37).clamp(225., 405.)))
                    .h(px(38.))
                    .bg(rgba(0xffffff16))
                    .debug_selector(|| "search".into())
                    .child(icon("search", 18., 0xd0d0d6))
                    .child(space().h_full().child(self.search.clone()))
                    .when(has_text, |s| {
                        s.child(button("clear", "close", 15., SUB, Cmd::History(false), cx))
                    })
                    .when(!has_text, |s| {
                        s.child(
                            label("Ctrl K", 12., 0xbbbbc4)
                                .px(px(5.))
                                .rounded(px(3.))
                                .border_1()
                                .border_color(rgba(0xffffff26)),
                        )
                    }),
            )
            .child(space())
            .child(
                action("profile", Cmd::Open(Popup::Settings), cx)
                    .gap(px(9.))
                    .child(cover(15, 32.).rounded_full())
                    .when(width > 630., |s| {
                        s.child(bold("Ivan", 14., INK))
                            .child(icon("down", 15., INK))
                    }),
            )
    }
    fn hero(&self, width: f32, height: f32, cx: &Cx) -> Div {
        let p = &self.player;
        let art = match self.page {
            Page::List(0) => "drive.webp".into(),
            Page::List(i) => format!("c{}.webp", p.prefs.playlists[i].art),
            Page::Liked => "c10.webp".into(),
            _ => "c9.webp".into(),
        };
        let ids = p.ids(self.page, "", Sort::Custom, false);
        let minutes = ids.iter().map(|&id| p.tracks[id].seconds).sum::<u32>() / 60;
        let mins = if minutes >= 60 {
            format!("{} год {} хв", minutes / 60, minutes % 60)
        } else {
            format!("{minutes} хв")
        };
        let big = width > 910. && height > 300.;
        let mut actions = row()
            .mt(px(if big { 30. } else { 20. }))
            .gap(px(15.))
            .w_full()
            .child(play(
                "play-list",
                p.playing && p.source == self.page,
                true,
                cx,
            ))
            .child(button(
                "mix",
                "shuffle",
                23.,
                if p.shuffle { GREEN } else { INK },
                Cmd::Shuffle,
                cx,
            ))
            .child(button(
                "list-options",
                "more",
                24.,
                INK,
                Cmd::Open(Popup::List),
                cx,
            ))
            .child(space());
        if self.filter_open {
            actions = actions.child(
                row()
                    .gap(px(5.))
                    .rounded(px(6.))
                    .bg(rgba(0xffffff15))
                    .h(px(34.))
                    .pl(px(10.))
                    .w(px(180.))
                    .child(space().h_full().child(self.filter.clone()))
                    .child(button("cancel", "close", 16., SUB, Cmd::Filter, cx)),
            )
        } else {
            actions = actions.child(button("find-in-list", "search", 19., INK, Cmd::Filter, cx))
        }
        actions = actions.child(
            action("order", Cmd::Open(Popup::Sort), cx)
                .gap(px(10.))
                .when(width > 700., |s| {
                    s.child(label(self.sort.name(), 13., 0xccccd1))
                })
                .child(icon("list", 19., INK)),
        );
        col()
            .relative()
            .w_full()
            .h(px(height))
            .flex_none()
            .overflow_hidden()
            .justify_end()
            .child(
                img(art)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            )
            .child(gradient(
                90.,
                if self.page == Page::List(0) {
                    0x08080a78
                } else {
                    0x08080acd
                },
                0x00000000,
            ))
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .w_full()
                    .h(px(height * 0.38))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(rgba(0x11111300), 0.),
                        linear_color_stop(rgb(BG), 1.),
                    )),
            )
            .child(
                col()
                    .px(px(PAD))
                    .pb(px(14.))
                    .w_full()
                    .child(bold(
                        if matches!(self.page, Page::List(_)) {
                            "ПЛЕЙЛІСТ"
                        } else {
                            "МЕДІАТЕКА"
                        },
                        12.,
                        INK,
                    ))
                    .child(bold(
                        self.page_title(self.page).to_owned(),
                        if big { (width * 0.064).min(80.) } else { 44. },
                        INK,
                    ))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(cover(15, 22.).rounded_full())
                            .child(bold("Ivan", 14., INK))
                            .child(label(
                                format!("·  {}  ·  {}", count(ids.len()), mins),
                                14.,
                                0xd4d4db,
                            )),
                    )
                    .child(actions),
            )
    }

    fn table(&self, width: f32, cx: &Cx) -> Div {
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
        let ids = self.visible(cx);
        let mut table = col()
            .w_full()
            .px(px(PAD - 10.))
            .pb(px(24.))
            .flex_none()
            .child(head);
        if ids.is_empty() {
            table = table.child(
                label("Треків не знайдено", 15., SUB)
                    .text_center()
                    .mt(px(38.)),
            )
        }
        for (index, id) in ids.into_iter().enumerate() {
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
                .id(("track", id))
                .h(px(if dense { 41. } else { 60. }))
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
                .child(heart(id, p.prefs.liked.contains(&id), cx))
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
            table = table.child(tr);
        }
        table
    }
    fn library(&self, width: f32, cx: &Cx) -> Div {
        let available = width - 2. * PAD;
        let n = ((available + 18.) / 169.).floor().max(2.);
        let d = ((available + 18.) / n).floor() - 18.;
        let query = self.search.read(cx).content.to_lowercase();
        let mut tiles = row().flex_wrap().gap(px(18.)).w_full();
        let mut has_tiles = false;
        for (i, list) in self.player.prefs.playlists.iter().enumerate() {
            if self.page == Page::Search && !list.title.to_lowercase().contains(&query) {
                continue;
            }
            if self.page == Page::Home && i >= n as usize {
                break;
            }
            has_tiles = true;
            tiles = tiles.child(
                action(("card", i), Cmd::Go(Page::List(i)), cx)
                    .w(px(d))
                    .flex_col()
                    .items_start()
                    .child(cover(list.art, d))
                    .child(bold(list.title.clone(), 15., INK).w_full().mt(px(9.)))
                    .child(label(count(list.tracks.len()), 13., SUB)),
            );
        }
        col()
            .pt(px(BAR + 22.))
            .px(px(PAD))
            .w_full()
            .flex_none()
            .child(
                row()
                    .justify_between()
                    .mb(px(20.))
                    .child(bold(
                        if self.page == Page::Home {
                            "Слухати далі"
                        } else {
                            self.page_title(self.page)
                        }
                        .to_owned(),
                        28.,
                        INK,
                    ))
                    .when(self.page == Page::Library, |s| {
                        s.child(button(
                            "new",
                            "plus",
                            20.,
                            INK,
                            Cmd::Open(Popup::Edit(None)),
                            cx,
                        ))
                    }),
            )
            .when(has_tiles, |s| s.child(tiles).child(div().h(px(28.))))
            .child(bold(
                if self.page == Page::Home {
                    "Нещодавно прослухані"
                } else {
                    "Треки"
                },
                20.,
                INK,
            ))
    }
    fn content(&self, width: f32, height: f32, cx: &Cx) -> Div {
        let hero_height = (width * 0.33)
            .clamp(282., 410.)
            .min((height * 0.48).max(262.));
        let list = matches!(self.page, Page::List(_) | Page::Liked | Page::Recent);
        let scroll = col()
            .id("tracks")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
            .child(if list {
                self.hero(width, hero_height, cx)
            } else {
                self.library(width, cx)
            })
            .child(self.table(width, cx));
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(scroll)
            .child(self.header(width, cx).occlude())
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
            .gap(px(if wide { 10. } else { 3. }))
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
                    .when(wide, |s| s.child(label(device, 13., color))),
            )
            .child(
                row()
                    .gap(px(3.))
                    .w(px(if wide { 128. } else { 90. }))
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
            .border_t_1()
            .border_color(rgb(LINE))
            .bg(rgb(0x0d0d0f))
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .gap(px(9.))
                    .child(
                        action("now", Cmd::Large, cx)
                            .debug_selector(|| "now".into())
                            .max_w(px(width * 0.24 - 42.))
                            .min_w_0()
                            .child(song(t, if wide { 56. } else { 46. }, false, false)),
                    )
                    .child(heart(p.current, p.prefs.liked.contains(&p.current), cx)),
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
    fn queue_panel(&self, width: f32, cx: &Cx) -> Div {
        let p = &self.player;
        let mut panel = col()
            .id("up-next")
            .p(px(17.))
            .bg(rgb(0x0e0e10))
            .h_full()
            .overflow_y_scroll()
            .gap(px(6.))
            .child(
                row()
                    .justify_between()
                    .child(bold("Черга", 21., INK))
                    .child(button("dismiss", "close", 19., SUB, Cmd::Queue, cx)),
            )
            .child(bold("Зараз грає", 14., SUB).my(px(11.)))
            .child(
                action("current", Cmd::Toggle, cx)
                    .p(px(6.))
                    .flex_none()
                    .child(song(p.track(), 41., true, false))
                    .when(p.playing, |s| s.child(icon("eq", 16., GREEN))),
            );
        if !p.manual.is_empty() {
            panel = panel.child(bold("Додані вручну", 14., SUB).my(px(9.)))
        }
        for (i, &id) in p.manual.iter().chain(&p.upcoming).enumerate() {
            if i == p.manual.len() {
                panel = panel.child(
                    bold(format!("Далі · {}", self.page_title(p.source)), 14., SUB)
                        .my(px(9.))
                        .flex_none(),
                )
            }
            panel = panel.child(
                action(("queued", i), Cmd::QueueJump(i), cx)
                    .flex_none()
                    .h(px(51.))
                    .pl(px(6.))
                    .child(song(&p.tracks[id], 39., false, false))
                    .child(button("remove", "close", 15., SUB, Cmd::QueueRemove(i), cx)),
            );
        }
        div()
            .w(px(width))
            .h_full()
            .flex_none()
            .border_l_1()
            .border_color(rgb(LINE))
            .occlude()
            .child(panel)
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
            .child(
                img(format!("c{}.webp", t.art))
                    .absolute()
                    .size_full()
                    .inset_0()
                    .object_fit(ObjectFit::Cover)
                    .opacity(0.13),
            )
            .child(gradient(180., 0x00000000, 0x080809ff))
            .child(
                button("collapse", "down", 25., INK, Cmd::Large, cx)
                    .absolute()
                    .top(px(22.))
                    .left(px(24.)),
            )
            .child(cover(t.art, (h * 0.56).min(490.)).rounded(px(9.)))
            .child(bold(t.title.clone(), 32., INK).mt(px(23.)))
            .child(label(format!("{} · {}", t.artist, t.album), 17., SUB))
    }

    fn overlay(&self, menu: Popup, width: f32, height: f32, cx: &Cx) -> Div {
        let p = &self.player;
        let modal = matches!(menu, Popup::Edit(_) | Popup::Settings);
        let mut lines: Vec<(&'static str, String, Cmd, bool)> = vec![];
        let mut note = None;
        let title = match menu {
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
                note = Some(
                    "Ctrl K — пошук  ·  Q — черга  ·  Пробіл — пауза\n← / → — перемотати на 5 с\n\nДемо без аудіо. Підключення до Soloist і бібліотека змодельовані.",
                );
                "Налаштування"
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
                lines.push(("add", "Додати до черги".into(), Cmd::QueueAdd(id), false));
                lines.push((
                    "plus",
                    "Додати до плейліста".into(),
                    Cmd::Open(Popup::Add(id)),
                    false,
                ));
                lines.push((
                    "heart",
                    if p.prefs.liked.contains(&id) {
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
                lines.push((
                    "add",
                    "Додати список до черги".into(),
                    Cmd::AppendList,
                    false,
                ));
                lines.push((
                    "compact",
                    "Компактний список".into(),
                    Cmd::Dense,
                    p.prefs.dense,
                ));
                self.page_title(self.page)
            }
            Popup::Add(id) => {
                for (i, pl) in p.prefs.playlists.iter().enumerate() {
                    lines.push((
                        "note",
                        pl.title.clone(),
                        Cmd::AddTo(id, i),
                        pl.tracks.contains(&id),
                    ))
                }
                "Додати до плейліста"
            }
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
        let mw = if modal { 390. } else { 294. };
        let mh = if modal {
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
        let side = if self.player.prefs.folded {
            74.
        } else {
            (width * 0.183).clamp(218., 298.)
        };
        let panel = (width * 0.24).clamp(298., 395.);
        let float = width < 1150.;
        let mid = width - side - if self.queue && !float { panel } else { 0. };
        let body = row()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(self.sidebar(side, height < 650., cx))
            .child(self.content(mid, height - FOOT, cx))
            .when(self.queue, |s| {
                s.child(
                    self.queue_panel(panel, cx)
                        .when(float, |q| q.absolute().right_0().top_0().shadow_lg()),
                )
            })
            .when(self.large, |s| s.child(self.large_view(height - FOOT, cx)));
        col()
            .size_full()
            .relative()
            .bg(rgb(BG))
            .text_color(rgb(INK))
            .font_family("Inter")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(body)
            .child(self.footer(width, cx))
            .when_some(self.notice.as_ref(), |s, (text, _)| {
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
