mod auth;
mod live;
mod metadata;
use scroll::{Motion, Pane};
mod account;
mod assets;
mod engine;
mod input;
mod model;
mod scroll;
mod soloist;
mod ui;
use gpui::{prelude::*, *};
use input::TextInput;
use model::*;
use std::borrow::Cow;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Popup {
    WebApi,
    Settings,
    Device,
    Sort,
    Track(Id),
    List,
    Edit(Option<usize>),
    Add(Id),
}
#[derive(Clone, Copy, Debug)]
enum Command {
    Authorize,
    WebDashboard,
    CopyRedirect,
    Login,
    Logout,
    Dashboard,
    PasteKey,
    Update,
    Restart,
    Activate,
    Artist,
    Lyrics,
    OpenArtist,
    OpenTrack(Id),
    SeekMs(u64),
    Go(Page),
    History(bool),
    Fold,
    Like(Id),
    Toggle,
    Start,
    Choose(Id),
    Next,
    Prev,
    Shuffle,
    Repeat,
    Mute,
    Queue,
    Large,
    QueueAdd(Id),
    QueueJump(usize),
    QueueRemove(usize),
    AddTo(Id, usize),
    Remove(Id),
    Open(Popup),
    Close,
    Connect(Device),
    Dense,
    Filter,
    Sort(Sort),
    Submit,
    AppendList,
}
struct WebForm {
    id: Entity<TextInput>,
    secret: Entity<TextInput>,
    redirect: Entity<TextInput>,
    error: Option<&'static str>,
    opened: bool,
}
impl WebForm {
    fn new(cx: &mut Context<Spot>) -> Self {
        let id = cx.new(|cx| {
            let mut field = TextInput::new("Client ID", cx);
            if let Ok(value) = std::env::var("SPOTVORENY_CLIENT_ID") {
                field.set(&value, cx)
            }
            field
        });
        let secret = cx.new(TextInput::secret);
        let redirect = cx.new(|cx| {
            let mut field = TextInput::new(auth::DEFAULT_URI, cx);
            field.set(auth::DEFAULT_URI, cx);
            field
        });
        Self {
            id,
            secret,
            redirect,
            error: None,
            opened: false,
        }
    }
    fn clear_secret(&self, cx: &mut App) {
        self.secret.update(cx, |field, cx| {
            field.reset();
            cx.notify()
        })
    }
}
struct Spot {
    web: WebForm,
    player: Player,
    page: Page,
    back: Vec<Page>,
    forward: Vec<Page>,
    focus: FocusHandle,
    search: Entity<TextInput>,
    filter: Entity<TextInput>,
    editor: Entity<TextInput>,
    filter_open: bool,
    sort: Sort,
    desc: bool,
    queue: bool,
    large: bool,
    popup: Option<Popup>,
    anchor: Point<Pixels>,
    motion: [Motion; 5],
    drag_scroll: Option<(Pane, Pixels, f32)>,
    rows: Vec<Id>,
    likes: std::collections::HashSet<Id>,
    total: u64,
    dirty: bool,
    live: Option<live::Live>,
    demo_ticks: u8,
    notice: Option<(String, std::time::Instant)>,
}
impl Spot {
    fn new(window: &mut Window, cx: &mut Context<Self>, player: Player) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window);
        let search = cx.new(|cx| TextInput::new("Що хочеш послухати?", cx));
        let filter = cx.new(|cx| TextInput::new("Знайти трек", cx));
        let editor = cx.new(|cx| TextInput::new("Назва плейліста", cx));
        cx.observe(&search, |s, field, cx| {
            s.invalidate();
            let empty = field.read(cx).content.is_empty();
            if !empty && s.page != Page::Search {
                s.go(Page::Search, cx)
            } else if empty && s.page == Page::Search {
                s.travel(false, cx)
            }
            cx.notify()
        })
        .detach();
        cx.observe(&filter, |s, _, cx| {
            s.invalidate();
            cx.notify()
        })
        .detach();
        Self {
            web: WebForm::new(cx),
            player,
            page: Page::List(0),
            back: vec![Page::Home],
            forward: vec![],
            focus,
            search,
            filter,
            editor,
            filter_open: false,
            sort: Sort::Custom,
            desc: false,
            queue: false,
            large: false,
            popup: None,
            anchor: Point::default(),
            motion: Default::default(),
            drag_scroll: None,
            rows: vec![],
            likes: Default::default(),
            total: 0,
            dirty: true,
            live: None,
            demo_ticks: 0,
            notice: None,
        }
    }
    fn timer(cx: &mut Context<Self>) {
        cx.spawn(async move |weak, cx| {
            loop {
                Timer::after(Duration::from_millis(250)).await;
                if weak
                    .update(cx, |s, cx| {
                        if s.notice
                            .as_ref()
                            .is_some_and(|(_, time)| time.elapsed() >= Duration::from_secs(2))
                        {
                            s.notice = None;
                            cx.notify()
                        }
                        if s.player.playing {
                            if let Some(l) = &s.live {
                                let next = l
                                    .status
                                    .seconds(true)
                                    .unwrap_or(s.player.position)
                                    .min(s.player.track().seconds);
                                if next == s.player.position && l.panel != Some(live::Panel::Lyrics)
                                {
                                    return;
                                }
                                s.player.position = next;
                            } else {
                                s.demo_ticks += 1;
                                if s.demo_ticks < 4 {
                                    return;
                                }
                                s.demo_ticks = 0;
                                s.player.tick();
                                if matches!(s.page, Page::Recent | Page::Home) {
                                    s.dirty = true
                                }
                            }
                            cx.notify()
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach()
    }
    fn message(&mut self, txt: &str) {
        self.notice = Some((txt.into(), std::time::Instant::now()))
    }
    fn invalidate(&mut self) {
        self.dirty = true;
        self.motion[0].reset()
    }
    fn refresh(&mut self, cx: &App) {
        if !self.dirty {
            return;
        }
        self.rows = self.visible(cx);
        self.total = self
            .rows
            .iter()
            .map(|&id| u64::from(self.player.tracks[id].seconds))
            .sum();
        self.likes = self.player.prefs.liked.iter().copied().collect();
        self.dirty = false
    }
    fn save(&mut self) {
        self.dirty = true;
        if self.live.is_some() {
            return;
        }
        if let Err(err) = self.player.prefs.save() {
            eprintln!("{err}");
            self.message("Не вдалося зберегти зміни")
        }
    }
    fn visible(&self, cx: &App) -> Vec<Id> {
        let term = if self.page == Page::Search {
            self.search.read(cx).content.as_ref()
        } else if self.filter_open {
            self.filter.read(cx).content.as_ref()
        } else {
            ""
        };
        if let Some(l) = &self.live {
            if self.page == Page::Search {
                if let Some((q, ids)) = &l.results
                    && q == term
                {
                    return self
                        .player
                        .filter_ids(ids.clone(), "", self.sort, self.desc);
                }
                return self.player.filter_ids(
                    (1..self.player.tracks.len()).collect(),
                    term,
                    self.sort,
                    self.desc,
                );
            }
            if self.page == Page::Library {
                return vec![];
            }
        }
        self.player.ids(self.page, term, self.sort, self.desc)
    }
    fn page_title(&self, page: Page) -> &str {
        match page {
            Page::List(i) => &self.player.prefs.playlists[i].title,
            Page::Recent => "Нещодавні",
            Page::Liked => "Вподобані треки",
            Page::Home => "Головна",
            Page::Library => "Медіатека",
            Page::Search => "Результати пошуку",
        }
    }
    fn change(&mut self, to: Page, cx: &mut Context<Self>) {
        self.page = to;
        self.invalidate();
        if let (Some(l), Page::List(i)) = (&mut self.live, to) {
            l.loading_list = Some(l.list_id(&self.player, i));
            l.request(account::Request::Load(
                account::Collection::List(l.list_id(&self.player, i)),
                0,
            ));
        }
        self.filter_open = false;
        self.filter.update(cx, |f, _| f.reset());
        if to != Page::Search {
            self.search.update(cx, |f, _| f.reset())
        }
        self.sort = Sort::Custom;
        self.desc = false;
        self.large = false;
    }
    fn go(&mut self, to: Page, cx: &mut Context<Self>) {
        if to != self.page {
            self.back.push(self.page);
            self.forward.clear()
        }
        self.change(to, cx)
    }
    fn travel(&mut self, forward: bool, cx: &mut Context<Self>) {
        let to = if forward {
            self.forward.pop()
        } else {
            self.back.pop()
        };
        if let Some(to) = to {
            if forward {
                self.back.push(self.page)
            } else {
                self.forward.push(self.page)
            };
            self.change(to, cx)
        }
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = e.keystroke.key.as_str();
        if self.popup == Some(Popup::WebApi) {
            match key {
                "escape" => self.dispatch(Command::Close, w, cx),
                "enter" if self.live.as_ref().is_some_and(|l| !l.busy) => {
                    self.dispatch(Command::Authorize, w, cx)
                }
                "tab" if self.live.as_ref().is_some_and(|l| !l.busy) => {
                    let fields = [&self.web.id, &self.web.secret, &self.web.redirect];
                    let index = fields
                        .iter()
                        .position(|field| field.focus_handle(cx).is_focused(w))
                        .unwrap_or_default();
                    fields[(index + if e.keystroke.modifiers.shift { 2 } else { 1 }) % 3]
                        .focus_handle(cx)
                        .focus(w);
                }
                _ => (),
            }
            return;
        }
        if key == "escape" {
            if self.popup.is_some() {
                self.popup = None
            } else if self.large {
                self.large = false
            } else if self.filter_open {
                self.filter_open = false;
                self.invalidate();
                self.filter.update(cx, |f, _| f.reset())
            } else if self.page == Page::Search {
                self.travel(false, cx)
            } else {
                self.queue = false;
                if let Some(l) = &mut self.live {
                    l.panel = None
                }
            }
            self.focus.focus(w);
            cx.notify();
            return;
        }
        if self.popup.is_some() {
            if key == "enter" && matches!(self.popup, Some(Popup::Edit(_))) {
                self.dispatch(Command::Submit, w, cx)
            }
            return;
        }
        if e.keystroke.modifiers.control && key == "k" {
            self.large = false;
            self.search.focus_handle(cx).focus(w);
            cx.notify();
            return;
        }
        if !self.focus.is_focused(w) {
            if key == "enter" {
                if self.search.focus_handle(cx).is_focused(w)
                    && let Some(l) = &self.live
                {
                    if l.profile.is_empty() {
                        self.dispatch(Command::Login, w, cx);
                        return;
                    }
                    let term = self.search.read(cx).content.to_string();
                    if !term.trim().is_empty() {
                        l.request(account::Request::Search(term));
                        self.message("Пошук у Spotify…");
                        cx.notify()
                    }
                }
                self.focus.focus(w)
            }
            return;
        }
        match key {
            "home" | "end" | "pageup" | "pagedown" => {
                let m = &mut self.motion[Pane::Main as usize];
                let step = f32::from(w.viewport_size().height) - 200.;
                m.jump(match key {
                    "home" => 0.,
                    "end" => f32::MAX,
                    "pageup" => m.y - step,
                    _ => m.y + step,
                });
                cx.notify()
            }
            "space" => self.dispatch(Command::Toggle, w, cx),
            "q" => self.dispatch(Command::Queue, w, cx),
            "right" | "left" => {
                let p = &mut self.player;
                let target = if key == "right" {
                    (p.position + 5).min(p.track().seconds - 1)
                } else {
                    p.position.saturating_sub(5)
                };
                self.seek(target);
                cx.notify()
            }
            _ => {}
        }
    }
    fn dispatch(&mut self, cmd: Command, w: &mut Window, cx: &mut Context<Self>) {
        use Command::*;
        let popup = self.popup.take();
        self.focus.focus(w);
        cx.notify();
        if self.live.is_some() && self.live_command(cmd, popup, w, cx) {
            return;
        }
        if self.player.device == Device::Offline
            && matches!(cmd, Toggle | Start | Choose(_) | Next | Prev | QueueJump(_))
        {
            self.popup = Some(Popup::Device);
            return;
        }
        match cmd {
            Login | Authorize | WebDashboard | CopyRedirect | Logout | Dashboard | PasteKey
            | Update | Restart | Activate | Artist | Lyrics | OpenArtist | OpenTrack(_) => {}
            SeekMs(ms) => self.seek_ms(ms),
            Go(page) => self.go(page, cx),
            History(f) => self.travel(f, cx),
            Fold => {
                self.player.prefs.folded ^= true;
                self.save()
            }
            Dense => {
                self.player.prefs.dense ^= true;
                self.save()
            }
            Like(i) => {
                self.player.like(i);
                self.save()
            }
            Toggle => self.player.playing ^= true,
            Start | Choose(_) => {
                let ids = self.visible(cx);
                let Some(&first) = ids.first() else {
                    self.message("У списку немає треків");
                    return;
                };
                if matches!(cmd, Start)
                    && self.player.source == self.page
                    && ids.contains(&self.player.current)
                {
                    self.player.playing ^= true
                } else {
                    let id = if let Choose(i) = cmd { i } else { first };
                    self.player.start(self.page, ids, id)
                }
            }
            Next => self.player.advance(false),
            Prev => self.player.back(),
            Shuffle => self.player.toggle_shuffle(),
            Repeat => {
                use model::Repeat::*;
                self.player.repeat = match self.player.repeat {
                    Off => All,
                    All => One,
                    One => Off,
                };
                self.message(match self.player.repeat {
                    Off => "Без повтору",
                    All => "Повторювати список",
                    One => "Повторювати трек",
                })
            }
            Mute => {
                let p = &mut self.player;
                if p.volume > 0. {
                    p.last_volume = p.volume;
                    p.volume = 0.
                } else {
                    p.volume = p.last_volume
                }
            }
            Queue => {
                self.large = false;
                if let Some(l) = &mut self.live {
                    l.panel = None
                }
                self.queue ^= true
            }
            Large => {
                if let Some(l) = &mut self.live {
                    l.panel = None
                }
                self.large ^= true;
                self.queue = false
            }
            QueueAdd(i) => {
                self.player.manual.push_back(i);
                self.message("Додано до черги")
            }
            AppendList => {
                let ids = self.visible(cx);
                self.player.manual.extend(ids);
                self.message("Додано до черги")
            }
            QueueJump(i) => {
                for _ in 0..=i {
                    self.player.advance(false)
                }
            }
            QueueRemove(i) => {
                let p = &mut self.player;
                let n = p.manual.len();
                if i < n {
                    p.manual.remove(i);
                } else {
                    p.upcoming.remove(i - n);
                }
            }
            Connect(d) => {
                self.player.connect(d);
                self.message(match d {
                    Device::Offline => "Зв’язок із Soloist втрачено",
                    Device::Soloist => "Підключено · Soloist",
                    Device::Phone => "Підключено · iPhone",
                })
            }
            Filter => {
                self.filter_open ^= true;
                self.invalidate();
                if self.filter_open {
                    self.filter.focus_handle(cx).focus(w)
                } else {
                    self.filter.update(cx, |f, _| f.reset())
                }
            }
            Sort(k) => {
                self.desc = k == self.sort && !self.desc;
                self.invalidate();
                self.sort = k
            }
            Open(menu) => {
                self.motion[Pane::Menu as usize].reset();
                self.popup = Some(menu);
                if let Popup::Edit(i) = menu {
                    let title = i
                        .map(|i| self.player.prefs.playlists[i].title.as_str())
                        .unwrap_or_default();
                    self.editor.update(cx, |f, cx| f.set(title, cx));
                    self.editor.focus_handle(cx).focus(w)
                }
            }
            Close => {}
            Submit => {
                if let Some(Popup::Edit(index)) = popup {
                    let title: String = self
                        .editor
                        .read(cx)
                        .content
                        .trim()
                        .chars()
                        .take(48)
                        .collect();
                    if title.is_empty() {
                        self.popup = popup;
                        self.editor.focus_handle(cx).focus(w);
                        return;
                    }
                    let lists = &mut self.player.prefs.playlists;
                    if let Some(i) = index {
                        lists[i].title = title
                    } else {
                        let i = lists.len();
                        lists.push(Playlist {
                            uri: String::new(),
                            image: String::new(),
                            owner: String::new(),
                            title,
                            art: 8,
                            tracks: vec![],
                        });
                        self.go(Page::List(i), cx)
                    }
                    self.save()
                }
            }
            AddTo(id, index) => {
                let ids = &mut self.player.prefs.playlists[index].tracks;
                if !ids.contains(&id) {
                    ids.push(id);
                    self.save();
                    self.message("Додано до плейліста")
                } else {
                    self.message("Уже є в плейлісті")
                }
            }
            Remove(id) => {
                if let Page::List(i) = self.page {
                    self.player.prefs.playlists[i].tracks.retain(|v| *v != id);
                    self.save()
                }
            }
        }
    }
}
fn main() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--metadata-worker")
    {
        if metadata::run().is_err() {
            std::process::exit(1)
        }
        return;
    }
    Application::new()
        .with_assets(assets::Assets::new())
        .run(|cx: &mut App| {
            cx.text_system()
                .add_fonts(vec![
                    Cow::Borrowed(include_bytes!("../assets/Inter-400Regular.ttf")),
                    Cow::Borrowed(include_bytes!("../assets/Inter-700Bold.ttf")),
                ])
                .expect("packaged Inter fonts");
            input::bind(cx);
            let demo = std::env::args().any(|arg| arg == "--demo");
            let mut player = if demo {
                Player::demo()
            } else {
                Player::empty()
            };
            if demo && let Some(prefs) = Preferences::read(player.tracks.len()) {
                player.prefs = prefs;
                player.order_from_preferences();
            }
            let bounds = Bounds::centered(None, size(px(1360.), px(860.)), cx);
            cx.open_window(
                WindowOptions {
                    app_id: Some("spotvoreny".into()),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Spotvoreny".into()),
                        ..Default::default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(760.), px(490.))),
                    ..Default::default()
                },
                |window, cx| {
                    cx.new(|cx| {
                        let mut s = Spot::new(window, cx, player);
                        if !demo {
                            s.connect_live(cx)
                        }
                        Spot::timer(cx);
                        s
                    })
                },
            )
            .expect("open Spotvoreny window");
            cx.on_window_closed(|cx| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
            cx.activate(true)
        })
}

#[cfg(test)]
mod tests {
    use super::{Device, Page, Player, Spot, assets, input};
    use gpui::{AssetSource, Modifiers, TestAppContext, VisualTestContext, px, size};
    #[test]
    fn embedded_assets() {
        let assets = assets::Assets::new();
        let demo = Player::demo();
        for path in ["spotify", "drive.webp", "heart", "eq", "devices", "liked"] {
            assert!(assets.load(path).unwrap().is_some(), "{path}")
        }
        for track in demo.tracks {
            assert!(
                assets
                    .load(&format!("c{}.webp", track.art))
                    .unwrap()
                    .is_some()
            )
        }
    }
    fn click(cx: &mut VisualTestContext, id: &'static str) {
        let bounds = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        cx.simulate_click(bounds.center(), Modifiers::default());
        cx.run_until_parked()
    }
    #[gpui::test]
    fn desktop_controls(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        let row = cx.debug_bounds("track-0").unwrap();
        let play = cx.debug_bounds("play").unwrap();
        assert!(
            row.top() > px(300.) && row.bottom() < play.top(),
            "{row:?} {play:?}"
        );
        assert!(
            play.bottom() < px(860.) && play.top() > px(765.),
            "{play:?}"
        );
        click(cx, "play");
        assert!(!spot.read_with(cx, |s, _| s.player.playing));
        click(cx, "next");
        assert_eq!(spot.read_with(cx, |s, _| s.player.current), 1);
        click(cx, "queue");
        assert!(spot.read_with(cx, |s, _| s.queue));
        click(cx, "device");
        click(cx, "option-2");
        assert_eq!(spot.read_with(cx, |s, _| s.player.device), Device::Offline);
        click(cx, "device");
        click(cx, "option-0");
        assert_eq!(spot.read_with(cx, |s, _| s.player.device), Device::Soloist);
        click(cx, "queue");
        click(cx, "track-3");
        assert_eq!(spot.read_with(cx, |s, _| s.player.current), 3);
        cx.simulate_resize(size(px(820.), px(560.)));
        cx.run_until_parked();
        let row = cx.debug_bounds("track-0").unwrap();
        assert!(
            row.bottom() < cx.debug_bounds("play").unwrap().top(),
            "{row:?}"
        );
    }
    #[gpui::test]
    fn search_keyboard(cx: &mut TestAppContext) {
        cx.update(input::bind);
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("Kavinsky");
        assert_eq!(spot.read_with(cx, |s, cx| s.visible(cx)), vec![0, 6, 16]);
        cx.simulate_keystrokes("escape");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::List(0));
        cx.simulate_keystrokes("space");
        assert!(!spot.read_with(cx, |s, _| s.player.playing));
    }

    #[gpui::test]
    fn layout_and_seek(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        for (width, height) in [(1360., 860.), (1024., 700.), (760., 490.)] {
            cx.simulate_resize(size(px(width), px(height)));
            cx.run_until_parked();
            let now = cx.debug_bounds("now").unwrap();
            let seek = cx.debug_bounds("seek").unwrap();
            let volume = cx.debug_bounds("volume").unwrap();
            let q = cx.debug_bounds("queue").unwrap();
            let header = cx.debug_bounds("search").unwrap();
            let sidebar = cx.debug_bounds("playlists").unwrap();
            assert!(sidebar.size.height >= px(96.), "{sidebar:?}");
            assert!(now.size.width > px(90.) && now.right() < seek.left());
            assert!(
                seek.right() < q.left() && q.right() < volume.left() && volume.right() < px(width)
            );
            assert!(sidebar.right() < header.left() && header.right() < px(width));
            click(cx, "seek");
            assert!((127..=131).contains(&spot.read_with(cx, |s, _| s.player.position)));
            click(cx, "volume");
            assert!((0.45..0.55).contains(&spot.read_with(cx, |s, _| s.player.volume)));
        }
        click(cx, "now");
        assert!(spot.read_with(cx, |s, _| s.large));
        cx.simulate_keystrokes("escape");
        click(cx, "library");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::Library);
        click(cx, "playlist-0");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::List(0));
    }
}
