use crate::i18n as tr;
mod browse;
mod cache;
mod canvas_video;
mod catalog;
mod connect;
mod discovery;
mod display;
mod dj;
mod i18n;
mod jam;
use catalog::{Item, Kind, LibraryFilter, Target};
mod auth;
mod live;
mod lyrics;
mod metadata;
use scroll::{Motion, Pane};
mod account;
mod assets;
mod engine;
mod equalizer;
mod input;
mod mix;
mod model;
mod mpris;
mod music_video;
mod playback;
mod playlist;
mod podcast;
mod release;
mod scroll;
mod search;
mod share;
use share::Link;
mod soloist;
mod ui;
mod video;
mod visualizer;
mod wire {
    include!(concat!(env!("OUT_DIR"), "/wire/mod.rs"));
}
use gpui::{prelude::*, *};
use input::TextInput;
use model::*;
use std::borrow::Cow;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Popup {
    Eq(equalizer::Dialog),
    Languages,
    Dj(Page),
    PlaylistPreview(usize),
    Photo(usize),
    EpisodeFilter,
    EpisodeOrder,
    SleepTimer,
    Description(Page),
    ClearSearches,
    Profile,
    Device,
    Sort,
    LibrarySort,
    Columns,
    Track(Id),
    Media(Page),
    List,
    Edit(Option<usize>),
    Saved(Id),
    New(AddSource),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum AddSource {
    Track(Id),
    Playlist(Page),
}

impl AddSource {
    fn accepts(self, p: &Player, index: usize, user: Option<&str>) -> bool {
        let Some(list) = p.prefs.playlists.get(index) else {
            return false;
        };
        if crate::dj::is_dj(&list.uri)
            || user.is_some_and(|id| !list.collaborative && (id.is_empty() || list.owner_id != id))
        {
            return false;
        }
        match self {
            Self::Playlist(Page::List(i)) => i != index,
            Self::Playlist(Page::Media(n)) => p
                .catalog
                .entries
                .get(n)
                .is_some_and(|e| e.item.uri != list.uri),
            _ => true,
        }
    }

    fn demo_tracks(self, p: &Player) -> Vec<Id> {
        match self {
            Self::Track(id) => vec![id],
            Self::Playlist(page) => p.ids(page, "", Sort::Custom, false),
        }
    }
}
#[derive(Clone, Copy, Debug)]
enum Destination {
    Artist(usize),
    Show,
    Album,
    Radio,
}
#[derive(Clone, Copy, Debug)]
enum Command {
    PickEq(equalizer::Choice),
    ConfirmEq,
    Audio(playback::Action),
    Visual(ui::Edit),
    SettingsTab(ui::SettingsTab),
    SetLanguage(tr::Language),
    Authorize,
    Reauthorize,
    RetrySession,
    LinkSession,
    WebDashboard,
    CopyRedirect,
    SetupKey,
    FinishSetup,
    CancelLogin,
    Logout,
    Dashboard,
    PasteKey,
    Update,
    Restart,
    Transfer(usize),
    Jam(jam::Control),
    Artist,
    CollapseNow,
    Lyrics,
    OpenArtist,
    Visit(Id, Destination),
    TogglePopular,
    Discography(release::Group),
    ArtistTab(catalog::ArtistTab),
    AlbumArtist(usize, usize),
    LoadMore(Target),
    HomeFilter(ui::HomeFilter),
    ExpandShelf(usize),
    Tune(usize),
    HideInPlaylist(Id),
    RestoreHidden(usize),
    SaveItem(usize),
    CopyLink(Link),
    OpenSpotify(Link),
    ShowBioCard,
    About(usize),
    CyclePhoto(usize, bool),
    SkipEpisode(bool),
    EpisodeFilter(podcast::Filter),
    OldestFirst(bool),
    SleepTimer(Option<u16>),
    Latest(usize, podcast::Latest),
    Episode(Id, podcast::Action),
    OpenTrack(Id),
    SeekMs(u64),
    Go(Page),
    SearchTab(search::Tab),
    SearchSubmit,
    QuickResult(search::Tab, Id, bool),
    SearchMore,
    RecentMore,
    ClearQuery,
    ShowSearches,
    RecentSearch(usize, bool),
    ClearSearches,
    ForgetSearch(usize),
    PlaySingle(Id),
    History(bool),
    ToggleColumnNavigation,
    Preview(Option<ui::Preview>),
    PreviousTrack(usize, Id),
    LibraryCategory(LibraryFilter),
    SortLibrary(LibrarySort),
    ViewLibrary(LibraryView),
    QueueHistory(bool),
    Submenu(ui::Flyout),
    ToggleSaved(Page),
    ApplySaved,
    Fold,
    Like(Id),
    Toggle,
    Start,
    Choose(usize),
    PlayFrom(Page, Option<usize>),
    Reveal(Page, usize),
    ScrollMode,
    LyricSource,
    ToggleCanvas,
    ToggleNowPlaying,
    ToggleRemaining,
    SideLyrics,
    FollowLyrics,
    RetryLyrics,
    Next,
    DjJump,
    DjIdea(usize),
    DjSend(bool),
    Prev,
    ListShuffle,
    Shuffle,
    Repeat,
    Mute,
    Queue,
    Large,
    Fullscreen,
    QueueAdd(Id),
    QueueJump(usize),
    QueueRemove(usize),
    AddTo(AddSource, usize),
    Remove(Id),
    Open(Popup),
    CloseDevices,
    Close,
    Connect(Device),
    Dense,
    Filter,
    Sort(Sort),
    ToggleColumn(mix::Column),
    Submit,
    AppendList,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Setup {
    Restoring,
    Account,
    Connections,
    Player,
}

struct WebForm {
    stage: Setup,
    soloist: Entity<TextInput>,
    key_pending: bool,
    key_error: Option<&'static str>,
    id: Entity<TextInput>,
    secret: Entity<TextInput>,
    redirect: Entity<TextInput>,
    error: Option<&'static str>,
}
impl WebForm {
    fn new(cx: &mut Context<Spot>) -> Self {
        let id = cx.new(|cx| {
            let mut field = TextInput::new(tr::client_id, cx);
            if let Ok(value) = std::env::var("SPOTVORENY_CLIENT_ID") {
                field.set(&value, cx)
            }
            field
        });
        let secret = cx.new(|cx| TextInput::masked(tr::client_secret, cx));
        let redirect = cx.new(|cx| {
            let mut field = TextInput::new(|| auth::DEFAULT_URI, cx);
            field.set(auth::DEFAULT_URI, cx);
            field
        });
        Self {
            id,
            secret,
            redirect,
            error: None,
            stage: Setup::Player,
            key_pending: false,
            key_error: None,
            soloist: cx.new(|cx| TextInput::masked(tr::soloist_key, cx)),
        }
    }
    fn clear_secret(&self, cx: &mut App) {
        self.secret.update(cx, |field, cx| {
            field.reset();
            cx.notify()
        })
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Slider {
    Seek,
    Volume,
    Fps,
    Bars,
    Crossfade,
    Gain(usize),
}
struct SliderDrag {
    kind: Slider,
    rect: Bounds<Pixels>,
    value: f32,
    track: Id,
}
impl SliderDrag {
    fn update(&mut self, point: Point<Pixels>) {
        self.value = if matches!(self.kind, Slider::Gain(_)) {
            (self.rect.bottom() - point.y) / self.rect.size.height.max(px(1.))
        } else {
            (point.x - self.rect.left()) / self.rect.size.width.max(px(1.))
        }
        .clamp(0., 1.);
    }
    fn audio_setting(&self) -> Option<playback::Setting> {
        match self.kind {
            Slider::Gain(i) => Some(playback::Setting::Gain(i, (self.value * 24.).round() - 12.)),
            Slider::Crossfade => Some(playback::Setting::DurationMs(
                (self.value * 120.).round() as i32 * 100,
            )),
            _ => None,
        }
    }
}
struct Spot {
    footer_text: Entity<ui::FooterText>,
    window_title: Option<(WindowId, String)>,
    intro: Option<ui::Intro>,
    web: WebForm,
    player: Player,
    last_seek: mpris::LastSeek,
    page: Page,
    back: Vec<Page>,
    forward: Vec<Page>,
    focus: FocusHandle,
    search: Entity<TextInput>,
    find: search::Results,
    search_delay: Option<Task<()>>,
    filter: Entity<TextInput>,
    editor: Entity<TextInput>,
    dj_input: Entity<TextInput>,
    filter_open: bool,
    sort: Sort,
    desc: bool,
    episode_video: Option<ui::EpisodeVideo>,
    episode_poster: Option<(Id, canvas_video::Picture)>,
    podcast: podcast::View,
    sleep_timer: Option<(Id, Option<std::time::Instant>)>,
    canvas_view: Option<ui::CanvasView>,
    now_track: Option<Id>,
    now_collapsed: bool,
    pending_link: Option<(Id, Destination)>,
    queue: bool,
    queue_history: bool,
    playlist_menu: ui::PlaylistMenu,
    library_search: Entity<TextInput>,
    large: bool,
    // Restore the in-window layout that was open before entering fullscreen.
    large_before_fullscreen: Option<bool>,
    popup: Option<Popup>,
    anchor: Point<Pixels>,
    swipe: scroll::Swipe,
    play_motion: ui::PlayMotion,
    motion: [Motion; 6],
    home_y: f32,
    home_filter: ui::HomeFilter,
    expanded_shelf: Option<usize>,
    selected: Option<usize>,
    navigation: ui::Navigation,
    reveal_selection: bool,
    queue_selection: Option<(usize, Id)>,
    slider: Option<SliderDrag>,
    wheel_volume_fraction: f32,
    lyric_motion: ui::LyricMotion,
    eq_input: Entity<TextInput>,
    eq_selected: Option<equalizer::Choice>,
    color_input: Entity<TextInput>,
    languages: ui::LanguagePicker,
    settings_tab: ui::SettingsTab,
    audio: playback::Panel,
    settings_scroll: [ScrollHandle; 5],
    panel_drag: Option<ui::PanelDrag>,
    drag_scroll: Option<(Pane, Pixels, f32)>,
    library_filter: LibraryFilter,
    filter_motion: Motion,
    controls_motion: Motion,
    library_order: Vec<(Page, bool)>,
    filtered_library: Vec<(Page, bool)>,
    profile_order: Vec<Page>,
    rows: Vec<Id>,
    credit_positions: Vec<usize>,
    likes: std::collections::HashSet<Id>,
    total_ms: u64,
    dirty: bool,
    live: Option<live::Live>,
    demo_ticks: u8,
    notice: Option<(String, std::time::Instant)>,
}
impl Spot {
    fn new(window: &mut Window, cx: &mut Context<Self>, player: Player) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window);
        let search = cx.new(|cx| TextInput::search(tr::search_prompt, cx));
        let filter = cx.new(|cx| TextInput::new(tr::find_track, cx));
        let library_search = cx.new(|cx| TextInput::new(tr::search, cx));
        cx.subscribe(&library_search, |s, _, _: &input::TextChanged, cx| {
            s.filter_library(cx);
            cx.notify();
        })
        .detach();
        let editor = cx.new(|cx| TextInput::new(tr::playlist_name, cx));
        let dj_input = cx.new(|cx| TextInput::new(tr::dj_ask, cx));
        cx.subscribe(&dj_input, |s, _, _: &input::TextChanged, cx| {
            if let Some(l) = &mut s.live
                && matches!(l.requests.state, dj::State::Sent)
            {
                l.requests.state = dj::State::Idle;
            }
            cx.notify();
        })
        .detach();
        cx.on_focus(&search.focus_handle(cx), window, |s, _, cx| {
            if s.page != Page::Search {
                s.large = false;
                s.find.highlight = None;
            }
            cx.notify();
        })
        .detach();
        cx.subscribe(&search, |s, field, _: &input::TextChanged, cx| {
            s.search_changed(field.read(cx).content.trim().to_owned(), cx)
        })
        .detach();
        cx.subscribe(&filter, |s, _, _: &input::TextChanged, cx| {
            s.invalidate();
            cx.notify()
        })
        .detach();
        let parent = cx.weak_entity();
        Self {
            footer_text: cx.new(|_| ui::FooterText::new(parent)),
            window_title: None,
            intro: None,
            web: WebForm::new(cx),
            player,
            last_seek: Default::default(),
            page: Page::List(0),
            back: vec![Page::Home],
            forward: vec![],
            focus,
            search,
            find: Default::default(),
            search_delay: None,
            filter,
            editor,
            dj_input,
            filter_open: false,
            sort: Sort::Custom,
            desc: false,
            episode_video: None,
            episode_poster: None,
            podcast: Default::default(),
            sleep_timer: None,
            canvas_view: None,
            now_track: None,
            now_collapsed: false,
            pending_link: None,
            queue: false,
            queue_history: false,
            playlist_menu: ui::PlaylistMenu::new(cx),
            library_search,
            large: false,
            large_before_fullscreen: None,
            popup: None,
            anchor: Point::default(),
            swipe: Default::default(),
            play_motion: Default::default(),
            motion: Default::default(),
            home_y: 0.,
            home_filter: Default::default(),
            expanded_shelf: None,
            selected: None,
            navigation: Default::default(),
            reveal_selection: false,
            queue_selection: None,
            slider: None,
            wheel_volume_fraction: 0.,
            lyric_motion: Default::default(),
            languages: ui::LanguagePicker::new(cx),
            audio: Default::default(),
            settings_tab: Default::default(),
            settings_scroll: Default::default(),
            eq_input: cx.new(|cx| TextInput::new(tr::title, cx)),
            eq_selected: None,
            color_input: cx.new(|cx| TextInput::new(|| "#RRGGBB", cx)),
            panel_drag: None,
            drag_scroll: None,
            library_filter: LibraryFilter::All,
            filter_motion: Default::default(),
            controls_motion: Default::default(),
            library_order: vec![],
            filtered_library: vec![],
            profile_order: vec![],
            rows: vec![],
            credit_positions: vec![],
            likes: Default::default(),
            total_ms: 0,
            dirty: true,
            live: None,
            demo_ticks: 0,
            notice: None,
        }
    }
    fn timer(cx: &mut Context<Self>) {
        cx.spawn(async move |weak, cx| {
            let mut delay = 250;
            loop {
                Timer::after(Duration::from_millis(delay)).await;
                delay = 250;
                if weak
                    .update(cx, |s, cx| {
                        let now = std::time::Instant::now();
                        if s.check_sleep_timer(now) {
                            cx.notify();
                        }
                        if let Some(l) = s.live.as_mut() {
                            l.poll_device(now);
                            if l.poll_jam(now) {
                                cx.notify();
                            }
                            if l.requests.tick(now)
                                || (l.requests.retry_at.is_some()
                                    && matches!(s.popup, Some(Popup::Dj(_))))
                            {
                                cx.notify();
                            }
                            if l.status.check_stall(now) {
                                cx.notify();
                            }
                        }
                        if s.live.as_mut().is_some_and(|l| l.dj_timed_out(now)) {
                            s.restore_dj_prompt(cx);
                            s.message(tr::dj_unconfirmed());
                            cx.notify();
                        }
                        for m in &mut s.motion {
                            if m.hide_idle(now) {
                                cx.notify()
                            }
                        }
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
                                let mut changed = false;
                                let transcript = s.page == Page::Episode(s.player.current)
                                    && s.podcast.tab == podcast::Tab::Transcript;
                                if (l.full_lyrics
                                    || !s.large && (s.now_track.is_some() || transcript))
                                    && let Some(words) = l.words.as_ref().filter(|w| w.synced)
                                    && let Some(ms) = l.status.millis(true)
                                {
                                    let upcoming =
                                        words.lines.partition_point(|(start, _)| *start <= ms);
                                    changed = upcoming.checked_sub(1) != l.last_line;
                                    if let Some((start, _)) = words.lines.get(upcoming) {
                                        let rate = l.status.clock.map_or(1., |(_, _, r)| r);
                                        if rate > 0. {
                                            delay = (((start - ms) as f64 / rate).ceil() as u64)
                                                .clamp(1, 250);
                                        }
                                    }
                                }
                                if next == s.player.position && !changed {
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
        self.selected = None;
        self.navigation.preview = None;
        self.reveal_selection = false;
        self.motion[0].reset()
    }
    fn refresh(&mut self, cx: &App) {
        if !self.dirty {
            return;
        }
        self.library_order = self.player.catalog.library(&self.player.prefs.playlists);
        self.update_library_results(cx);
        self.profile_order.clear();
        if let Some(pages) = self.player.profile_playlists(self.page) {
            self.profile_order.extend(pages);
        }
        if let Some(l) = &mut self.live {
            l.smart.refresh(&self.player);
        }
        if self.sort == Sort::AddedBy && !self.has_contributors() {
            self.sort = Sort::Custom;
            self.desc = false;
        }
        (self.rows, self.credit_positions) = self.visible_rows(cx);
        if matches!(self.popup, Some(Popup::PlaylistPreview(i)) if i >= self.rows.len()) {
            self.popup = None;
        }
        if let Some(l) = &mut self.live {
            l.mix_queue.clear();
            if let Some(part) = self.sort.part() {
                let mut seen = std::collections::HashSet::new();
                l.mix_queue
                    .extend(self.rows.iter().rev().copied().filter(|&id| {
                        let t = &self.player.tracks[id];
                        self.player.catalog.mix.missing(part, t)
                            && account::track_id(&t.uri).is_some()
                            && seen.insert(&t.uri)
                    }));
            }
        }
        self.total_ms = self
            .rows
            .iter()
            .map(|&id| self.player.tracks[id].duration_ms())
            .sum();
        self.likes = self
            .player
            .prefs
            .liked
            .iter()
            .chain(self.player.catalog.saved_episodes())
            .copied()
            .collect();
        self.refresh_navigation();
        self.dirty = false
    }
    fn set_language(&mut self, language: tr::Language, cx: &mut Context<Self>) {
        if self.player.prefs.settings.language == language {
            return;
        }
        let idle = tr::idle();
        tr::set(language);
        self.player.prefs.settings.language = language;
        if let Some(track) = self.player.tracks.first_mut()
            && track.uri.is_empty()
            && track.title == idle
        {
            track.title = tr::idle().into();
        }
        self.notice = None;
        self.expanded_shelf = None;
        self.home_y = 0.;
        let catalog = &mut self.player.catalog;
        if let Some(n) = catalog.episodes {
            catalog.entries[n].item.name = tr::saved_episodes().into();
        }
        if let Some(l) = &self.live {
            // Previous requests are ignored by Catalog::current, including
            // responses that arrive after the new language has been selected.
            catalog.clear_home();
            catalog.browse.clear();
            for entry in &mut catalog.entries {
                entry.details.artist_facts = None;
            }
            if l.metadata_ready && !l.profile.is_empty() {
                self.load_catalog(Target::Home(language));
            }
        } else {
            catalog.localize_demo(&self.player.tracks);
        }
        self.save();
        cx.notify();
    }
    fn persist_preferences(&self) -> anyhow::Result<()> {
        // Simulated UI actions must never overwrite the desktop user's preferences.
        if cfg!(test) {
            return Ok(());
        }
        if self.live.is_some() {
            self.player.prefs.settings.save()
        } else {
            self.player.prefs.save()
        }
    }
    fn save(&mut self) {
        self.dirty = true;
        if let Err(err) = self.persist_preferences() {
            eprintln!("{err}");
            self.message(tr::save_failed())
        }
    }
    fn visible(&self, cx: &App) -> Vec<Id> {
        self.visible_rows(cx).0
    }

    fn visible_rows(&self, cx: &App) -> (Vec<Id>, Vec<usize>) {
        let Some((source, credits)) = self.player.credits(self.page) else {
            return (self.visible_ids(cx, self.sort), vec![]);
        };
        let by_entry = matches!(self.sort, Sort::Date | Sort::AddedBy);
        let rows = self.visible_ids(cx, if by_entry { Sort::Custom } else { self.sort });
        let positions = playlist::credits::positions(source, &rows);
        if !by_entry {
            return (rows, positions);
        }
        let mut pairs = rows
            .into_iter()
            .enumerate()
            .map(|(i, id)| (id, positions.get(i).copied().unwrap_or(i)))
            .collect::<Vec<_>>();
        let down = self.sort.descending(self.desc);
        if self.sort == Sort::Date {
            model::order(&mut pairs, down, |(_, i)| {
                let date = &credits.get(i)?.date;
                (!date.is_empty()).then_some(date)
            });
        } else {
            model::order(&mut pairs, down, |(_, i)| {
                let first = credits.get(i)?.people.first()?;
                Some(self.contributor(&first.user).0.to_lowercase())
            });
        }
        pairs.into_iter().unzip()
    }

    fn visible_ids(&self, cx: &App, sort: Sort) -> Vec<Id> {
        if self.page == Page::Search {
            return self
                .player
                .filter_ids(self.find.tracks().to_vec(), "", sort, self.desc);
        }
        let term = if self.filter_open {
            self.filter.read(cx).content.as_ref()
        } else {
            ""
        };
        if self.live.is_some() && self.page == Page::Library {
            return vec![];
        }
        if let Some(order) = self
            .live
            .as_ref()
            .and_then(|l| l.smart.order(&self.player, self.page))
        {
            return self
                .player
                .filter_ids(order.to_vec(), term, sort, self.desc);
        }
        let mut rows = self.player.ids(self.page, term, sort, self.desc);
        if let Page::Media(n) = self.page
            && self.player.catalog.entries[n].item.kind == Kind::Show
        {
            rows.retain(|&id| self.podcast.filter.includes(&self.player.tracks[id]));
            if self.podcast.oldest_first {
                rows.reverse();
            }
        }
        if let Page::Media(n) = self.page
            && let Some(hidden) = self.hidden_tracks(n)
        {
            rows.retain(|&id| !hidden.contains(&self.player.tracks[id].uri));
        }
        rows
    }
    fn hidden_key(&self, n: usize) -> String {
        let user = self.live.as_ref().map_or("demo", |l| l.user_id.as_str());
        format!("{user}/{}", self.player.catalog.entries[n].item.uri)
    }
    fn hidden_tracks(&self, n: usize) -> Option<&std::collections::HashSet<String>> {
        let hidden = &self.player.prefs.settings.hidden_tracks;
        if hidden.is_empty() {
            return None;
        }
        hidden.get(&self.hidden_key(n))
    }
    fn page_title(&self, page: Page) -> &str {
        match page {
            Page::List(i) => &self.player.prefs.playlists[i].title,
            Page::Episode(id) => &self.player.tracks[id].title,
            Page::Recent => tr::recent(),
            Page::Liked => tr::liked_songs(),
            Page::Home => tr::home(),
            Page::About(i) | Page::Media(i) => &self.player.catalog.entries[i].item.name,
            Page::Library => tr::library(),
            Page::Profile => tr::profile(),
            Page::Settings => tr::settings(),
            Page::Search => tr::results(),
            Page::Browse(id) => self
                .player
                .catalog
                .browse
                .get(&id)
                .map(|p| p.title.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(tr::search()),
        }
    }
    fn change(&mut self, to: Page, cx: &mut Context<Self>) {
        self.leave_page(to);
        if let Page::About(n) = to
            && self.live.as_ref().is_some_and(|l| l.metadata_ready)
        {
            self.load_catalog(Target::ArtistFacts(n, tr::current()));
        }
        if let Some(l) = &mut self.live
            && l.full_lyrics
        {
            l.full_lyrics = false;
        }
        // About has its own history entry but leaves the artist list underneath intact.
        if matches!((self.page, to),
            (Page::Media(a), Page::About(b)) | (Page::About(a), Page::Media(b)) if a == b)
        {
            self.page = to;
            self.navigation.preview = None;
            self.refresh_navigation();
            return;
        }
        if self.page == Page::Home {
            self.home_y = self.motion[0].y;
        }
        if let Page::Browse(id) = self.page
            && let Some(data) = self.player.catalog.browse.get_mut(&id)
        {
            data.scroll = self.motion[0].y;
        }
        self.pending_link = None;
        self.play_motion = Default::default();
        if self.page == Page::Search {
            self.find.scroll = self.motion[0].y;
        }
        if to == Page::Settings && self.page != to {
            self.settings_tab = Default::default();
            self.settings_scroll = Default::default();
        }
        // A Spotify playlist can arrive through either library API. Use the
        // same metadata and track snapshot as its home/search card.
        let to = if let Page::List(i) = to
            && self.live.as_ref().is_some_and(|l| l.metadata_ready)
            && let Some(list) = self.player.prefs.playlists.get(i)
            && list.owner_id == "spotify"
            && list.uri.starts_with("spotify:playlist:")
        {
            Page::Media(self.player.catalog.add(Item {
                kind: Kind::Playlist,
                uri: list.uri.clone(),
                name: list.title.clone(),
                image: list.image.clone(),
                subtitle: list.description.clone(),
                art: list.art,
            }))
        } else {
            to
        };
        self.controls_motion.reset();
        self.page = to;
        self.podcast = Default::default();
        if let Page::Episode(id) = to
            && let Some(l) = &mut self.live
        {
            l.request_episode(&self.player, id);
        }
        self.invalidate();
        if let Page::Browse(id) = to {
            let page = self.player.catalog.browse.entry(id).or_default();
            self.motion[0].restore(page.scroll);
            if !page.data.loaded && self.live.as_ref().is_some_and(|l| l.metadata_ready) {
                self.load_catalog(Target::Browse(id, tr::current()));
            }
        }
        if to == Page::Profile
            && !self.player.catalog.profile.loaded
            && self.live.as_ref().is_some_and(|l| l.metadata_ready)
        {
            self.load_catalog(Target::Profile);
        }
        if let Page::Media(i) = to {
            let entry = &self.player.catalog.entries[i];
            if !entry.data.loaded
                && (entry.item.kind != Kind::Profile
                    || self.live.as_ref().is_some_and(|l| l.metadata_ready))
            {
                self.load_catalog(Target::Detail(i));
            }
            // A card preview can load artist details before the page opens.
            let entry = &self.player.catalog.entries[i];
            if entry.item.kind == Kind::Artist
                && !entry.details.discography[release::Group::All as usize].loaded
            {
                self.load_catalog(Target::Releases(i, release::Group::All));
            }
        }
        if let Page::List(i) = to {
            self.load_playlist(i);
        }
        self.filter_open = false;
        self.filter.update(cx, |f, _| f.reset());
        if to != Page::Search {
            self.search.update(cx, |f, _| f.reset())
        } else {
            self.motion[0].restore(self.find.scroll);
            if self.search.read(cx).content.is_empty() && !self.find.term.is_empty() {
                self.search.update(cx, |f, cx| f.set(&self.find.term, cx));
            }
        }
        self.sort = Sort::Custom;
        self.desc = false;
        self.large = false;
    }
    fn go(&mut self, to: Page, cx: &mut Context<Self>) {
        if let Page::Media(n) | Page::About(n) = to
            && !self.player.catalog.entries[n].item.navigable()
        {
            return;
        }
        let to = if let Page::Media(n) = to
            && let Some(id) = self.player.catalog.entries[n]
                .item
                .uri
                .strip_prefix("spotify:user:")
            && self.live.as_ref().is_some_and(|l| l.user_id == id)
        {
            Page::Profile
        } else {
            to
        };
        if to != self.page {
            self.back.push(self.page);
            self.forward.clear()
        }
        self.change(to, cx)
    }
    fn open_settings(&mut self, tab: ui::SettingsTab, cx: &mut Context<Self>) {
        if self.page != Page::Settings || self.live.as_ref().is_some_and(|l| l.full_lyrics) {
            self.go(Page::Settings, cx);
        }
        if tab == ui::SettingsTab::Playback
            && self.settings_tab != tab
            && self.audio.draft == self.audio.saved.fields
        {
            self.audio_action(playback::Action::Reload);
        }
        self.settings_tab = tab;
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
            self.change(to, cx);
            if to == Page::Home {
                self.motion[0].restore(self.home_y)
            }
        }
    }
    fn navigate(&mut self, forward: bool, w: &mut Window, cx: &mut Context<Self>) {
        let command = if self.popup.is_some() {
            if forward {
                return;
            }
            Command::Close
        } else if self.large && !forward {
            Command::Large
        } else if !forward && self.live.as_ref().is_some_and(|l| l.full_lyrics) {
            Command::Lyrics
        } else {
            Command::History(forward)
        };
        self.dispatch(command, w, cx)
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = e.keystroke.key.as_str();
        if self.intro.take().is_some() {
            cx.notify();
            if matches!(key, "escape" | "space" | "enter") {
                cx.stop_propagation();
                return;
            }
        }
        if self.popup == Some(Popup::Languages) {
            if let Some(cmd) = self.languages.key(key) {
                self.dispatch(cmd, w, cx);
            }
            if matches!(key, "up" | "down" | "enter" | "escape") {
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        if self.web.stage != Setup::Player {
            let busy = self.live.as_ref().is_some_and(|l| l.busy);
            match key {
                "escape" if busy || self.web.stage == Setup::Restoring => {
                    self.dispatch(Command::CancelLogin, w, cx)
                }
                "enter" if !busy && self.web.stage == Setup::Account => {
                    self.dispatch(Command::Authorize, w, cx)
                }
                "enter" if !busy && self.web.stage == Setup::Connections => {
                    if self.web.soloist.focus_handle(cx).is_focused(w) {
                        self.dispatch(Command::SetupKey, w, cx)
                    } else if self.live.as_ref().is_some_and(|l| !l.metadata_ready) {
                        self.dispatch(Command::LinkSession, w, cx)
                    } else {
                        self.dispatch(Command::FinishSetup, w, cx)
                    }
                }
                "tab" if !busy && self.web.stage == Setup::Account => {
                    let fields = [&self.web.id, &self.web.secret, &self.web.redirect];
                    let shift = e.keystroke.modifiers.shift;
                    let index = fields
                        .iter()
                        .position(|field| field.focus_handle(cx).is_focused(w))
                        .map_or(if shift { 2 } else { 0 }, |i| {
                            (i + if shift { 2 } else { 1 }) % 3
                        });
                    fields[index].focus_handle(cx).focus(w);
                }
                _ => (),
            }
            return;
        }
        if let Page::About(n) = self.page
            && matches!(self.popup, None | Some(Popup::Photo(_)))
            && matches!(key, "left" | "right")
            && self.focus.is_focused(w)
            && self.player.catalog.entries[n].details.gallery.len() > 1
        {
            self.dispatch(Command::CyclePhoto(n, key == "right"), w, cx);
            return;
        }
        if self.popup.is_none() && self.library_search.focus_handle(cx).is_focused(w) {
            if key == "escape" || key == "enter" {
                if key == "escape" {
                    self.library_search.update(cx, |f, cx| f.set("", cx));
                } else if let Some(&(page, _)) = self.filtered_library.first() {
                    self.dispatch(Command::Go(page), w, cx);
                }
                self.focus.focus(w);
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        if self.search_history_open(w, cx) {
            let typing = !self.search.read(cx).content.trim().is_empty();
            match key {
                "escape" => {
                    self.focus.focus(w);
                    cx.notify();
                    return;
                }
                "up" | "down" => {
                    let len = if typing {
                        self.find.suggestions().count()
                    } else {
                        self.find.recent.len().min(search::QUICK_LIMIT)
                    };
                    if len == 0 {
                        return;
                    }
                    self.find.highlight = Some(match (key, self.find.highlight) {
                        ("down", None) => 0,
                        ("down", Some(i)) => (i + 1) % len,
                        (_, i) => (i.unwrap_or(0) + len - 1) % len,
                    });
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "enter" => {
                    cx.stop_propagation();
                    let cmd = if typing {
                        self.find
                            .highlight
                            .and_then(|i| self.find.suggestions().nth(i))
                            .map_or(Command::SearchSubmit, |(tab, id)| {
                                Command::QuickResult(tab, id, false)
                            })
                    } else {
                        self.find
                            .highlight
                            .map_or(Command::ShowSearches, |i| Command::RecentSearch(i, false))
                    };
                    self.dispatch(cmd, w, cx);
                    return;
                }
                _ => {}
            }
        }
        if key == "escape" {
            self.pending_link = None;
            if self.popup.is_some() {
                self.popup = None
            } else if self.large_before_fullscreen.is_some() {
                self.dispatch(Command::Fullscreen, w, cx);
            } else if self.large {
                self.large = false
            } else if matches!(self.page, Page::About(_)) {
                self.travel(false, cx)
            } else if self.devices_open() {
                self.dispatch(Command::CloseDevices, w, cx);
            } else if self.queue {
                self.queue = false
            } else if let Some(l) = &mut self.live
                && (l.full_lyrics || l.side_lyrics)
            {
                if l.full_lyrics {
                    l.full_lyrics = false
                } else {
                    l.side_lyrics = false
                }
                self.lyric_motion.reset_lines();
            } else if self.column_preview().is_some() {
                self.select_preview(None);
            } else if matches!(self.page, Page::Settings | Page::Library)
                || self.player.catalog.profile_data(self.page).is_some()
            {
                self.travel(false, cx)
            } else if self.filter_open {
                self.filter_open = false;
                if !self.filter.read(cx).content.is_empty() {
                    self.filter.update(cx, |f, _| f.reset());
                    self.invalidate();
                }
            } else if self.page == Page::Search {
                self.travel(false, cx)
            } else {
                self.selected = None
            }
            self.focus.focus(w);
            cx.notify();
            return;
        }
        if self.popup.is_some() {
            if key == "enter" && matches!(self.popup, Some(Popup::Eq(equalizer::Dialog::Save))) {
                cx.stop_propagation();
                self.dispatch(Command::ConfirmEq, w, cx);
                return;
            }
            if key == "enter" && matches!(self.popup, Some(Popup::Dj(_))) {
                cx.stop_propagation();
                self.dispatch(Command::DjSend(false), w, cx);
                return;
            }
            if key == "enter" && matches!(self.popup, Some(Popup::Edit(_) | Popup::New(_))) {
                self.dispatch(Command::Submit, w, cx)
            }
            return;
        }
        if matches!(self.page, Page::About(_)) {
            return;
        }
        if e.keystroke.modifiers.control && key == "," {
            self.dispatch(Command::Go(Page::Settings), w, cx);
            return;
        }
        if e.keystroke.modifiers.control && matches!(key, "k" | "l") {
            self.large = false;
            if key == "k"
                && self.page != Page::Search
                && self.find.recent.is_empty()
                && self.search.read(cx).content.is_empty()
            {
                self.dispatch(Command::ShowSearches, w, cx);
            }
            if key == "l" {
                self.search
                    .update(cx, |field, cx| field.set(&field.content.clone(), cx));
            }
            self.search.focus_handle(cx).focus(w);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if !self.focus.is_focused(w) {
            if key == "enter" {
                if self.page == Page::Settings && self.color_input.focus_handle(cx).is_focused(w) {
                    self.dispatch(Command::Visual(ui::Edit::Add(true)), w, cx);
                    return;
                }
                if self.search.focus_handle(cx).is_focused(w) {
                    cx.stop_propagation();
                    self.submit_search(cx);
                    cx.notify();
                }
                self.focus.focus(w)
            }
            return;
        }
        match key {
            "n" if e.keystroke.modifiers.control && !e.is_held => {
                self.dispatch(Command::Open(Popup::Edit(None)), w, cx);
                cx.stop_propagation();
            }
            "r" if e.keystroke.modifiers.control && !e.is_held => {
                if let Some(l) = &self.live
                    && !l.profile.is_empty()
                {
                    let collection = match self.page {
                        Page::Liked => account::Collection::Liked,
                        Page::Recent => account::Collection::Recent,
                        Page::List(i) => account::Collection::List(l.list_id(&self.player, i)),
                        _ => return,
                    };
                    l.request(account::Request::Refresh(collection));
                    self.message(tr::refreshing());
                    cx.notify()
                }
            }
            "home" | "end" | "pageup" | "pagedown" => {
                let m = &mut self.motion[Pane::Main as usize];
                let step = f32::from(w.viewport_size().height) - 200.;
                m.show();
                m.jump(match key {
                    "home" => 0.,
                    "end" => f32::MAX,
                    "pageup" => m.y - step,
                    _ => m.y + step,
                });
                cx.notify()
            }
            "enter"
                if self.queue
                    && self.queue_history
                    && let Some((i, id)) = self.queue_selection
                    && self.player.recent.get(i) == Some(&id) =>
            {
                self.dispatch(Command::PlaySingle(id), w, cx)
            }
            "enter"
                if self.queue
                    && !self.queue_history
                    && let Some((i, id)) = self.queue_selection
                    && self
                        .player
                        .manual
                        .iter()
                        .chain(&self.player.upcoming)
                        .nth(i)
                        == Some(&id) =>
            {
                self.dispatch(Command::QueueJump(i), w, cx)
            }
            "enter"
                if let Some(item) = self.column_preview()
                    && (self.navigation.preview.is_some()
                        || matches!(item.open(&self.player), Command::Go(Page::Episode(_)))) =>
            {
                self.dispatch(item.open(&self.player), w, cx)
            }
            "enter"
                if let Some(i) = self.selected
                    && i < self.rows.len() =>
            {
                self.dispatch(Command::Choose(i), w, cx)
            }
            "up" | "down" if e.keystroke.modifiers.control => {
                self.volume(
                    (self.player.volume + if key == "up" { 0.05 } else { -0.05 }).clamp(0., 1.),
                );
                cx.notify()
            }
            "up" | "down" if self.move_preview(key == "down") => {
                cx.stop_propagation();
                cx.notify()
            }
            "right" | "left" if e.keystroke.modifiers.control => self.dispatch(
                if key == "right" {
                    Command::Next
                } else {
                    Command::Prev
                },
                w,
                cx,
            ),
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
    fn prefetch_catalog(&mut self, target: Target, offset: usize, cx: &mut Context<Self>) {
        let c = &mut self.player.catalog;
        if !c.current(target) {
            return;
        }
        let data = c.data(target);
        if !data.busy && data.error.is_none() && data.next == Some(offset) {
            self.load_catalog(target);
            cx.notify();
        }
    }
    fn load_playlist(&mut self, i: usize) {
        let Some(l) = &mut self.live else { return };
        let id = l.list_id(&self.player, i);
        if l.loading_list.as_ref() != Some(&id) {
            l.loading_list = Some(id.clone());
            l.request(account::Request::Load(account::Collection::List(id), 0));
        }
    }
    fn load_catalog(&mut self, target: Target) {
        let c = &mut self.player.catalog;
        if !c.current(target) {
            return;
        }
        let data = c.data(target);
        if data.busy {
            return;
        }
        let offset = data.next.unwrap_or_default();
        if let Some(l) = &self.live {
            data.busy = true;
            data.error = None;
            let item = if let Target::Detail(i)
            | Target::Releases(i, _)
            | Target::ArtistFacts(i, _) = target
            {
                Some(c.entries[i].item.clone())
            } else {
                None
            };
            l.request(account::Request::Discover(target, offset, item));
        }
    }
    fn visit(&mut self, id: Id, dest: Destination, resolve: bool, cx: &mut Context<Self>) {
        self.pending_link = None;
        let t = &self.player.tracks[id];
        let demo = self.live.is_none();
        let (kind, uri, name) = match dest {
            Destination::Artist(index) => {
                let Some((key, name)) = t.artist_link(index) else {
                    return;
                };
                let uri = if demo {
                    format!("demo:artist:{name}")
                } else if account::valid(key) {
                    format!("spotify:artist:{key}")
                } else {
                    String::new()
                };
                (Kind::Artist, uri, name.to_owned())
            }
            Destination::Show => {
                let uri = if matches!(share::parts(&t.album_uri), Some(("show", _))) {
                    t.album_uri.clone()
                } else {
                    String::new()
                };
                (Kind::Show, uri, t.artist.clone())
            }
            Destination::Album => {
                let uri = if demo {
                    format!("demo:album:{}", t.album)
                } else if t
                    .album_uri
                    .strip_prefix("spotify:album:")
                    .is_some_and(account::valid)
                {
                    t.album_uri.clone()
                } else {
                    String::new()
                };
                (Kind::Album, uri, t.album.clone())
            }
            Destination::Radio => {
                let uri = if demo {
                    format!("demo:radio:{id}")
                } else if let Some(key) = account::track_id(&t.uri) {
                    format!("spotify:station:track:{key}")
                } else {
                    return;
                };
                (Kind::Radio, uri, t.title.clone())
            }
        };
        if let Some(l) = &self.live {
            if l.profile.is_empty() || (kind == Kind::Radio && !l.metadata_ready) {
                let need_session = !l.profile.is_empty();
                self.open_settings(ui::SettingsTab::Connections, cx);
                self.message(if need_session {
                    tr::radio_requires_session()
                } else {
                    tr::sign_in()
                });
                return;
            }
            if uri.is_empty() || name.is_empty() {
                if resolve && matches!(share::parts(&t.uri), Some(("episode" | "track", _))) {
                    self.pending_link = Some((id, dest));
                    l.request(account::Request::Resolve(t.uri.clone()));
                } else {
                    self.message(tr::missing_track())
                }
                return;
            }
        }
        let n = self.player.catalog.add(Item {
            kind,
            uri,
            name,
            art: t.art,
            subtitle: if matches!(kind, Kind::Artist | Kind::Show) {
                String::new()
            } else {
                t.artist.clone()
            },
            image: if kind == Kind::Artist {
                String::new()
            } else {
                t.image.clone()
            },
        });
        if kind == Kind::Artist
            && let Some(card) = self
                .live
                .as_ref()
                .and_then(|l| l.card.as_ref())
                .filter(|card| {
                    self.player.catalog.entries[n]
                        .item
                        .uri
                        .strip_prefix("spotify:artist:")
                        == Some(card.id.as_str())
                })
        {
            let entry = &mut self.player.catalog.entries[n];
            if !entry.data.loaded {
                if !card.photo.is_empty() {
                    entry.item.image.clone_from(&card.photo);
                }
                if !card.stats.is_empty() {
                    entry.item.subtitle.clone_from(&card.stats);
                }
                entry.details.verified = card.verified;
                entry.details.banner.clone_from(&card.banner);
                entry.details.bio.clone_from(&card.bio);
            }
        }
        if demo && kind == Kind::Radio {
            let data = &mut self.player.catalog.entries[n].data;
            data.ids = (0..self.player.tracks.len())
                .map(|i| (id + i) % self.player.tracks.len())
                .collect();
            data.loaded = true;
        }
        if let Some(l) = &mut self.live {
            l.full_lyrics = false;
        }
        self.queue = false;
        self.go(Page::Media(n), cx)
    }
    fn dispatch(&mut self, cmd: Command, w: &mut Window, cx: &mut Context<Self>) {
        use Command::*;
        self.pending_link = None;
        if let Some(Popup::Dj(page)) = self.popup
            && let Some(l) = &mut self.live
        {
            match cmd {
                DjIdea(i) => {
                    if let Some(text) = l.requests.ideas.get(i) {
                        self.dj_input.update(cx, |f, cx| f.fill(text, cx));
                        self.dj_input.focus_handle(cx).focus(w);
                    }
                    return;
                }
                DjSend(pick) => {
                    let text = self.dj_input.read(cx).content.trim();
                    if !pick && !dj::valid_prompt(text) {
                        return;
                    }
                    let prompt = (!pick).then(|| text.to_owned());
                    if l.ask_dj(page, &self.player, prompt.clone()) {
                        l.requests.restore = prompt;
                        if !pick {
                            self.dj_input.update(cx, |field, cx| {
                                field.reset();
                                cx.notify();
                            });
                        }
                    }
                    if l.dj_active() {
                        self.queue = false;
                        self.queue_selection = None;
                    }
                    cx.notify();
                    return;
                }
                _ => {}
            }
        }
        match cmd {
            Submenu(child) => {
                self.open_submenu(child, w, cx);
                return;
            }
            ToggleSaved(page) => {
                if let Some(Popup::Saved(id)) = self.popup {
                    self.toggle_saved(id, page);
                    cx.notify();
                }
                return;
            }
            _ => {}
        }
        self.playlist_menu.dismiss.take();
        self.playlist_menu.child = None;
        // Check the actual selection before starting a device, changing the
        // current queue or recording a search result. Keep display indices intact.
        let target = match cmd {
            Choose(i) => self.rows.get(i).copied(),
            PlayFrom(page, Some(i)) => self.page_tracks(page).nth(i),
            PlaySingle(id) | QueueAdd(id) => Some(id),
            QueueJump(i) => self
                .player
                .manual
                .iter()
                .chain(&self.player.upcoming)
                .nth(i)
                .copied(),
            _ => None,
        };
        if target.is_some_and(|id| self.player.tracks[id].unavailable()) {
            self.popup = None;
            self.message(tr::track_unavailable());
            cx.notify();
            return;
        }
        self.remember_result(cmd);
        if let Go(page @ Page::Media(n)) = cmd
            && self.player.catalog.entries[n].item.kind == Kind::Audiobook
        {
            if let Some(url) = Link::Page(page).url(&self.player) {
                cx.open_url(&url)
            }
            return;
        }
        let cmd = match cmd {
            PlayFrom(Page::Media(n), None)
                if self.live.is_some()
                    && matches!(
                        share::parts(&self.player.catalog.entries[n].item.uri),
                        Some(("show", _))
                    ) =>
            {
                Latest(n, podcast::Latest::Play)
            }
            Go(page) if self.player.dj_uri(page).is_some() => PlayFrom(page, None),
            _ => cmd,
        };
        let popup = self.popup.take();
        self.focus.focus(w);
        if matches!(cmd, Artist | SideLyrics) {
            self.now_collapsed = false;
        }
        if matches!(cmd, Artist) && self.player.prefs.settings.column_navigation {
            self.select_preview(None);
        }
        cx.notify();
        if self.live.is_some() && self.live_command(cmd, w, cx) {
            return;
        }
        if self.player.device == Device::Offline
            && matches!(
                cmd,
                Toggle
                    | Start
                    | Choose(_)
                    | PlaySingle(_)
                    | PlayFrom(..)
                    | Next
                    | Prev
                    | QueueJump(_)
            )
        {
            self.popup = Some(Popup::Device);
            return;
        }
        match cmd {
            SetupKey | FinishSetup | CancelLogin | RetrySession | Reauthorize | LinkSession
            | RetryLyrics | Authorize | WebDashboard | CopyRedirect | Logout | Dashboard
            | PasteKey | Update | Restart | Transfer(_) | Jam(_) | Lyrics | SideLyrics
            | OpenArtist | OpenTrack(_) | DjJump | DjIdea(_) | DjSend(_) => {}
            Submenu(_) | ToggleSaved(_) => unreachable!(),
            ApplySaved => {
                if let Some(Popup::Saved(id)) = popup {
                    self.apply_saved(id);
                }
            }
            QueueHistory(history) => {
                self.queue_history = history;
                self.queue_selection = None;
                self.motion[Pane::Queue as usize].reset();
                if history
                    && let Some(l) = &mut self.live
                    && !l.loading_recent
                    && !l.profile.is_empty()
                {
                    l.loading_recent = true;
                    l.request(account::Request::Load(account::Collection::Recent, 0));
                }
            }
            SortLibrary(sort) => {
                self.player.prefs.settings.library_sort = sort;
                self.save();
                self.filter_library(cx);
            }
            ViewLibrary(view) => {
                if self.expanded_library() {
                    self.player.prefs.settings.expanded_library_view = Some(view);
                    self.motion[Pane::Main as usize].reset();
                } else {
                    self.player.prefs.settings.library_view = view;
                    self.motion[Pane::Library as usize].reset();
                }
                self.save();
            }
            LibraryCategory(filter) => {
                self.library_filter = if self.library_filter == filter {
                    LibraryFilter::All
                } else {
                    filter
                };
                if self.library_filter == LibraryFilter::Podcasts
                    && self.player.catalog.shows.error.is_some()
                {
                    self.load_catalog(Target::SavedShows);
                }
                self.motion[Pane::Library as usize].reset();
                if self.page == Page::Library {
                    self.motion[Pane::Main as usize].reset();
                    self.play_motion = Default::default();
                }
                self.dirty = true;
            }
            SearchTab(tab) => {
                if self.find.tab != tab {
                    self.find.tab = tab;
                    if self.find.pending.as_ref().is_some_and(|q| q.tab != tab) {
                        self.find.pending = None;
                    }
                    self.find.error = None;
                    self.sort = model::Sort::Custom;
                    self.desc = false;
                    self.invalidate();
                }
            }
            SearchSubmit => self.submit_search(cx),
            QuickResult(tab, id, play) => self.open_suggestion(tab, id, play, w, cx),
            SearchMore => self.load_search(),
            RecentMore => {
                if let Some(l) = &mut self.live {
                    l.load_older_recent();
                }
            }
            ClearQuery => {
                self.search.update(cx, |field, cx| field.set("", cx));
                self.search.focus_handle(cx).focus(w);
            }
            ShowSearches => {
                self.search_delay.take();
                self.find.reset(String::new());
                self.go(Page::Search, cx);
            }
            RecentSearch(i, play) => self.open_recent(i, play, w, cx),
            ForgetSearch(i) => {
                if i < self.find.recent.len() {
                    self.find.recent.remove(i);
                    self.find.highlight = None;
                    self.save_searches();
                    if self.page != Page::Search && !self.find.recent.is_empty() {
                        self.search.focus_handle(cx).focus(w);
                    }
                }
            }
            ClearSearches => {
                self.find.recent.clear();
                self.find.highlight = None;
                self.save_searches();
            }
            PlaySingle(id) => self.player.start(Page::Search, vec![id], id),
            PickEq(choice) => self.pick_eq(choice),
            ConfirmEq => {
                if let Some(Popup::Eq(dialog)) = popup {
                    self.confirm_eq(dialog, w, cx);
                }
            }
            Audio(action) => self.audio_action(action),
            SettingsTab(tab) => self.open_settings(tab, cx),
            SetLanguage(language) => self.set_language(language, cx),
            Visual(edit) => self.edit_visualizer(edit, cx),
            Artist => {
                self.motion[Pane::Now as usize].reset();
                self.queue = false;
                self.large = false
            }
            CollapseNow => {
                self.now_collapsed = true;
                if let Some(l) = &mut self.live {
                    l.side_lyrics = false;
                }
            }
            Visit(id, dest) => self.visit(id, dest, true, cx),
            AlbumArtist(n, index) => {
                if let Some((id, name)) = self.player.catalog.entries[n]
                    .details
                    .release
                    .as_ref()
                    .and_then(|r| r.artists.get(index))
                    && account::valid(id)
                    && !catalog::various_artists(id, name)
                {
                    let i = self.player.catalog.add(Item {
                        uri: format!("spotify:artist:{id}"),
                        kind: Kind::Artist,
                        name: name.clone(),
                        subtitle: String::new(),
                        image: String::new(),
                        art: 0,
                    });
                    self.go(Page::Media(i), cx);
                }
            }
            ArtistTab(tab) => {
                if let Page::Media(n) = self.page {
                    self.player.catalog.entries[n].details.artist_tab = tab;
                    self.play_motion = Default::default();
                }
            }
            TogglePopular => self.toggle_popular(),
            Discography(group) => {
                if let Page::Media(n) = self.page {
                    let detail = &mut self.player.catalog.entries[n].details;
                    detail.group = group;
                    let data = &mut detail.discography[group as usize];
                    self.play_motion = Default::default();
                    if !data.loaded {
                        self.load_catalog(Target::Releases(n, group));
                    }
                }
            }
            LoadMore(target) => self.load_catalog(target),
            HomeFilter(tab) => {
                if self.home_filter != tab {
                    for (_, section) in &self.player.catalog.sections {
                        if let Some(strip) = section.strip.get() {
                            strip.borrow_mut().reset();
                        }
                    }
                }
                self.home_filter = tab;
                self.expanded_shelf = None;
                self.play_motion = Default::default();
                self.invalidate();
            }
            ExpandShelf(r) => {
                let expanded = if let Page::Browse(id) = self.page {
                    &mut self
                        .player
                        .catalog
                        .browse
                        .entry(id)
                        .or_default()
                        .expanded_shelf
                } else {
                    &mut self.expanded_shelf
                };
                *expanded = (*expanded != Some(r)).then_some(r);
                self.play_motion = Default::default();
            }
            OpenSpotify(link) => {
                if let Some(url) = link.url(&self.player) {
                    cx.open_url(&url);
                }
            }
            CopyLink(link) => {
                if let Some(url) = link.url(&self.player) {
                    self.copy_link(url, tr::copied(), cx);
                }
            }
            Tune(index) => {
                if let Page::Media(n) = self.page
                    && let Some(l) = &self.live
                {
                    let entry = &mut self.player.catalog.entries[n];
                    if entry.data.busy || entry.details.tuning {
                        return;
                    }
                    let Some(info) = entry.details.playlist.as_ref() else {
                        return;
                    };
                    let signal = if index == usize::MAX {
                        info.reset.as_ref()
                    } else {
                        info.controls.get(index).map(|c| &c.signal)
                    };
                    if let Some(signal) = signal {
                        entry.details.tuning = true;
                        l.request(account::Request::Tune(
                            n,
                            entry.item.clone(),
                            signal.clone(),
                        ));
                    }
                }
            }
            HideInPlaylist(id) => {
                if let Page::Media(n) = self.page
                    && self.player.catalog.entries[n]
                        .details
                        .playlist
                        .as_ref()
                        .is_some_and(|info| info.personalized)
                    && self.rows.contains(&id)
                {
                    let key = self.hidden_key(n);
                    let uri = self.player.tracks[id].uri.clone();
                    self.player
                        .prefs
                        .settings
                        .hidden_tracks
                        .entry(key)
                        .or_default()
                        .insert(uri);
                    self.selected = None;
                    self.save();
                    self.message(tr::track_hidden());
                }
            }
            RestoreHidden(n) => {
                let key = self.hidden_key(n);
                self.player.prefs.settings.hidden_tracks.remove(&key);
                self.selected = None;
                self.save();
            }
            SaveItem(n) => {
                let saved = self.player.playlist_saved(n);
                let e = &mut self.player.catalog.entries[n];
                let state = if e.item.kind == Kind::Artist {
                    e.details.follow
                } else {
                    saved
                };
                if let Some(on) = state
                    && !e.details.saving
                {
                    if let Some(l) = &self.live {
                        e.details.saving = true;
                        l.request(account::Request::SaveItem(n, e.item.clone(), !on))
                    } else {
                        e.details.follow = Some(!on);
                        self.player.catalog.set_saved(n, !on);
                        self.dirty = true;
                    }
                } else if state.is_none() {
                    self.message(tr::renew_access())
                }
            }
            ShowBioCard => {
                let motion = &mut self.motion[Pane::Main as usize];
                motion.jump_fraction(1.);
                motion.show();
            }
            About(n) => self.go(Page::About(n), cx),
            CyclePhoto(n, next) => {
                let d = &mut self.player.catalog.entries[n].details;
                let len = d.gallery.len();
                if len > 0 {
                    d.photo_index = (d.photo_index + if next { 1 } else { len - 1 }) % len;
                }
                self.popup = popup;
            }
            SkipEpisode(forward) => {
                let position = self
                    .live
                    .as_ref()
                    .and_then(|l| l.status.millis(self.player.playing))
                    .unwrap_or(u64::from(self.player.position) * 1000);
                self.lyric_motion.resume();
                self.seek_ms(if forward {
                    position.saturating_add(15_000)
                } else {
                    position.saturating_sub(15_000)
                });
            }
            Latest(n, action) => self.latest_episode(n, action),
            Episode(id, action) => self.episode_action(id, action, cx),
            EpisodeFilter(filter) => {
                self.podcast.filter = filter;
                self.invalidate();
            }
            OldestFirst(oldest) => {
                self.podcast.oldest_first = oldest;
                self.invalidate();
            }
            SleepTimer(minutes) => {
                self.sleep_timer = minutes.map(|m| {
                    (
                        self.player.current,
                        (m > 0).then(|| {
                            std::time::Instant::now() + Duration::from_secs(u64::from(m) * 60)
                        }),
                    )
                });
            }
            SeekMs(ms) => {
                self.lyric_motion.resume();
                self.seek_ms(ms)
            }
            Go(page) => self.go(page, cx),
            Reveal(page, index) => {
                self.go(page, cx);
                self.selected = Some(index);
                self.reveal_selection = true;
            }
            History(f) => self.travel(f, cx),
            ToggleColumnNavigation => {
                self.player.prefs.settings.column_navigation ^= true;
                self.navigation = Default::default();
                self.save();
            }
            Preview(item) => self.select_preview(item),
            PreviousTrack(index, id) => self.previous_track(index, id, cx),
            Fold => {
                self.player.prefs.settings.folded ^= true;
                self.save()
            }
            Dense => {
                self.player.prefs.settings.dense ^= true;
                self.save()
            }
            ScrollMode => {
                self.player.prefs.settings.instant_scroll ^= true;
                self.save()
            }
            ToggleRemaining => {
                self.player.prefs.settings.remaining_time ^= true;
                self.save();
            }
            ToggleNowPlaying => {
                self.now_collapsed = false;
                self.player.prefs.settings.disable_now_playing ^= true;
                if let Some(l) = &mut self.live {
                    l.side_lyrics = false;
                }
                self.save()
            }
            ToggleCanvas => {
                self.player.prefs.settings.disable_canvas ^= true;
                self.save()
            }
            LyricSource => {
                self.player.prefs.settings.disable_lrclib ^= true;
                if let Some(l) = &mut self.live {
                    l.reset_lyrics();
                }
                self.save()
            }
            FollowLyrics => {
                self.player.prefs.settings.manual_lyrics ^= true;
                self.save()
            }
            Like(i) => {
                self.player.like(i);
                self.save()
            }
            Toggle => self.player.playing ^= true,
            Start | Choose(_) | PlayFrom(..) => {
                let (page, ids, index) = match cmd {
                    PlayFrom(page, index) => (
                        page,
                        self.player.ids(page, "", model::Sort::Custom, false),
                        index,
                    ),
                    Choose(index) => (self.page, self.visible(cx), Some(index)),
                    _ => (self.page, self.visible(cx), None),
                };
                if index.is_none()
                    && self.player.source == page
                    && ids.contains(&self.player.current)
                {
                    self.player.playing ^= true
                } else if let Some(&id) = ids
                    .iter()
                    .skip(index.unwrap_or_default())
                    .find(|&&id| !self.player.tracks[id].unavailable())
                {
                    self.player.start(page, ids, id)
                } else {
                    self.message(tr::no_tracks())
                }
            }
            Next => self.player.advance(false),
            Prev => self.player.back(),
            ListShuffle | Shuffle => self.player.toggle_shuffle(),
            Repeat => {
                use model::Repeat::*;
                self.player.repeat = match self.player.repeat {
                    Off => All,
                    All => One,
                    One => Off,
                };
                self.message(match self.player.repeat {
                    Off => tr::repeat_off(),
                    All => tr::repeat_all(),
                    One => tr::repeat_one(),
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
                self.queue_history = false;
                self.motion[Pane::Queue as usize].reset();
                self.queue_selection = None;
                self.large = false;
                if let Some(l) = &mut self.live {
                    l.full_lyrics = false
                }
                self.queue ^= true
            }
            Large | Fullscreen => {
                if let Some(l) = &mut self.live {
                    l.full_lyrics = false;
                }
                self.queue = false;
                if matches!(cmd, Fullscreen) {
                    if let Some(was_large) = self.large_before_fullscreen.take() {
                        self.large = was_large;
                        if w.is_fullscreen() {
                            w.toggle_fullscreen();
                        }
                    } else if w.is_fullscreen() {
                        w.toggle_fullscreen();
                    } else {
                        self.large_before_fullscreen = Some(self.large);
                        self.large = true;
                        w.toggle_fullscreen();
                    }
                } else {
                    self.large ^= true;
                }
            }
            QueueAdd(i) => {
                self.player.manual.push_back(i);
                self.message(tr::queued())
            }
            AppendList => {
                let mut ids = self.visible(cx);
                ids.retain(|&id| !self.player.tracks[id].unavailable());
                self.player.manual.extend(ids);
                self.message(tr::queued())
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
                    Device::Offline => tr::disconnected(),
                    Device::Soloist => tr::connected_soloist(),
                    Device::Phone => tr::connected_phone(),
                })
            }
            Filter => {
                self.filter_open ^= true;
                if self.filter_open {
                    self.filter.focus_handle(cx).focus(w)
                } else if !self.filter.read(cx).content.is_empty() {
                    self.filter.update(cx, |f, _| f.reset());
                    self.invalidate();
                }
            }
            ToggleColumn(column) => {
                let settings = &mut self.player.prefs.settings;
                let visible = if column == mix::Column::AddedBy {
                    settings.hide_contributors ^= true;
                    !settings.hide_contributors
                } else {
                    settings.columns.toggle(column);
                    settings.columns.0.contains(&column)
                };
                if !visible && column.sort() == Some(self.sort) {
                    self.sort = model::Sort::Custom;
                    self.desc = false;
                    self.selected = None;
                }
                self.popup = Some(Popup::Columns);
                self.save();
            }
            Sort(mut k) => {
                if k == self.sort && self.desc {
                    k = if k == model::Sort::Title && popup.is_none() && self.customizable() {
                        model::Sort::Artist
                    } else {
                        model::Sort::Custom
                    };
                }
                self.desc = k != model::Sort::Custom && k == self.sort;
                if self.page == Page::Home {
                    self.dirty = true;
                    self.selected = None;
                } else {
                    self.invalidate();
                }
                self.sort = k
            }
            Open(menu) => {
                self.motion[Pane::Menu as usize].reset();
                self.popup = Some(menu);
                let title = match menu {
                    Popup::Saved(_) => {
                        self.playlist_menu.reset(cx);
                        self.playlist_menu.field.focus_handle(cx).focus(w);
                        return;
                    }
                    Popup::Eq(equalizer::Dialog::Save) => {
                        self.eq_input.update(cx, |field, _| field.reset());
                        self.eq_input.focus_handle(cx).focus(w);
                        return;
                    }
                    Popup::Languages => {
                        self.languages.open(w, cx);
                        return;
                    }
                    Popup::Dj(page) => {
                        if let Some(l) = &mut self.live {
                            l.load_dj_menu(&self.player, page);
                            if matches!(l.requests.state, dj::State::Sent) {
                                l.requests.state = dj::State::Idle;
                            }
                        }
                        self.dj_input.focus_handle(cx).focus(w);
                        return;
                    }
                    Popup::Edit(i) => i
                        .map(|i| self.player.prefs.playlists[i].title.clone())
                        .unwrap_or_default(),
                    Popup::New(AddSource::Playlist(page)) => tr::copy_of(self.page_title(page)),
                    Popup::New(AddSource::Track(id)) => self.player.tracks[id].title.clone(),
                    _ => return,
                };
                self.editor.update(cx, |f, cx| f.set(&title, cx));
                self.editor.focus_handle(cx).focus(w)
            }
            Close | CloseDevices => {}
            Submit => {
                let (index, source) = match popup {
                    Some(Popup::Edit(index)) => (index, None),
                    Some(Popup::New(source)) => (None, Some(source)),
                    _ => return,
                };
                let title: String = self
                    .editor
                    .read(cx)
                    .content
                    .trim()
                    .chars()
                    .take(if self.live.is_some() { 100 } else { 48 })
                    .collect();
                if title.is_empty() {
                    self.popup = popup;
                    self.editor.focus_handle(cx).focus(w);
                    return;
                }
                if let Some(l) = &mut self.live {
                    if let Some(source) = source {
                        let message = l.add_items(&self.player, source, account::AddTo::New(title));
                        self.message(message);
                    } else {
                        l.request(account::Request::Edit(
                            index.map(|i| l.list_id(&self.player, i)),
                            title,
                        ));
                    }
                    return;
                }
                let tracks = source
                    .map(|s| s.demo_tracks(&self.player))
                    .unwrap_or_default();
                let lists = &mut self.player.prefs.playlists;
                if let Some(i) = index {
                    lists[i].title = title
                } else {
                    let i = lists.len();
                    lists.push(Playlist {
                        credits: Default::default(),
                        uri: String::new(),
                        image: String::new(),
                        owner: String::new(),
                        owner_id: String::new(),
                        collaborative: false,
                        public: None,
                        saves: None,
                        description: String::new(),
                        title,
                        art: 8,
                        tracks,
                    });
                    self.go(Page::List(i), cx)
                }
                self.save()
            }
            AddTo(source, index) => {
                if !source.accepts(
                    &self.player,
                    index,
                    self.live.as_ref().map(|l| l.user_id.as_str()),
                ) {
                    return;
                }
                if let AddSource::Track(id) = source
                    && self.player.prefs.playlists[index].tracks.contains(&id)
                {
                    self.message(tr::already_added());
                    return;
                }
                if let Some(l) = &mut self.live {
                    let list = l.list_id(&self.player, index);
                    if let AddSource::Track(id) = source {
                        l.request(account::Request::Change(
                            list,
                            self.player.tracks[id].uri.clone(),
                            true,
                        ));
                        return;
                    }
                    let target = account::AddTo::Existing(list);
                    let message = l.add_items(&self.player, source, target);
                    self.message(message);
                    return;
                }
                let tracks = source.demo_tracks(&self.player);
                let ids = &mut self.player.prefs.playlists[index].tracks;
                if tracks.is_empty() {
                    self.message(tr::empty_playlist())
                } else {
                    ids.extend(tracks);
                    self.save();
                    self.message(tr::added())
                }
            }
            Remove(id) => {
                if let Page::List(i) = self.page {
                    self.player.prefs.playlists[i].remove(id);
                    self.save()
                }
            }
        }
    }
}
fn window_options(cx: &App, initial: Size<Pixels>) -> WindowOptions {
    let bounds = Bounds::centered(None, initial, cx);
    WindowOptions {
        app_id: Some("spotvoreny".into()),
        titlebar: Some(TitlebarOptions {
            title: Some("Spotvoreny".into()),
            ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(display::MIN_SIZE),
        ..Default::default()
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
        .run(display::launch(|cx, initial| {
            cx.text_system()
                .add_fonts(vec![
                    Cow::Borrowed(include_bytes!("../assets/Inter-400Regular.ttf")),
                    Cow::Borrowed(include_bytes!("../assets/Inter-700Bold.ttf")),
                ])
                .expect("packaged Inter fonts");
            input::bind(cx);
            let demo = std::env::args().any(|arg| arg == "--demo");
            let settings = if demo {
                Settings::default()
            } else {
                Settings::read().unwrap_or_default()
            };
            tr::set(settings.language);
            let mut player = if demo {
                Player::demo()
            } else {
                Player::empty()
            };
            if demo && let Some(prefs) = Preferences::read(player.tracks.len()) {
                tr::set(prefs.settings.language);
                player.catalog.localize_demo(&player.tracks);
                player.prefs = prefs;
                player.order_from_preferences();
            }
            if !demo {
                player.prefs.settings = settings;
            }
            cx.open_window(window_options(cx, initial), |window, cx| {
                let mut audio = None;
                let spot = cx.new(|cx| {
                    display::follow(window, cx);
                    let mut s = Spot::new(window, cx, player);
                    if !demo {
                        audio = Some(s.connect_live(cx));
                    }
                    s.intro = Some(ui::Intro::default());
                    Spot::timer(cx);
                    s
                });
                mpris::start(&spot, cx);
                cx.new(|_| ui::PlayerWindow::new(spot, audio))
            })
            .expect("open Spotvoreny window");
            // GPUI's Linux backends stop when the last window drops. Calling
            // quit synchronously from WM_DELETE_WINDOW re-borrows the X11 client.
            cx.activate(true)
        }))
}

#[cfg(test)]
mod tests {
    use super::{Device, Page, Player, Spot, assets, input};
    use gpui::{AssetSource, Modifiers, TestAppContext, VisualTestContext, px, size};
    #[test]
    fn embedded_assets() {
        let assets = assets::Assets::new();
        let demo = Player::demo();
        for path in [
            "Spotvoreny-Mark.svg",
            "Spotvoreny-Mark-White.svg",
            "drive.webp",
            "heart",
            "eq",
            "devices",
            "dj-jump",
            "verified",
            "liked",
        ] {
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
    fn skipping_intro_does_not_control_playback(cx: &mut TestAppContext) {
        use super::ui::Intro;
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(760.), px(490.)));
        let player = |cx: &mut VisualTestContext| {
            spot.read_with(cx, |s, _| (s.player.playing, s.player.current, s.page))
        };
        let initial = player(cx);
        for key in ["escape", "space", "click"] {
            spot.update(cx, |s, cx| {
                s.intro = Some(Intro::default());
                cx.notify();
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("intro").is_some());
            if key == "click" {
                click(cx, "intro");
            } else {
                cx.simulate_keystrokes(key);
                cx.run_until_parked();
            }
            assert!(cx.debug_bounds("intro").is_none());
            assert_eq!(player(cx), initial);
        }
    }

    #[gpui::test]
    fn context_at_pointer_and_footer_targets(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        let initial = spot.read_with(cx, |s, _| s.player.current);
        let right = |cx: &mut VisualTestContext, position| {
            cx.simulate_event(gpui::MouseDownEvent {
                button: gpui::MouseButton::Right,
                position,
                ..Default::default()
            });
            cx.simulate_event(gpui::MouseUpEvent {
                button: gpui::MouseButton::Right,
                position,
                ..Default::default()
            });
            cx.run_until_parked();
            cx.debug_bounds("menu").unwrap()
        };
        let row = cx.debug_bounds("track-2").unwrap();
        let pos = gpui::point(row.left() + px(90.), row.center().y);
        let menu = right(cx, pos);
        assert_eq!(menu.left(), pos.x + px(2.));
        assert!(menu.size.width <= px(240.) && menu.bottom() <= px(854.));
        click(cx, "option-0");
        click(cx, "menu-back");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        spot.update(cx, |s, cx| {
            s.player.prefs.settings.disable_now_playing = true;
            cx.notify();
        });
        cx.run_until_parked();
        let row = cx.debug_bounds("track-2").unwrap();
        let pos = gpui::point(row.right() - px(50.), px(714.));
        let menu = right(cx, pos);
        assert!(menu.right() <= pos.x && menu.bottom() <= pos.y);
        click(cx, "option-4");
        let page_kind = |cx: &mut VisualTestContext| {
            spot.read_with(cx, |s, _| {
                let Page::Media(i) = s.page else { panic!() };
                assert_eq!(s.player.current, initial);
                s.player.catalog.entries[i].item.kind
            })
        };
        assert_eq!(page_kind(cx), super::Kind::Radio);
        spot.update(cx, |s, cx| {
            s.player.prefs.settings.disable_now_playing = false;
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "now-cover");
        assert!(spot.read_with(cx, |s, _| s.now_track.is_some()));
        click(cx, "now-album");
        assert_eq!(page_kind(cx), super::Kind::Album);
        click(cx, "now-artists");
        assert_eq!(page_kind(cx), super::Kind::Artist);
    }
    #[gpui::test]
    fn hovering_a_link_underlines_the_corresponding_text(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        for name in ["row-album-0", "artist-0", "now-album", "now-artists"] {
            let target = cx.debug_bounds(name).unwrap();
            cx.simulate_mouse_move(target.center(), None, Modifiers::default());
            cx.run_until_parked();
            let text = cx
                .debug_bounds("underlined-text")
                .expect("hovered text run");
            assert!(
                text.contains(&target.center()),
                "{name}: {target:?} != {text:?}"
            );
            assert_eq!(cx.debug_bounds(name).unwrap(), target);
        }
    }

    #[gpui::test]
    fn playlist_overflow_reveals_full_text_and_preserves_artist_links(cx: &mut TestAppContext) {
        let title = "Lost in our yesterday 👩🏽‍🎤 Extended Version of the original project for the December anniversary";
        let guest = "Другий виконавець з дуже довгим сценічним ім’ям та оркестром";
        let artists = "A, B, Другий виконавець з дуже довгим сценічним ім’ям та оркестром, C";
        let album = "A very long album name with a subtitle and an extended edition";
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.current = 1;
            let t = &mut p.tracks[0];
            t.title = title.into();
            t.album = album.into();
            t.artist = artists.into();
            t.artists = vec![
                ("a".into(), "A, B".into()),
                ("b".into(), guest.into()),
                ("c".into(), "C".into()),
            ];
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        for (name, full) in [
            ("song-title-0", title),
            ("artist-0-1", artists),
            ("row-album-0", album),
        ] {
            let target = cx.debug_bounds(name).unwrap();
            cx.simulate_mouse_move(target.center(), None, Modifiers::default());
            cx.run_until_parked();
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(750));
            cx.run_until_parked();
            let tooltip = cx
                .debug_bounds(full)
                .unwrap_or_else(|| panic!("missing tooltip for {name}"));
            assert!(tooltip.bottom() <= target.top() && tooltip.size.width <= px(400.));
        }
        for dense in [false, true] {
            spot.update(cx, |s, cx| {
                s.player.prefs.settings.dense = dense;
                cx.notify();
            });
            cx.run_until_parked();
            let album = cx.debug_bounds("row-album-0").unwrap();
            let title = cx.debug_bounds("song-title-0").unwrap();
            let artists = cx.debug_bounds("song-artists-0").unwrap();
            assert!(title.right() < album.left() && artists.right() < album.left());
            assert!(cx.debug_bounds("artist-0").is_some());
            assert!(cx.debug_bounds("artist-0-2").is_none());
            if dense {
                assert!(title.right() < artists.left())
            }
        }
    }

    #[gpui::test]
    fn narrow_playlist_keeps_the_summary_and_exposes_the_save_count(cx: &mut TestAppContext) {
        let saves = 123_456_789;
        let (_, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.prefs.playlists[0].saves = Some(saves);
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(760.), px(490.)));
        cx.run_until_parked();
        let author = cx.debug_bounds("playlist-author").unwrap();
        let facts = cx.debug_bounds("playlist-facts").unwrap();
        assert!(author.right() < facts.left() && facts.right() <= px(506.));
        let full = "123\u{202f}456\u{202f}789 збережень • 24 треки, 1 год 52 хв";
        cx.simulate_mouse_move(facts.center(), None, Modifiers::default());
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(750));
        cx.run_until_parked();
        assert!(cx.debug_bounds(full).is_some());
        cx.simulate_resize(size(px(1780.), px(900.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("playlist-facts").unwrap().size.width > facts.size.width);
    }

    #[gpui::test]
    fn playlist_and_liked_songs_pin_the_title_and_playback_control(cx: &mut TestAppContext) {
        use gpui::{ScrollDelta, ScrollWheelEvent, point};
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.prefs.playlists[0].tracks = (0..60).map(|i| i % 20).collect();
            p.prefs.playlists[0].title = "Very long playlist name ".repeat(20);
            p.prefs.liked = (0..20).collect();
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("playlist-pinned").is_none());
        for page in [Page::List(0), Page::Liked] {
            if page == Page::Liked {
                spot.update(cx, |s, cx| {
                    s.go(page, cx);
                    cx.notify();
                });
                cx.run_until_parked();
            }
            let pos = cx.debug_bounds("column-cell-Title").unwrap().center();
            cx.simulate_event(ScrollWheelEvent {
                delta: ScrollDelta::Pixels(point(px(0.), px(-480.))),
                position: pos,
                ..Default::default()
            });
            cx.run_until_parked();
            let bar = cx.debug_bounds("playlist-pinned").unwrap();
            let title = cx.debug_bounds("pinned-title").unwrap();
            assert!(
                title.left() >= cx.debug_bounds("pinned-play").unwrap().right()
                    && title.right() <= bar.right()
            );
            assert!(cx.debug_bounds("column-cell-Title").unwrap().top() >= bar.bottom());
            click(cx, "pinned-play");
            spot.read_with(cx, |s, _| {
                assert_eq!(s.player.source, page);
                assert_eq!(s.player.playing, page == Page::Liked);
            });
            let y = spot.read_with(cx, |s, _| s.motion[0].y);
            cx.simulate_event(ScrollWheelEvent {
                position: bar.center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(65.))),
                ..Default::default()
            });
            cx.run_until_parked();
            assert!(spot.read_with(cx, |s, _| s.motion[0].y < y));
        }
    }

    #[gpui::test]
    fn playlist_numbers_fit_the_play_column_at_four_and_five_digits(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.prefs.playlists[0].tracks = vec![1; 1000];
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        for (len, dense) in [(1000, false), (1000, true), (10000, true)] {
            spot.update(cx, |s, cx| {
                s.player.prefs.playlists[0].tracks.resize(len, 1);
                s.player.prefs.settings.dense = dense;
                s.dirty = true;
                s.selected = Some(len - 1);
                s.reveal_selection = true;
                cx.notify();
            });
            cx.run_until_parked();
            let (label, play) = if len == 1000 {
                ("track-number-999", "row-play-999")
            } else {
                ("track-number-9999", "row-play-9999")
            };
            let number = cx.debug_bounds(label).unwrap();
            let target = cx.debug_bounds(play).unwrap();
            assert!(number.left() >= target.left() && number.right() <= target.right());
            assert!(target.size.width >= px(40.));
        }
    }

    #[gpui::test]
    fn playlist_description_and_album_links(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.prefs.playlists[0].description = "Опис плейліста 🎸\n".repeat(80);
            p.tracks[0].album = "Довга назва ".repeat(20);
            p.tracks[0].title = "Пісня ".repeat(30);
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("playlist-description").unwrap().size.height <= px(20.));
        assert!(cx.debug_bounds("now-album").unwrap().size.width < px(230.));
        click(cx, "playlist-description");
        assert!(cx.debug_bounds("full-description").unwrap().size.height > px(860.));
        assert!(cx.debug_bounds("menu").unwrap().size.height < px(860.));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        click(cx, "row-album-0");
        spot.read_with(cx, |s, _| {
            let Page::Media(i) = s.page else {
                panic!("expected album")
            };
            let album = &s.player.catalog.entries[i].item;
            assert_eq!(album.kind, super::Kind::Album);
            assert_eq!(album.name, s.player.tracks[0].album);
            assert_eq!(s.player.current, 0);
            assert!(s.selected.is_none());
        });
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
        // The middle of a wide row can be an album link. Click the artwork.
        let track = cx.debug_bounds("track-3").unwrap();
        cx.simulate_click(
            gpui::point(track.left() + px(66.), track.center().y),
            Modifiers::default(),
        );
        cx.run_until_parked();
        assert_eq!(
            spot.read_with(cx, |s, _| (s.player.current, s.selected)),
            (1, Some(3))
        );
        click(cx, "row-play-3");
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
    fn explicit_label_stays_with_the_text_in_both_track_views(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.tracks[0].explicit = Some(true);
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(1440.), px(900.)));
        cx.run_until_parked();
        let badge = cx.debug_bounds("explicit-badge").unwrap();
        let artists = cx.debug_bounds("song-artists-0").unwrap();
        assert!(badge.right() < artists.left());
        assert!(artists.top() <= badge.center().y && badge.center().y <= artists.bottom());
        click(cx, "sort");
        click(cx, "view-compact");
        let badge = cx.debug_bounds("explicit-badge").unwrap();
        let title = cx.debug_bounds("song-title-0").unwrap();
        assert!(badge.right() < title.left());
        assert!(title.top() <= badge.center().y && badge.center().y <= title.bottom());
        assert!(
            cx.debug_bounds("track-0")
                .unwrap()
                .contains(&badge.center())
        );
    }

    #[gpui::test]
    fn sort_menu_keeps_order_and_row_density_independent(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1440.), px(900.)));
        cx.run_until_parked();
        let current = spot.read_with(cx, |s, _| s.player.current);
        click(cx, "sort");
        let menu = cx.debug_bounds("menu").unwrap();
        assert!(menu.top() >= cx.debug_bounds("sort").unwrap().bottom());
        assert!(menu.contains(&cx.debug_bounds("view-list").unwrap().center()));
        click(cx, "sort-by-Title");
        click(cx, "sort");
        click(cx, "view-compact");
        spot.read_with(cx, |s, _| {
            assert_eq!(s.sort, super::Sort::Title);
            assert!(s.player.prefs.settings.dense);
            assert_eq!(s.player.current, current);
        });
        cx.simulate_resize(size(px(760.), px(490.)));
        cx.run_until_parked();
        click(cx, "sort");
        let menu = cx.debug_bounds("menu").unwrap();
        assert!(menu.top() >= px(0.) && menu.bottom() <= px(490.));
        click(cx, "view-list");
        assert!(!spot.read_with(cx, |s, _| s.player.prefs.settings.dense));
    }

    #[gpui::test]
    fn desktop_panels_and_search_adapt_without_changing_preferences(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1440.), px(900.)));
        cx.run_until_parked();
        let search = cx.debug_bounds("search").unwrap();
        assert_eq!(search.left(), px(511.));
        assert_eq!(search.size, size(px(474.), px(48.)));
        let library = cx.debug_bounds("playlists").unwrap();
        let hero = cx.debug_bounds("now-hero").unwrap();
        assert_eq!(library.size.width, px(375.));
        assert_eq!(hero.size.width, library.size.width);
        cx.simulate_mouse_move(hero.center(), None, Modifiers::default());
        cx.run_until_parked();
        click(cx, "collapse-now");
        spot.read_with(cx, |s, _| {
            assert!(s.now_collapsed && s.now_track.is_none());
            assert!(!s.player.prefs.settings.disable_now_playing);
        });
        click(cx, "toggle-now");
        assert!(spot.read_with(cx, |s, _| !s.now_collapsed && s.now_track.is_some()));
        cx.simulate_resize(size(px(820.), px(600.)));
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("playlists").unwrap().size.width, px(72.));
        assert_eq!(cx.debug_bounds("search").unwrap().size.width, px(48.));
        click(cx, "search");
        assert!(cx.debug_bounds("search").unwrap().size.width >= px(400.));
        cx.simulate_keystrokes("escape");
        cx.simulate_resize(size(px(1440.), px(900.)));
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("playlists").unwrap(), library);
        assert_eq!(cx.debug_bounds("search").unwrap(), search);
        assert!(!spot.read_with(cx, |s, _| s.player.prefs.settings.folded));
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
    fn search_hover_preserves_scrolled_playlist(cx: &mut TestAppContext) {
        cx.update(input::bind);
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        spot.update(cx, |s, cx| {
            s.selected = Some(3);
            s.motion[0].jump(110.);
            cx.notify();
        });
        cx.run_until_parked();
        for name in ["search", "playlist-filter", "search", "playlist-input"] {
            if name == "playlist-input" {
                click(cx, "playlist-filter")
            }
            let center = cx.debug_bounds(name).unwrap().center();
            cx.simulate_mouse_move(center, None, Modifiers::default());
            // Include view-only notifications, as emitted during cursor and hover changes.
            spot.update(cx, |s, cx| {
                s.search.update(cx, |_, cx| cx.notify());
                s.filter.update(cx, |_, cx| cx.notify());
            });
            cx.run_until_parked();
            spot.read_with(cx, |s, _| {
                assert_eq!(s.page, Page::List(0));
                assert_eq!(s.motion[0].y, 110.);
                assert_eq!(s.selected, Some(3));
            });
        }
        cx.simulate_input("Kavinsky");
        cx.run_until_parked();
        spot.read_with(cx, |s, _| {
            assert_eq!(s.motion[0].y, 0.);
            assert_eq!(s.rows, vec![0, 6, 16]);
        });
    }

    #[gpui::test]
    fn artist_search_places_a_compact_playlist_strip_above_songs(cx: &mut TestAppContext) {
        use super::{Item, Kind, search::Tab};
        cx.update(input::bind);
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            for i in 0..8 {
                p.catalog.add(Item {
                    kind: Kind::Playlist,
                    uri: format!("spotify:playlist:{i:022}"),
                    name: format!("Kavinsky mix {i}"),
                    subtitle: "Demo".into(),
                    image: String::new(),
                    art: i,
                });
            }
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(1440.), px(900.)));
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("Kavinsky");
        cx.run_until_parked();
        let first = cx.debug_bounds("card-12-0").unwrap();
        let track = cx.debug_bounds("preview-Tracks-0").unwrap();
        assert!(first.top() > cx.debug_bounds("best-match").unwrap().bottom());
        assert!(first.size.width <= px(140.) && first.bottom() <= track.top());
        assert!(cx.debug_bounds("shelf-right-12").is_some());
        click(cx, "see-all-Playlists");
        assert_eq!(spot.read_with(cx, |s, _| s.find.tab), Tab::Playlists);
        assert!(cx.debug_bounds("card-12-0").unwrap().size.width > first.size.width);
    }

    #[gpui::test]
    fn search_categories_and_history(cx: &mut TestAppContext) {
        use super::{Kind, search::Tab};
        cx.update(input::bind);
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("Kavinsky");
        cx.run_until_parked();
        assert!(cx.debug_bounds("best-match").is_some());
        click(cx, "search-Tracks");
        assert!(cx.debug_bounds("track-6").is_some());
        click(cx, "search-Albums");
        click(cx, "card-11-0");
        spot.read_with(cx, |s, _| {
            let Page::Media(n) = s.page else {
                panic!("album should open")
            };
            assert_eq!(s.player.catalog.entries[n].item.kind, Kind::Album);
        });
        spot.update(cx, |s, cx| {
            s.travel(false, cx);
            cx.notify()
        });
        cx.run_until_parked();
        spot.read_with(cx, |s, cx| {
            assert_eq!(s.page, Page::Search);
            assert_eq!(s.find.tab, Tab::Albums);
            assert_eq!(s.search.read(cx).content.as_ref(), "Kavinsky");
        });
        click(cx, "search-All");
        cx.simulate_resize(size(px(790.), px(630.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("best-match").is_some());
        click(cx, "clear-search");
        spot.read_with(cx, |s, _| {
            assert!(matches!(s.find.recent.as_slice(), [crate::search::Recent::Media(item)] if item.kind == Kind::Album));
            assert!(s.find.term.is_empty());
            assert!(s.rows.is_empty());
        });
    }

    #[gpui::test]
    fn show_all_searches_reaches_the_last_saved_entry(cx: &mut TestAppContext) {
        use crate::search::{HISTORY_LIMIT, Recent};
        cx.update(input::bind);
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut s = Spot::new(w, cx, Player::demo());
            s.find.recent = (0..HISTORY_LIMIT)
                .map(|i| Recent::Query(format!("Search {i}")))
                .collect();
            s.player.recent.clear();
            s
        });
        cx.simulate_resize(size(px(1040.), px(760.)));
        cx.simulate_keystrokes("ctrl-k");
        cx.run_until_parked();
        click(cx, "show-searches");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::Search);
        assert!(cx.debug_bounds("recent-search-29").is_none());
        cx.simulate_keystrokes("end");
        cx.run_until_parked();
        assert!(cx.debug_bounds("recent-search-29").is_some());
    }

    #[gpui::test]
    fn recent_searches_open_in_place_and_clear_only_after_confirmation(cx: &mut TestAppContext) {
        use crate::search::Recent;
        cx.update(input::bind);
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(760.), px(490.)));
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("Kavinsky");
        cx.run_until_parked();
        assert!(spot.read_with(cx, |s, _| s.find.recent.is_empty()));
        cx.simulate_keystrokes("enter");
        click(cx, "search-Albums");
        click(cx, "card-11-0");
        let album = spot.read_with(cx, |s, _| {
            assert!(matches!(
                s.find.recent.as_slice(),
                [Recent::Media(_), Recent::Query(_)]
            ));
            s.page
        });
        cx.simulate_keystrokes("ctrl-k");
        cx.run_until_parked();
        assert_eq!(spot.read_with(cx, |s, _| s.page), album);
        assert!(cx.debug_bounds("search-history").unwrap().bottom() <= px(490.));
        cx.simulate_keystrokes("down");
        assert_eq!(spot.read_with(cx, |s, _| s.find.highlight), Some(0));
        cx.simulate_keystrokes("down");
        assert_eq!(spot.read_with(cx, |s, _| s.find.highlight), Some(1));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        spot.read_with(cx, |s, cx| {
            assert_eq!(s.page, Page::Search);
            assert_eq!(s.search.read(cx).content.as_ref(), "Kavinsky");
            assert!(matches!(
                s.find.recent.as_slice(),
                [Recent::Query(_), Recent::Media(_)]
            ));
        });
        click(cx, "clear-search");
        click(cx, "recent-search-1");
        assert_eq!(spot.read_with(cx, |s, _| s.page), album);
        cx.simulate_keystrokes("ctrl-k");
        cx.run_until_parked();
        click(cx, "forget-search-0");
        spot.read_with(cx, |s, _| {
            assert_eq!(s.page, album);
            assert!(matches!(s.find.recent.as_slice(), [Recent::Query(_)]));
        });
        click(cx, "show-searches");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::Search);
        click(cx, "clear-searches");
        click(cx, "cancel-clear");
        assert_eq!(spot.read_with(cx, |s, _| s.find.recent.len()), 1);
        click(cx, "clear-searches");
        click(cx, "confirm-clear");
        assert!(spot.read_with(cx, |s, _| s.find.recent.is_empty()));
    }

    #[gpui::test]
    fn compilation_credit_is_text_and_real_artist_links_keep_their_indices(
        cx: &mut TestAppContext,
    ) {
        use crate::{Command, Destination, Item, Kind, release::Release, ui::Preview};
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.tracks[0].artist = "Various Artists".into();
            p.tracks[0].artists.clear();
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        let (album, artist) = spot.update(cx, |s, cx| {
            let a = s.player.catalog.add(Item {
                kind: Kind::Artist,
                uri: "spotify:artist:0LyfQWJT6nXafLPZqxe9Of".into(),
                name: "Різні виконавці".into(),
                image: "cover".into(),
                subtitle: String::new(),
                art: 0,
            });
            let n = s.player.catalog.sections[2].1.ids[0];
            let release = Release {
                artists: vec![
                    ("0LyfQWJT6nXafLPZqxe9Of".into(), "Різні виконавці".into()),
                    ("1111111111111111111111".into(), "Artist".into()),
                ],
                ..Default::default()
            };
            s.player.catalog.entries[n].details.release = Some(Box::new(release));
            s.go(Page::Media(n), cx);
            cx.notify();
            (n, a)
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("album-artist-0").is_none());
        assert!(cx.debug_bounds("song-artists-0").is_some());
        assert!(cx.debug_bounds("artist-0").is_none());
        cx.update(|w, cx| {
            spot.update(cx, |s, cx| {
                let history = s.back.clone();
                s.dispatch(Command::AlbumArtist(album, 0), w, cx);
                s.visit(0, Destination::Artist(0), true, cx);
                s.go(Page::Media(artist), cx);
                s.go(Page::About(artist), cx);
                s.select_preview(Some(Preview::Page(Page::Media(artist))));
                assert_eq!(s.navigation.preview, None);
                assert_eq!(s.page, Page::Media(album));
                assert_eq!(s.back, history);
            })
        });
        click(cx, "album-artist-1");
        spot.read_with(cx, |s, _| {
            let Page::Media(n) = s.page else { panic!() };
            assert_eq!(s.player.catalog.entries[n].item.name, "Artist");
        });
    }

    #[gpui::test]
    fn album_title_fits_with_and_without_now_playing(cx: &mut TestAppContext) {
        use crate::{
            Item, Kind,
            release::{Format, Release},
        };
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut s = Spot::new(w, cx, Player::demo());
            let n = s.player.catalog.add(Item {
                name: "HEARTBURN".into(),
                kind: Kind::Album,
                uri: "spotify:album:example".into(),
                subtitle: String::new(),
                image: String::new(),
                art: 0,
            });
            s.player.catalog.entries[n].details.release = Some(Box::new(Release {
                format: Format::Single,
                date: "2026-12-18".into(),
                total: 1,
                artists: vec![
                    ("".into(), "Jasiah".into()),
                    ("".into(), "Suave Lee".into()),
                ],
                ..Default::default()
            }));
            s.page = Page::Media(n);
            s
        });
        let mut heights = Vec::new();
        for (width, height, panel, long) in [
            (1360., 860., false, false),
            (1360., 860., true, false),
            (1360., 860., true, true),
            (1150., 490., true, true),
            (760., 490., false, false),
            (760., 490., true, true),
        ] {
            cx.simulate_resize(size(px(width), px(height)));
            spot.update(cx, |s, cx| {
                let Page::Media(n) = s.page else { panic!() };
                s.player.catalog.entries[n].item.name = if long {
                    "Дуже довга назва 🎧\n".repeat(12)
                } else {
                    "HEARTBURN".into()
                };
                s.player.prefs.settings.disable_now_playing = !panel;
                cx.notify();
            });
            cx.run_until_parked();
            let header = cx.debug_bounds("media-header").unwrap();
            let label = cx.debug_bounds("media-kind").unwrap();
            let title = cx.debug_bounds("page-heading").unwrap();
            let facts = cx.debug_bounds("album-facts").unwrap();
            assert!(label.top() >= header.top() && label.bottom() <= title.top());
            assert!(title.right() <= header.right() && title.bottom() < facts.top());
            assert!(facts.bottom() <= header.bottom());
            assert!(facts.size.width >= px(80.) && facts.right() <= header.right());
            heights.push(title.size.height);
        }
        assert!(
            heights[0] > heights[1] && heights[1] > heights[2],
            "{heights:?}"
        );
        assert_eq!(heights[2], px(28.));
    }

    #[gpui::test]
    fn seek_bounds_do_not_depend_on_time_digits(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        for width in [760., 1360.] {
            cx.simulate_resize(size(px(width), px(720.)));
            cx.run_until_parked();
            let original = cx.debug_bounds("seek").unwrap();
            click(cx, "duration");
            assert!(spot.read_with(cx, |s, _| s.player.prefs.settings.remaining_time));
            assert_eq!(cx.debug_bounds("seek").unwrap(), original);
            click(cx, "duration");
            assert!(!spot.read_with(cx, |s, _| s.player.prefs.settings.remaining_time));
            for second in [9, 10, 11, 59, 60, 599, 600, 5999, 6000] {
                spot.update(cx, |s, cx| {
                    s.player.position = second;
                    s.player.tracks[s.player.current].seconds = second + 10;
                    cx.notify()
                });
                cx.run_until_parked();
                assert_eq!(cx.debug_bounds("seek").unwrap(), original, "{second}");
            }
        }
    }

    #[gpui::test]
    fn only_artist_card_opens_full_multiline_biography(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        click(cx, "now-artists");
        let Page::Media(n) = spot.read_with(cx, |s, _| s.page) else {
            panic!()
        };
        let bio = "Музика 🎧 і концерти 👩🏽‍🎤\n\nMore text.\n".repeat(50);
        spot.update(cx, |s, cx| {
            let artist = &mut s.player.catalog.entries[n];
            artist.item.name = "mikeeysmind".into();
            artist.details.banner = "demo-banner".into();
            artist.details.bio.clone_from(&bio);
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "artist-bio");
        for width in [1360., 760.] {
            cx.simulate_resize(size(px(width), px(860.)));
            cx.run_until_parked();
            cx.simulate_keystrokes("end");
            cx.run_until_parked();
            let card = cx.debug_bounds("artist-card").unwrap();
            let preview = cx.debug_bounds("artist-preview").unwrap();
            assert!(cx.debug_bounds("full-bio").is_none());
            assert!(card.size.height > px(200.));
            assert_eq!(preview.size.height, px(66.));
            assert!(preview.top() >= card.top() && preview.bottom() <= card.bottom());
        }
        let before = cx.debug_bounds("artist-card").unwrap();
        click(cx, "artist-preview");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::About(n));
        assert!(cx.debug_bounds("listener-cities").is_none());
        assert!(cx.debug_bounds("full-bio").unwrap().size.height > px(1000.));
        assert!(spot.read_with(cx, |s, _| s.player.catalog.entries[n].details.bio == bio));
        click(cx, "artist-back");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::Media(n));
        assert_eq!(cx.debug_bounds("artist-card").unwrap(), before);
        // Verify the overlay released pointer input at the original position.
        click(cx, "artist-preview");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::About(n));
    }

    #[gpui::test]
    fn gallery_and_mouse_navigation(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        click(cx, "now-artists");
        let Page::Media(n) = spot.read_with(cx, |s, _| s.page) else {
            panic!()
        };
        spot.update(cx, |s, cx| {
            let d = &mut s.player.catalog.entries[n].details;
            d.bio.clear();
            d.gallery = vec!["demo-a".into(), "demo-b".into()];
            d.artist_profile = Some(Box::new(crate::catalog::ArtistProfile {
                listeners: Some(12_000_000),
                followers: Some(20_000),
                cities: vec![crate::catalog::ListenerCity {
                    name: "Kyiv, UA".into(),
                    listeners: 1000,
                }],
                ..Default::default()
            }));
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "artist-bio");
        click(cx, "artist-card");
        assert!(cx.debug_bounds("listener-cities").is_some());
        click(cx, "next-photo");
        click(cx, "artist-photo");
        cx.simulate_keystrokes("right");
        cx.run_until_parked();
        assert_eq!(
            spot.read_with(cx, |s, _| s.player.catalog.entries[n].details.photo_index),
            0
        );
        let nav = |cx: &mut VisualTestContext, dir| {
            cx.simulate_event(gpui::MouseDownEvent {
                button: gpui::MouseButton::Navigate(dir),
                position: gpui::point(px(405.), px(350.)),
                ..Default::default()
            });
            cx.run_until_parked();
        };
        use gpui::NavigationDirection::{Back, Forward};
        nav(cx, Back);
        assert!(spot.read_with(cx, |s, _| s.popup.is_none() && s.page == Page::About(n)));
        nav(cx, Back);
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::Media(n));
        nav(cx, Forward);
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::About(n));
    }

    #[gpui::test]
    fn library_filters_scroll_without_navigating_or_scrolling_the_list(cx: &mut TestAppContext) {
        use gpui::{ScrollDelta, ScrollWheelEvent, point};
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.prefs.settings.disable_now_playing = true;
            p.prefs.settings.instant_scroll = true;
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(760.), px(490.)));
        cx.run_until_parked();
        let initial_page = spot.read_with(cx, |s, _| s.page);
        let strip = cx.debug_bounds("library-filters").unwrap();
        let first = cx.debug_bounds("library-Playlists").unwrap();
        let list = cx.debug_bounds("liked").unwrap();
        assert_eq!(
            first.top(),
            cx.debug_bounds("library-Recent").unwrap().top()
        );
        assert_eq!(first.left(), strip.left());
        let search = cx.debug_bounds("library-search").unwrap();
        assert!(search.top() >= first.bottom() && search.top() < first.bottom() + px(20.));
        assert!(list.top() >= search.bottom() && list.top() < search.bottom() + px(20.));
        let scroll = |cx: &mut VisualTestContext, delta| {
            cx.simulate_event(ScrollWheelEvent {
                position: strip.center(),
                delta,
                ..Default::default()
            });
            cx.run_until_parked();
        };
        click(cx, "filters-next");
        assert!(cx.debug_bounds("library-Playlists").unwrap().left() < first.left());
        click(cx, "filters-prev");
        assert_eq!(cx.debug_bounds("library-Playlists").unwrap(), first);
        scroll(cx, ScrollDelta::Lines(point(0., -1.)));
        assert!(cx.debug_bounds("library-Playlists").unwrap().left() < first.left());
        scroll(cx, ScrollDelta::Pixels(point(px(-800.), px(2.))));
        let recent = cx.debug_bounds("library-Recent").unwrap();
        assert_eq!(recent.right(), strip.right());
        scroll(cx, ScrollDelta::Pixels(point(px(800.), px(0.))));
        assert_eq!(spot.read_with(cx, |s, _| s.page), initial_page);
        assert_eq!(cx.debug_bounds("library-Playlists").unwrap(), first);
        assert_eq!(cx.debug_bounds("liked").unwrap(), list);
        scroll(cx, ScrollDelta::Lines(point(0., -20.)));
        click(cx, "library-Recent");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::Recent);
    }

    #[gpui::test]
    fn library_filters_match_both_views_and_hover_does_not_underline(cx: &mut TestAppContext) {
        use super::{
            LibraryFilter,
            release::{Format, Release},
        };
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.prefs.settings.disable_now_playing = true;
            p.prefs.settings.instant_scroll = true;
            let c = &mut p.catalog;
            let single = c.sections[2].1.ids[1];
            c.entries[single].details.release = Some(Box::new(Release {
                format: Format::Ep,
                ..Default::default()
            }));
            c.saved.ids = vec![c.sections[2].1.ids[0], c.sections[3].1.ids[0], single];
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        for name in ["library", "liked", "liked-tile", "playlist-0"] {
            if name == "liked-tile" {
                click(cx, "expand-library");
                assert!(spot.read_with(cx, |s, _| s.expanded_library()));
                let library = cx.debug_bounds("playlists").unwrap();
                assert_eq!(library.left(), px(8.));
                assert_eq!(library.right(), px(1360. - 8.));
            }
            let item = cx.debug_bounds(name).unwrap();
            cx.simulate_mouse_move(
                gpui::point(item.left() + item.size.width * 0.4, item.bottom() - px(24.)),
                None,
                Modifiers::default(),
            );
            cx.run_until_parked();
            assert!(cx.debug_bounds("underlined-text").is_none(), "{name}");
        }
        for width in [760., 1360.] {
            cx.simulate_resize(size(px(width), px(720.)));
            cx.run_until_parked();
            for name in ["library-Albums", "library-Singles", "library-Artists"] {
                let strip = cx.debug_bounds("library-filters").unwrap();
                for _ in 0..5 {
                    let b = cx.debug_bounds(name).unwrap();
                    if b.left() < strip.left() + px(32.) {
                        click(cx, "filters-prev");
                    } else if b.right() > strip.right() - px(32.) {
                        click(cx, "filters-next");
                    } else {
                        break;
                    }
                }
                let b = cx.debug_bounds(name).unwrap();
                assert!(
                    b.left() >= strip.left() + px(32.) && b.right() <= strip.right() - px(32.),
                    "{name} {b:?} in {strip:?}"
                );
                click(cx, name);
                let n = spot.read_with(cx, |s, _| {
                    assert_eq!(s.filtered_library.len(), 1);
                    let Page::Media(n) = s.filtered_library[0].0 else {
                        panic!()
                    };
                    n
                });
                let (side, tile) = match n {
                    0 => ("pin-0", "tile-pin-0"),
                    1 => ("pin-1", "tile-pin-1"),
                    3 => ("pin-3", "tile-pin-3"),
                    _ => panic!("unexpected demo entry {n}"),
                };
                let card = cx.debug_bounds(tile).unwrap();
                assert!(card.size.height > px(100.));
                assert_eq!(
                    cx.debug_bounds("playlists").unwrap().size.width,
                    px(width - 16.)
                );
                click(cx, "shrink-library");
                assert!(!spot.read_with(cx, |s, _| s.expanded_library()));
                assert_eq!(cx.debug_bounds(side).unwrap().size.height, px(64.));
                assert!(cx.debug_bounds("playlists").unwrap().size.width < px(width * 0.5));
                click(cx, "expand-library");
                assert_eq!(cx.debug_bounds(tile).unwrap(), card);
                click(cx, name);
                spot.read_with(cx, |s, _| {
                    assert_eq!(s.library_filter, LibraryFilter::All);
                    assert_eq!(s.library_order, s.filtered_library);
                });
            }
        }
    }

    #[gpui::test]
    fn playlist_columns_toggle_in_place_and_sort_like_desktop(cx: &mut TestAppContext) {
        use crate::model::Sort;
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.prefs.settings.disable_now_playing = true;
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(1900.), px(900.)));
        cx.run_until_parked();
        let original = spot.read_with(cx, |s, _| s.rows.clone());
        for (header, expected, reverse) in [
            ("column-Title", Sort::Title, false),
            ("column-Title", Sort::Title, true),
            ("column-Title", Sort::Artist, false),
            ("column-Artist", Sort::Artist, true),
            ("column-Artist", Sort::Custom, false),
            ("column-Album", Sort::Album, false),
            ("column-Album", Sort::Album, true),
            ("column-Album", Sort::Custom, false),
        ] {
            click(cx, header);
            spot.read_with(cx, |s, _| {
                assert_eq!((s.sort, s.desc), (expected, reverse));
                if expected == Sort::Custom {
                    assert_eq!(s.rows, original)
                }
            });
        }
        let open = cx.debug_bounds("column-options").unwrap();
        cx.simulate_mouse_move(open.center(), None, Modifiers::default());
        cx.run_until_parked();
        click(cx, "column-options");
        let before = cx.debug_bounds("column-cell-Title").unwrap();
        let anchor = cx.debug_bounds("menu").unwrap();
        for toggle in [
            "toggle-Album",
            "toggle-Added",
            "toggle-Bpm",
            "toggle-Key",
            "toggle-Waveform",
            "toggle-Released",
            "toggle-Duration",
        ] {
            click(cx, toggle);
            assert_eq!(cx.debug_bounds("menu").unwrap(), anchor);
        }
        spot.read_with(cx, |s, _| {
            use crate::mix::Column::*;
            assert_eq!(
                s.player.prefs.settings.columns.0,
                [Bpm, Key, Waveform, Released]
            );
        });
        assert_ne!(
            before.size.width,
            cx.debug_bounds("column-cell-Title").unwrap().size.width
        );
        for shown in [
            "column-Bpm",
            "column-Key",
            "value-Waveform-0",
            "column-Released",
        ] {
            assert!(cx.debug_bounds(shown).is_some(), "{shown}");
        }
        click(cx, "toggle-Album");
        click(cx, "toggle-Added");
        click(cx, "toggle-Duration");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(spot.read_with(cx, |s, _| s.popup.is_none()));
        let mut right = cx.debug_bounds("row-album-0").unwrap().right();
        for element in [
            "value-Added-0",
            "value-Bpm-0",
            "value-Key-0",
            "value-Waveform-0",
            "value-Released-0",
            "track-duration-0",
            "track-menu-0",
        ] {
            let cell = cx.debug_bounds(element).unwrap();
            assert!(cell.left() > right, "{element}");
            right = cell.right();
        }
        cx.simulate_resize(size(px(760.), px(860.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("track-menu-0").unwrap().right() < px(760.));
        spot.read_with(cx, |s, _| {
            let raw = serde_json::to_string(&s.player.prefs.settings).unwrap();
            let saved: crate::model::Settings = serde_json::from_str(&raw).unwrap();
            assert_eq!(saved.columns.0.len(), 7);
            assert_eq!(s.rows, original);
        });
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
        click(cx, "now-cover");
        assert!(spot.read_with(cx, |s, _| s.now_track.is_some()));
        cx.simulate_keystrokes("escape");
        click(cx, "library");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::Library);
        click(cx, "playlist-0");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::List(0));
    }
    fn check_popular_menu_spacing(cx: &mut VisualTestContext) {
        let row = cx.debug_bounds("track-1").unwrap();
        let duration = cx.debug_bounds("track-duration-0").unwrap();
        let menu = cx.debug_bounds("track-menu-0").unwrap();
        assert!(menu.left() >= duration.right() + px(12.));
        assert!(menu.right() <= row.right() - px(8.));
        assert_eq!(menu.center().y, row.center().y);
    }

    #[gpui::test]
    fn popular_expands_in_place_without_shortening_the_queue(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.prefs.settings.disable_now_playing = true;
            let n = p.catalog.sections[3].1.ids[0];
            p.catalog.entries[n].data.ids = (1..=10).collect();
            let mut s = Spot::new(w, cx, p);
            s.page = Page::Media(n);
            s
        });
        cx.simulate_resize(size(px(1600.), px(1300.)));
        cx.run_until_parked();
        for absent in [
            "column-Title",
            "column-Duration",
            "row-album-0",
            "row-play-5",
        ] {
            assert!(cx.debug_bounds(absent).is_none(), "{absent}");
        }
        let first = cx.debug_bounds("row-play-0").unwrap();
        let fifth = cx.debug_bounds("row-play-4").unwrap();
        let more = cx.debug_bounds("popular-toggle").unwrap();
        check_popular_menu_spacing(cx);
        assert!(first.top() - cx.debug_bounds("popular-heading").unwrap().bottom() < px(16.));
        assert_eq!(more.top(), fifth.bottom());
        assert!(cx.debug_bounds("track-plays-4").is_some());
        click(cx, "row-play-4");
        spot.read_with(cx, |s, _| {
            assert_eq!(s.player.current, 5);
            assert_eq!(s.player.upcoming.len(), 5);
        });
        click(cx, "popular-toggle");
        let tenth = cx.debug_bounds("row-play-9").unwrap();
        assert_eq!(
            cx.debug_bounds("popular-toggle").unwrap().top(),
            tenth.bottom()
        );
        assert_eq!(cx.debug_bounds("row-play-0").unwrap(), first);
        click(cx, "track-10");
        click(cx, "popular-toggle");
        assert_eq!(cx.debug_bounds("popular-toggle").unwrap(), more);
        spot.read_with(cx, |s, _| {
            assert_eq!(s.player.current, 5);
            assert_eq!(s.player.upcoming.len(), 5);
            assert!(s.selected.is_none());
        });
    }

    #[gpui::test]
    fn short_artist_list_needs_no_expander(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            let n = p.catalog.sections[3].1.ids[0];
            p.catalog.entries[n].data.ids = (1..=5).collect();
            p.prefs.settings.dense = true;
            let mut s = Spot::new(w, cx, p);
            s.page = Page::Media(n);
            s
        });
        cx.simulate_resize(size(px(760.), px(960.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("row-play-4").is_some());
        assert!(cx.debug_bounds("popular-toggle").is_none());
        assert!(cx.debug_bounds("column-Title").is_none());
        check_popular_menu_spacing(cx);
        click(cx, "track-menu-0");
        assert!(spot.read_with(cx, |s, _| matches!(s.popup, Some(super::Popup::Track(1)))));
    }

    #[gpui::test]
    fn artist_tabs_switch_cards_without_replacing_top_tracks(cx: &mut TestAppContext) {
        use crate::catalog::ArtistTab;
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1360.), px(960.)));
        cx.run_until_parked();
        click(cx, "artist-1");
        let Page::Media(n) = spot.read_with(cx, |s, _| s.page) else {
            panic!()
        };
        let tracks = spot.read_with(cx, |s, _| s.rows.clone());
        assert!(cx.debug_bounds("track-plays-0").is_some());
        spot.update(cx, |s, cx| {
            let c = &mut s.player.catalog;
            let album = c.sections[2].1.ids[0];
            let playlist = c.sections[0].1.ids[0];
            let d = &mut c.entries[n].details;
            d.artist_pages[ArtistTab::AppearsOn as usize].ids = vec![album];
            d.artist_pages[ArtistTab::DiscoveredOn as usize].ids = vec![playlist];
            // Keep the tabs in view below the sticky playback bar.
            s.motion[0].jump_fraction(0.75);
            cx.notify();
        });
        cx.run_until_parked();
        for (selector, tab, card) in [
            (
                "artist-tab-DiscoveredOn",
                ArtistTab::DiscoveredOn,
                "card-9-0",
            ),
            ("artist-tab-Related", ArtistTab::Related, "card-8-0"),
            ("artist-tab-AppearsOn", ArtistTab::AppearsOn, "card-7-0"),
        ] {
            click(cx, selector);
            spot.read_with(cx, |s, _| {
                assert_eq!(s.rows, tracks);
                assert_eq!(s.player.catalog.entries[n].details.artist_tab, tab);
            });
            assert!(cx.debug_bounds(card).is_some());
        }
        click(cx, "card-7-0");
        assert!(spot.read_with(cx,|s,_| matches!(s.page, Page::Media(i) if s.player.catalog.entries[i].item.kind == crate::Kind::Album)));
        cx.simulate_resize(size(px(760.), px(860.)));
        cx.run_until_parked();
        let plays = cx.debug_bounds("track-plays-0").unwrap();
        let row = cx.debug_bounds("row-play-0").unwrap();
        assert!(plays.top() >= row.top() && plays.bottom() <= row.bottom());
        assert!(plays.left() > row.right() && plays.right() < px(760.));
    }

    #[gpui::test]
    fn artist_navigation(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1360.), px(960.)));
        cx.run_until_parked();
        spot.update(cx, |s, cx| {
            s.change(Page::List(0), cx);
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "artist-1");
        let Page::Media(i) = spot.read_with(cx, |s, _| s.page) else {
            panic!("artist not opened")
        };
        assert_eq!(
            spot.read_with(cx, |s, _| s.player.catalog.entries[i].item.kind),
            crate::Kind::Artist
        );
        click(cx, "follow");
        assert_eq!(
            spot.read_with(cx, |s, _| s.player.catalog.entries[i].details.follow),
            Some(true)
        );
        click(cx, "artist-bio");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::Media(i));
        click(cx, "artist-card");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::About(i));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::Media(i));
        // The large photo now fills the bottom of the page. Return to discography.
        cx.simulate_keystrokes("pageup");
        cx.run_until_parked();
        for (tab, group) in [
            ("releases-singles", crate::release::Group::Singles),
            ("releases-all", crate::release::Group::All),
            ("releases-albums", crate::release::Group::Albums),
        ] {
            click(cx, tab);
            assert_eq!(
                spot.read_with(cx, |s, _| s.player.catalog.entries[i].details.group),
                group
            );
        }
        click(cx, "card-6-0");
        assert_eq!(spot.read_with(cx, |s, _| s.rows.clone()), vec![1, 15, 23]);
        assert!(spot.read_with(cx,|s,_|matches!(s.page,Page::Media(n) if s.player.catalog.entries[n].item.kind==crate::Kind::Album)));
    }

    #[gpui::test]
    fn home_filters_expand_and_panel_reclaims_space(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        click(cx, "home");
        assert!(cx.debug_bounds("now-hero").is_some());
        assert!(spot.read_with(cx, |s, _| s.rows.is_empty()));
        let before = cx.debug_bounds("home-feed").unwrap();
        click(cx, "all-shelf-10");
        assert!(cx.debug_bounds("card-10-4").is_some());
        click(cx, "all-shelf-10");
        assert_eq!(spot.read_with(cx, |s, _| s.expanded_shelf), None);
        // A mixed section stays available under each of its matching filters.
        let (album, show) = spot.update(cx, |s, _| {
            let c = &mut s.player.catalog;
            let album = c.sections[2].1.ids[0];
            let mut item = c.entries[album].item.clone();
            item.uri = "demo:show".into();
            item.kind = super::Kind::Show;
            let show = c.add(item);
            c.sections.push((
                "Mixed".into(),
                super::catalog::PageData {
                    ids: vec![album, show],
                    ..Default::default()
                },
            ));
            (album, show)
        });
        let filtered = |cx: &mut VisualTestContext| {
            spot.read_with(cx, |s, _| {
                s.home_cards(&s.player.catalog.sections.last().unwrap().1)
                    .collect::<Vec<_>>()
            })
        };
        click(cx, "home-podcasts");
        assert_eq!(filtered(cx), vec![show]);
        click(cx, "home-music");
        assert_eq!(filtered(cx), vec![album]);
        assert!(cx.debug_bounds("card-10-0").is_some());
        click(cx, "queue");
        assert!(spot.read_with(cx, |s, _| s.queue && s.now_track.is_none()));
        click(cx, "queue");
        assert!(spot.read_with(cx, |s, _| !s.queue && s.now_track.is_some()));
        spot.update(cx, |s, cx| {
            s.player.prefs.settings.disable_now_playing = true;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(spot.read_with(cx, |s, _| s.now_track.is_none()));
        assert!(cx.debug_bounds("home-feed").unwrap().size.width > before.size.width);
        let settings: crate::model::Settings = serde_json::from_str("{}").unwrap();
        assert!(!settings.disable_now_playing);
    }
    #[gpui::test]
    fn home_filter_stays_above_scrolled_cards_and_shortcut_opens_editor(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1040.), px(680.)));
        cx.run_until_parked();
        click(cx, "home");
        let chip = cx.debug_bounds("home-music").unwrap();
        cx.simulate_keystrokes("pagedown");
        assert!(spot.read_with(cx, |s, _| s.motion[0].y > 0.));
        assert_eq!(cx.debug_bounds("home-music").unwrap(), chip);
        click(cx, "home-music");
        assert!(spot.read_with(cx, |s, _| s.home_filter == super::ui::HomeFilter::Music));
        cx.simulate_keystrokes("ctrl-n");
        assert!(spot.read_with(cx, |s, _| s.popup == Some(super::Popup::Edit(None))));
    }

    #[gpui::test]
    fn home_and_preferences(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        click(cx, "home");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::Home);
        for (width, height) in [(1360., 860.), (1024., 700.), (760., 490.)] {
            cx.simulate_resize(size(px(width), px(height)));
            cx.run_until_parked();
            let shortcut = cx.debug_bounds("shortcut-0").unwrap();
            let last = cx.debug_bounds("shortcut-7").unwrap();
            assert!(
                last.bottom() > shortcut.bottom()
                    && last.right() <= cx.debug_bounds("home-feed").unwrap().right()
            );
            let first = cx.debug_bounds("card-10-0").unwrap();
            assert!(first.top() > shortcut.bottom() && first.right() < px(width));
        }
        let current = spot.read_with(cx, |s, _| s.player.current);
        let card = cx.debug_bounds("card-10-1").unwrap();
        cx.simulate_click(
            card.origin + gpui::point(px(32.), px(32.)),
            Modifiers::default(),
        );
        cx.run_until_parked();
        assert_eq!(
            spot.read_with(cx, |s, _| (s.page, s.selected, s.player.current)),
            (
                Page::Media(spot.read_with(cx, |s, _| s.player.catalog.sections[0].1.ids[1])),
                None,
                current
            )
        );
        click(cx, "home");
        click(cx, "profile");
        click(cx, "option-0");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::Settings);
        assert!(cx.debug_bounds("dense-setting").unwrap().top() < px(408.));
        cx.simulate_keystrokes("escape");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::Home);
        click(cx, "shortcut-0");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::Liked);
    }
}
