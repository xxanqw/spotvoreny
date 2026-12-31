mod artist;
mod browse;
mod collections;
mod columns;
mod contributors;
mod discover;
mod dj_panel;
mod episode_video;
pub(crate) use episode_video::EpisodeVideo;
mod emoji;
mod episodes;
mod footer_text;
mod panels;
mod podcast_page;
pub(crate) use panels::PanelDrag;
mod playlists;
pub(crate) use collections::{Flyout, PlaylistMenu};
pub(crate) use footer_text::FooterText;
mod home;
mod intro;
pub(crate) use home::HomeFilter;
mod jams;
mod languages;
mod library;
pub(crate) use languages::LanguagePicker;
mod lyric;
mod navigation;
mod now_playing;
pub(crate) use lyric::LyricMotion;
pub(crate) use navigation::{Navigation, Preview};
pub(crate) use now_playing::CanvasView;
mod menus;
mod results;
mod settings;
mod setup;
pub(crate) use settings::SettingsTab;
mod skeleton;
mod strip;
mod video_layer;
use video_layer::VideoLayer;
mod visual;
use super::*;
use Command as Cmd;
pub(crate) use intro::Intro;
use std::cell::Cell;
use std::rc::Rc;
pub(crate) use visual::{Edit, PlayerWindow};
type Cx<'a> = Context<'a, Spot>;
const BG: u32 = 0x121212;
const PANEL_RADIUS: f32 = 8.;
const INK: u32 = 0xffffff;
const SUB: u32 = 0xb3b3b3;
const GREEN: u32 = 0x1ed760;
const SIDE: u32 = 0x000000;
const LINE: u32 = 0x2a2a2a;
const POPULAR_PREVIEW: usize = 5;
const FOOT: f32 = 88.;
const CONNECT_BAR: f32 = 24.;
const BAR: f32 = 64.;
const TRACK_HEADER: f32 = 47.;
const GLOW_HEIGHT: f32 = 184.;
const MENU: u32 = 0x1f1f1f;
const NAV_BUTTON: f32 = 48.;
const NAV_GAP: f32 = 8.;

fn search_width(width: f32) -> f32 {
    (width - 360.).min(474.)
}

fn player_controls_width(width: f32) -> f32 {
    (width * 0.4 - 14.).min(718.)
}

fn row() -> Div {
    div().flex().flex_row().items_center()
}
fn col() -> Div {
    div().flex().flex_col()
}
fn space() -> Div {
    div().flex_1().min_w_0()
}
fn line_label(text: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(size * 1.35))
        .text_color(rgb(color))
        .whitespace_nowrap()
        .overflow_hidden()
        .child(text.into())
}
fn label(text: impl Into<SharedString>, size: f32, color: u32) -> Div {
    line_label(text, size, color).text_ellipsis()
}
fn bold(text: impl Into<SharedString>, size: f32, color: u32) -> Div {
    label(text, size, color).font_weight(FontWeight::BOLD)
}
fn text_width(text: &str, size: f32, window: &Window) -> f32 {
    text_width_weight(text, size, FontWeight::NORMAL, window)
}
fn text_width_weight(text: &str, size: f32, weight: FontWeight, window: &Window) -> f32 {
    let mut run = window.text_style().to_run(text.len());
    run.font = font("Inter");
    run.font.weight = weight;
    f32::from(
        window
            .text_system()
            .layout_line(text, px(size), &[run], None)
            .width,
    )
}

fn measured_ellipsis(text: &str, fits: impl Fn(&str) -> bool) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let boundaries: Vec<_> = text.grapheme_indices(true).map(|(i, _)| i).collect();
    let count = boundaries.partition_point(|&i| fits(&format!("{}…", &text[..i])));
    let end = boundaries[..count].last().copied().unwrap_or(0);
    format!("{}…", text[..end].trim_end())
}

// Resolve the ellipsis at the actual column width, before flex layout.
fn single_line(text: &str, width: f32, size: f32, window: &Window) -> String {
    single_line_weight(text, width, size, FontWeight::NORMAL, window)
}
fn single_line_weight(
    text: &str,
    width: f32,
    size: f32,
    weight: FontWeight,
    window: &Window,
) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let mut text = text.replace(['\r', '\n'], " ");
    let mut run = window.text_style().to_run(text.len());
    run.font = font("Inter");
    run.font.weight = weight;
    let line = window
        .text_system()
        .layout_line(&text, px(size), &[run], None);
    if line.width > px(width) {
        // A visual x coordinate only identifies a logical prefix in left-to-right
        // glyph order. Shape whole prefixes for RTL and mixed-direction labels.
        if !text.is_ascii()
            && !line
                .runs
                .iter()
                .flat_map(|run| &run.glyphs)
                .is_sorted_by(|a, b| a.index <= b.index && a.position.x <= b.position.x)
        {
            return measured_ellipsis(&text, |candidate| {
                text_width_weight(candidate, size, weight, window) <= width
            });
        }
        let remaining = (width - text_width_weight("…", size, weight, window) - 2.).max(0.);
        let cut = line.index_for_x(px(remaining)).unwrap_or(text.len());
        let end = text
            .grapheme_indices(true)
            .take_while(|(i, _)| *i <= cut)
            .last()
            .map_or(0, |(i, _)| i);
        text.truncate(end);
        text.push('…');
    }
    text
}

// GPUI shapes glyph runs during layout. A .hover() style is applied later,
// at paint time, so it cannot change the run's underline or foreground.
#[derive(IntoElement)]
struct HoverLabel {
    label: Div,
    key: ElementId,
    color: Option<u32>,
}

trait LinkLabel {
    #[track_caller]
    fn hover_underline(self, color: Option<u32>) -> HoverLabel;
}

impl LinkLabel for Div {
    fn hover_underline(self, color: Option<u32>) -> HoverLabel {
        HoverLabel {
            label: self,
            key: std::panic::Location::caller().into(),
            color,
        }
    }
}

impl RenderOnce for HoverLabel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let hovered = window.use_keyed_state(self.key.clone(), cx, |_, _| false);
        self.label
            .id(self.key)
            .when(*hovered.read(cx), |s| {
                s.underline()
                    .debug_selector(|| "underlined-text".into())
                    .when_some(self.color, |s, c| s.text_color(rgb(c)))
            })
            .on_hover(move |on, _, cx| {
                hovered.update(cx, |value, cx| {
                    *value = *on;
                    cx.notify();
                })
            })
    }
}

fn text_link(text: String, size: f32, color: u32) -> HoverLabel {
    line_label(text, size, color).hover_underline(Some(INK))
}

// Measure against the final column width. GPUI's automatic ellipsis can
// otherwise keep the result of a much narrower intermediate flex layout.
fn fit_heading(name: &str, width: f32, max_size: f32, window: &Window) -> (String, f32) {
    let measure = |text: &str, size: f32| text_width_weight(text, size, FontWeight::BOLD, window);
    let name = name.replace(['\r', '\n'], " ");
    let available = (width - 3.).max(1.);
    let max_size = max_size.floor().max(23.);
    let scale = (available / measure(&name, max_size).max(1.)).min(1.);
    let mut size = (max_size * scale).floor().max(23.);
    while size > 23. && measure(&name, size) > available {
        size -= 1.;
    }
    if measure(&name, size) <= available {
        return (name, size);
    }
    // Only truncate once the minimum readable size has been reached.
    let shown = measured_ellipsis(&name, |candidate| measure(candidate, size) <= available);
    (shown, size)
}

fn page_heading(name: &str, width: f32, max_size: f32, window: &Window) -> Div {
    let (text, size) = fit_heading(name, width, max_size, window);
    // Keep medium-length titles off the right edge of wide headers.
    let size = if max_size >= 90. {
        match size {
            72.0..90.0 => 72.,
            48.0..72.0 => 48.,
            32.0..48.0 => 32.,
            _ => size,
        }
    } else {
        size
    };
    div()
        .w_full()
        .min_w_0()
        .flex_none()
        .overflow_hidden()
        .whitespace_nowrap()
        .font_weight(FontWeight::BOLD)
        .text_size(px(size))
        .text_color(rgb(INK))
        .line_height(px((size * 1.2).ceil()))
        .debug_selector(|| "page-heading".into())
        .child(text)
}

fn external_link(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    url: String,
) -> Stateful<Div> {
    row()
        .id(id)
        .cursor_pointer()
        .gap(px(7.))
        .h(px(32.))
        .flex_none()
        .child(bold(title, 14., INK).hover_underline(None))
        .child(icon("external", 13., SUB))
        .on_click(move |_, _, cx| cx.open_url(&url))
}

fn icon(name: &'static str, size: f32, color: u32) -> Svg {
    svg()
        .path(name)
        .size(px(size))
        .flex_none()
        .text_color(rgb(color))
}
fn cover(n: usize, size: f32) -> Img {
    let resource = Resource::Embedded(format!("c{n}.webp").into());
    img(if size <= 96. {
        thumbnail(resource, size)
    } else {
        ImageSource::Resource(resource)
    })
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
struct Tip(&'static str);
impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        label(self.0, 14., INK)
            .bg(rgb(MENU))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(4.))
            .shadow_md()
    }
}
struct FullTextTip {
    text: SharedString,
    position: Point<Pixels>,
}
impl Render for FullTextTip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let width = px((text_width(&self.text, 13., window).ceil() + 22.).min(400.));
        anchored()
            .anchor(Corner::BottomLeft)
            .position(self.position - point(width / 2., px(18.)))
            .snap_to_window_with_margin(px(6.))
            .child(
                div()
                    .debug_selector(|| self.text.to_string())
                    .w(width)
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .text_color(rgb(INK))
                    .whitespace_normal()
                    .bg(rgb(MENU))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(5.))
                    .shadow_md()
                    .child(self.text.clone()),
            )
    }
}
fn full_text_tip(el: Stateful<Div>, text: &str) -> Stateful<Div> {
    let text = SharedString::from(text.replace(['\r', '\n'], " "));
    el.tooltip(move |window, cx| {
        cx.new(|_| FullTextTip {
            text: text.clone(),
            position: window.mouse_position(),
        })
        .into()
    })
}
fn active_dot() -> Div {
    div()
        .absolute()
        .bottom(px(-2.))
        .size(px(4.))
        .rounded_full()
        .bg(rgb(GREEN))
}
fn play(id: &'static str, active: bool, hero: bool, cx: &Cx) -> Stateful<Div> {
    let d = if hero { 56. } else { 32. };
    clickable(id, if hero { Cmd::Start } else { Cmd::Toggle }, cx)
        .debug_selector(|| id.to_string())
        .size(px(d))
        .flex_none()
        .justify_center()
        .rounded_full()
        .bg(rgb(if hero { GREEN } else { INK }))
        .hover(move |s| s.bg(rgb(if hero { 0x3be477 } else { 0xf0f0f0 })))
        .child(icon(
            if active { "pause" } else { "play" },
            if hero { 24. } else { 18. },
            SIDE,
        ))
}
fn save_command(id: Id, liked: bool) -> Cmd {
    if liked {
        Cmd::Open(Popup::Saved(id))
    } else {
        Cmd::Like(id)
    }
}
fn heart(id: Id, liked: bool, cx: &Cx) -> Stateful<Div> {
    button(
        ("like", id),
        if liked { "saved" } else { "save" },
        18.,
        if liked { GREEN } else { SUB },
        save_command(id, liked),
        cx,
    )
}
fn share_button(id: &'static str, link: Link, color: u32, cx: &Cx) -> Stateful<Div> {
    button(id, "share", 21., color, Cmd::CopyLink(link), cx)
        .debug_selector(move || id.into())
        .tooltip(|_, cx| cx.new(|_| Tip(tr::copy_link())).into())
}
fn playlist_button(n: usize, saved: bool, saving: bool, cx: &Cx) -> Stateful<Div> {
    let (name, text, color) = if saving {
        ("more", tr::saving(), SUB)
    } else if saved {
        ("saved", tr::remove_library(), GREEN)
    } else {
        ("save", tr::add_library(), INK)
    };
    button("save-playlist", name, 30., color, Cmd::SaveItem(n), cx)
        .rounded_full()
        .tooltip(move |_, cx| cx.new(|_| Tip(text)).into())
        .debug_selector(|| "save-playlist".into())
}
fn track_menu(el: Stateful<Div>, id: Id, cx: &Cx) -> Stateful<Div> {
    context_menu(el, Popup::Track(id), cx)
}
fn has_page_menu(p: &Player, page: Page) -> bool {
    p.dj_uri(page).is_some() || p.can_add_playlist(page) || Link::Page(page).available(p)
}
fn page_menu(el: Stateful<Div>, p: &Player, page: Page, cx: &Cx) -> Stateful<Div> {
    if has_page_menu(p, page) {
        context_menu(el, Popup::Media(page), cx)
    } else {
        el
    }
}
fn context_menu(el: Stateful<Div>, menu: Popup, cx: &Cx) -> Stateful<Div> {
    el.on_mouse_down(
        MouseButton::Right,
        cx.listener(move |s, e: &MouseDownEvent, w, cx| {
            cx.stop_propagation();
            s.anchor = e.position;
            s.dispatch(Cmd::Open(menu), w, cx)
        }),
    )
}
fn artist_line(
    t: &Track,
    link: Option<(Id, &Cx)>,
    size: f32,
    color: u32,
    shortened: Option<&str>,
) -> Div {
    if let Some((id, cx)) = link
        && t.uri.starts_with("spotify:episode:")
    {
        let show = if t.artist.is_empty() {
            tr::podcast()
        } else {
            shortened.unwrap_or(&t.artist)
        };
        return row().min_w_0().overflow_hidden().child(
            clickable(("episode-show", id), Cmd::Visit(id, Destination::Show), cx)
                .debug_selector(move || format!("episode-show-{id}"))
                .min_w_0()
                .child(label(show.to_owned(), size, color).hover_underline(Some(INK))),
        );
    }
    if let Some((id, cx)) = link
        && (!t.artist.is_empty() || !t.artists.is_empty())
    {
        let mut line = row().min_w_0().overflow_hidden();
        let link = |i: usize, name: String| {
            if t.artist_link(i).is_none() {
                return label(name, size, color).into_any_element();
            }
            clickable(
                ("artist-link", i),
                Cmd::Visit(id, Destination::Artist(i)),
                cx,
            )
            .debug_selector(|| {
                if i == 0 {
                    format!("artist-{id}")
                } else {
                    format!("artist-{id}-{i}")
                }
            })
            .min_w_0()
            .child(label(name, size, color).hover_underline(Some(INK)))
            .into_any_element()
        };
        let ellipsis = || label("…", size, color).flex_none();
        if t.artists.is_empty() {
            if let Some(prefix) = shortened.and_then(|s| s.strip_suffix('…')) {
                return line.child(link(0, prefix.to_owned())).child(ellipsis());
            }
            return line.child(link(0, t.artist.clone()));
        }
        // Split the measured prefix at the original artist boundaries. Names can
        // themselves contain commas, and each visible link must keep its index.
        let prefix = shortened.map(|s| {
            s.strip_suffix('…')
                .unwrap_or(s)
                .trim_end_matches([',', ' '])
        });
        let mut start = 0;
        for (i, (_, name)) in t.artists.iter().enumerate() {
            if i > 0 {
                line = line.child(label(", ", size, color).flex_none());
                start += 2;
            }
            if let Some(prefix) = prefix
                && prefix.len() <= start + name.len()
            {
                line = line
                    .child(link(i, prefix[start..].to_owned()))
                    .child(ellipsis());
                break;
            }
            line = line.child(link(i, name.clone()));
            start += name.len();
        }
        line
    } else {
        label(shortened.unwrap_or(&t.artist).to_owned(), size, color)
    }
}
fn explicit_badge() -> Div {
    row()
        .debug_selector(|| "explicit-badge".into())
        .flex_none()
        .size(px(16.))
        .rounded(px(3.))
        .bg(rgba(0xffffff1a))
        .justify_center()
        .child(bold("E", 10., INK))
}

fn unavailable_badge(compact: bool) -> Stateful<Div> {
    row()
        .id("unavailable")
        .flex_none()
        .tooltip(|_, cx| cx.new(|_| Tip(tr::track_unavailable())).into())
        .child(icon("unavailable", 15., SUB))
        .when(!compact, |s| {
            s.gap(px(5.))
                .child(label(tr::track_unavailable(), 12., SUB))
        })
}

fn song(
    t: &Track,
    size: f32,
    active: bool,
    dense: bool,
    link: Option<(Id, &Cx)>,
    width: f32,
    window: &Window,
) -> Div {
    let artists = if t.artists.is_empty() || t.uri.starts_with("spotify:episode:") {
        t.artist.clone()
    } else {
        t.artists
            .iter()
            .map(|(_, name)| name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let explicit = t.explicit == Some(true);
    let available = (width
        - if size > 0. { size + 12. } else { 0. }
        - if explicit && dense { 25. } else { 0. }
        - 2.)
        .max(0.);
    let title_size = if dense { 14. } else { 16. };
    let badge = t.unavailable().then(|| {
        let width = text_width(tr::track_unavailable(), 12., window).ceil() + 20.;
        let compact = width + if dense { 160. } else { 110. } > available;
        (compact, if compact { 15. } else { width })
    });
    let room = (available - badge.map_or(0., |(_, width)| width + 8.)).max(0.);
    let inline = dense && room >= 44. && !artists.is_empty();
    let title_width = if inline {
        room - 9. - text_width(&artists, 14., window).ceil().min(room * 0.42)
    } else {
        room
    };
    let title = single_line(&t.title, title_width, title_size, window);
    let artist_width = if inline {
        room - 9. - text_width(&title, title_size, window).ceil()
    } else if explicit {
        (available - 20.).max(0.)
    } else {
        available
    };
    let shortened = title != t.title;
    let color = if t.unavailable() {
        SUB
    } else if active {
        GREEN
    } else {
        INK
    };
    let name = label(title, title_size, color)
        .id("song-title")
        .when_some(link, |el, (id, _)| {
            el.debug_selector(move || format!("song-title-{id}"))
        })
        .when_some(
            link.filter(|_| t.uri.starts_with("spotify:episode:")),
            |el, (id, cx)| {
                el.cursor_pointer()
                    .on_click(cx.listener(move |s, _: &ClickEvent, w, cx| {
                        cx.stop_propagation();
                        let open = s.card_command(Preview::Track(id), Cmd::Go(Page::Episode(id)));
                        s.dispatch(open, w, cx)
                    }))
            },
        )
        .flex_none()
        .when(shortened, |el| full_text_tip(el, &t.title));
    let name = if let Some((compact, _)) = badge {
        row()
            .min_w_0()
            .gap(px(8.))
            .child(name)
            .child(
                unavailable_badge(compact).when_some(link, |badge, (id, _)| {
                    badge.debug_selector(move || format!("unavailable-{id}"))
                }),
            )
            .into_any_element()
    } else {
        name.into_any_element()
    };
    let artist = || {
        let shown = single_line(&artists, artist_width, 14., window);
        let clipped = shown != artists && shown.ends_with('…');
        artist_line(t, link, 14., SUB, clipped.then_some(&shown))
            .id("song-artists")
            .when_some(link, |el, (id, _)| {
                el.debug_selector(move || format!("song-artists-{id}"))
            })
            .flex_none()
            .when(clipped, |el| full_text_tip(el, &artists))
    };
    row()
        .gap(px(12.))
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .when(size > 0., |s| s.child(track_art(t, size)))
        .child(if dense {
            row()
                .gap(px(9.))
                .flex_1()
                .min_w_0()
                .when(explicit, |s| s.child(explicit_badge()))
                .child(name)
                .when(inline, |el| el.child(artist()))
        } else {
            col().min_w_0().flex_1().items_start().child(name).child(
                row()
                    .max_w_full()
                    .gap(px(4.))
                    .when(explicit, |s| s.child(explicit_badge()))
                    .child(artist()),
            )
        })
}
fn gradient(deg: f32, c1: u32, c2: u32) -> Div {
    div().absolute().inset_0().bg(linear_gradient(
        deg,
        linear_color_stop(rgba(c1), 0.),
        linear_color_stop(rgba(c2), 1.),
    ))
}
fn slider(kind: Slider, percent: f32, dragging: bool, cx: &Cx) -> Stateful<Div> {
    marked_slider(kind, percent, dragging, &[], 0, cx)
}

fn marked_slider(
    kind: Slider,
    percent: f32,
    dragging: bool,
    chapters: &[podcast::Chapter],
    duration_ms: u64,
    cx: &Cx,
) -> Stateful<Div> {
    let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let track = bounds.clone();
    let id = match kind {
        Slider::Seek => "seek",
        Slider::Volume => "volume",
        Slider::Fps => "vis-fps",
        Slider::Bars => "vis-bars-slider",
        Slider::Crossfade => "audio-duration",
        Slider::Gain(i) => [
            "eq-60", "eq-150", "eq-400", "eq-1000", "eq-2400", "eq-15000",
        ][i],
    };
    let control = row()
        .on_children_prepainted(move |children, _, _| {
            if let Some(b) = children.first() {
                track.set(*b)
            }
        })
        .id(id)
        .group(id)
        .debug_selector(|| id.into())
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                let mut drag = SliderDrag {
                    kind,
                    rect: bounds.get(),
                    value: percent,
                    track: s.player.current,
                };
                drag.update(e.position);
                s.slider = Some(drag);
                cx.stop_propagation();
                cx.notify()
            }),
        );
    if matches!(kind, Slider::Gain(_)) {
        return control.w(px(36.)).h(px(96.)).justify_center().child(
            div()
                .relative()
                .w(px(5.))
                .h_full()
                .rounded_full()
                .bg(rgb(0x484848))
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .w_full()
                        .h(relative(percent))
                        .rounded_full()
                        .bg(rgb(GREEN)),
                )
                .child(
                    div()
                        .absolute()
                        .bottom(relative(percent))
                        .left(px(-3.5))
                        .size(px(12.))
                        .mb(px(-6.))
                        .rounded_full()
                        .bg(rgb(INK)),
                ),
        );
    }
    control.h(px(20.)).flex_1().min_w_0().child(
        div()
            .relative()
            .w_full()
            .h(px(4.))
            .rounded_full()
            .bg(rgb(0x4d4d4d))
            .child(
                div()
                    .relative()
                    .h_full()
                    .rounded_full()
                    .w(relative(percent.clamp(0., 1.)))
                    .bg(rgb(if dragging { GREEN } else { INK }))
                    .group_hover(id, |s| s.bg(rgb(GREEN)))
                    .child(
                        div()
                            .absolute()
                            .right(px(-6.))
                            .top(px(-4.))
                            .size(px(12.))
                            .rounded_full()
                            .bg(rgb(INK))
                            .opacity(
                                if dragging
                                    || matches!(
                                        kind,
                                        Slider::Fps | Slider::Bars | Slider::Crossfade
                                    )
                                {
                                    1.
                                } else {
                                    0.
                                },
                            )
                            .group_hover(id, |s| s.opacity(1.)),
                    ),
            )
            .children(
                chapters
                    .iter()
                    .filter(|chapter| chapter.start > 0 && chapter.start < duration_ms)
                    .map(|c| {
                        div()
                            .absolute()
                            .left(relative(c.start as f32 / duration_ms as f32))
                            .top_0()
                            .w(px(2.))
                            .h_full()
                            .bg(rgb(SIDE))
                            .debug_selector(|| "chapter-boundary".into())
                    }),
            ),
    )
}

fn artwork(image: &str, art: usize, d: f32, remote: bool) -> Div {
    art_shape(image, art, d, remote, false, None)
}
fn art_resource(image: &str) -> Resource {
    Resource::Embedded(format!("art/{image}").into())
}
fn cover_tone(
    image: &str,
    art: usize,
    remote: bool,
    window: &mut Window,
    cx: &mut Cx,
) -> Option<u32> {
    let resource = if !image.is_empty() {
        art_resource(image)
    } else if !remote {
        Resource::Embedded(format!("c{art}.webp").into())
    } else {
        return None;
    };
    assets::art::<assets::CoverTone>(window, &resource, cx).flatten()
}

// Keep the cover, metadata and controls aligned as either sidebar is resized.
fn content_inset(width: f32) -> f32 {
    (width * 0.02 + 4.).round().clamp(16., 24.)
}

struct PlaylistFacts<'a> {
    owner: &'a str,
    mine: bool,
    saves: Option<u64>,
    tracks: Option<usize>,
    seconds: Option<u64>,
}

struct MediaLayout {
    pad: f32,
    art: f32,
    hero: f32,
    play: f32,
    toolbar: f32,
}

impl MediaLayout {
    fn new(width: f32, height: f32) -> Self {
        let compact = height < 465.;
        let pad = content_inset(width);
        let hero = (width * 0.35 - 24.)
            .round()
            .clamp(186., 300.)
            .min(if compact {
                154.
            } else {
                (height * 0.43).floor()
            });
        let art = (width * 0.25 - 22.)
            .floor()
            .clamp(128., 232.)
            .min(hero - 2. * pad);
        let play = if compact || width < 525. { 48. } else { 56. };
        Self {
            pad,
            art,
            hero,
            play,
            toolbar: play + 2. * pad,
        }
    }

    fn title_size(&self, width: f32, extra_line: bool) -> f32 {
        // Leave a line for the type and the owner, and room for a possible
        // description or a second line of album credits.
        let lines = if extra_line { 80. } else { 54. };
        let maximum: f32 = if width < 500. { 34. } else { 96. };
        maximum.min((self.hero - self.pad - lines) / 1.2)
    }
}

fn glow_base(color: u32) -> u32 {
    ((color >> 1) & 0x7f7f7f00) | 0xff
}

// Reduce the lower edge of bright artwork to a dark shade of its hue.
// Already dark playlist covers keep a solid header.
fn playlist_base(color: u32) -> u32 {
    let [r, g, b, _] = color.to_be_bytes();
    let luma = (0.213 * r as f32 + 0.715 * g as f32 + 0.072 * b as f32).round() as u8;
    let shade = luma.saturating_sub(50);
    u32::from_be_bytes([
        r.saturating_sub(shade),
        g.saturating_sub(shade),
        b.saturating_sub(shade),
        255,
    ])
}

fn glow_tail(y: f32, dark: u32) -> Div {
    let tint = ((dark >> 1) & 0x7f7f7f00) + ((dark >> 2) & 0x3f3f3f00) + 0x040404ff;
    at(y, GLOW_HEIGHT).child(gradient(180., tint, 0x121212ff))
}

fn original_art(image: &str) -> ImageSource {
    let resource = art_resource(image);
    ImageSource::from(move |window: &mut Window, cx: &mut App| {
        assets::art::<assets::OriginalArt>(window, &resource, cx)
    })
}
fn thumb_edge(size: f32, window: &Window) -> u32 {
    (size * window.scale_factor()).round().clamp(1., 384.) as u32
}
fn thumbnail(resource: Resource, size: f32) -> ImageSource {
    ImageSource::from(move |window: &mut Window, cx: &mut App| {
        let key = (resource.clone(), thumb_edge(size, window));
        assets::thumbnail(window, &key, cx)
    })
}
fn square_art(image: &str, size: f32) -> ImageSource {
    let resource = art_resource(image);
    if size <= 96. {
        return thumbnail(resource, size);
    }
    ImageSource::from(move |window: &mut Window, cx: &mut App| {
        assets::art::<assets::SquareArt>(window, &resource, cx)
    })
}
fn profile_photo(name: &str, image: &str, d: f32) -> Div {
    if image.is_empty() {
        return row()
            .size(px(d))
            .flex_none()
            .rounded_full()
            .bg(rgb(0x303030))
            .justify_center()
            .child(icon("artist", d * 0.4, INK));
    }
    avatar(name, image, d)
}

fn avatar(name: &str, image: &str, d: f32) -> Div {
    row()
        .relative()
        .flex_none()
        .size(px(d))
        .rounded_full()
        .overflow_hidden()
        .bg(rgb(0xc3b4ff))
        .justify_center()
        .child(bold(
            name.trim()
                .chars()
                .take(1)
                .collect::<String>()
                .to_uppercase(),
            d * 0.48,
            0x171717,
        ))
        .when(!image.is_empty(), |s| {
            s.child(
                img(square_art(image, d))
                    .id("avatar-image")
                    .with_loading(move || skeleton::block(d / 2.).size_full().into_any_element())
                    .absolute()
                    .inset_0()
                    .size(px(d))
                    .object_fit(ObjectFit::Cover)
                    .rounded(px(d / 2.))
                    .with_fallback(|| div().into_any_element()),
            )
        })
}
fn art_shape(
    image: &str,
    art: usize,
    d: f32,
    remote: bool,
    circle: bool,
    fallback_title: Option<&str>,
) -> Div {
    let radius = if circle {
        d / 2.
    } else if d >= 300. {
        16.
    } else {
        5.
    };
    row()
        .justify_center()
        .size(px(d))
        .flex_none()
        .rounded(px(radius))
        .overflow_hidden()
        .bg(rgb(0x282828))
        .when(!image.is_empty(), |el| {
            let title = fallback_title
                .filter(|_| d >= 96.)
                .map(|name| SharedString::from(name.to_owned()));
            el.child(
                img(square_art(image, d))
                    .id("art-image")
                    .with_loading(move || skeleton::block(radius).size_full().into_any_element())
                    .size(px(d))
                    .object_fit(ObjectFit::Cover)
                    .rounded(px(radius))
                    .with_fallback(move || {
                        if let Some(title) = &title {
                            return row()
                                .size(px(d))
                                .p(px(12.))
                                .child(
                                    bold(title.clone(), 16., INK)
                                        .whitespace_normal()
                                        .line_clamp(3),
                                )
                                .into_any_element();
                        }
                        row()
                            .size(px(d))
                            .justify_center()
                            .child(icon("note", d * 0.42, SUB))
                            .into_any_element()
                    }),
            )
        })
        .when(image.is_empty() && !remote, |el| {
            el.child(cover(art, d).rounded(px(radius)))
        })
        .when(image.is_empty() && remote, |el| {
            el.child(icon("note", d * 0.42, SUB))
        })
}
fn track_image(t: &Track, size: f32) -> &str {
    if size <= 56. && !t.thumbnail.is_empty() {
        &t.thumbnail
    } else {
        &t.image
    }
}
fn track_art(t: &Track, size: f32) -> Div {
    artwork(
        track_image(t, size),
        t.art,
        size,
        !t.uri.is_empty() || t.title == tr::idle(),
    )
}
fn library_art(p: &Player, page: Page, size: f32, remote: bool) -> (&str, Div) {
    match page {
        Page::Liked => (tr::liked_songs(), liked_cover(size)),
        Page::List(i) => {
            let pl = &p.prefs.playlists[i];
            (&pl.title, artwork(&pl.image, pl.art, size, remote))
        }
        Page::Media(n) => {
            let item = &p.catalog.entries[n].item;
            (&item.name, discover::picture(item, size, remote))
        }
        _ => unreachable!(),
    }
}
fn library_description(spot: &Spot, page: Page) -> String {
    let p = &spot.player;
    let profile = spot
        .live
        .as_ref()
        .map(|l| l.profile.trim())
        .filter(|s| !s.is_empty());
    match page {
        Page::Liked => tr::playlist_info(
            profile
                .map(str::to_owned)
                .unwrap_or_else(|| count(p.prefs.liked.len())),
        ),
        Page::List(n) => {
            let pl = &p.prefs.playlists[n];
            if pl.owner.is_empty() {
                tr::playlist_info(count(pl.tracks.len()))
            } else {
                tr::playlist_info(&pl.owner)
            }
        }
        Page::Media(n) => {
            let e = &p.catalog.entries[n];
            if p.catalog.episodes == Some(n) {
                tr::episodes().into()
            } else if e.item.kind == Kind::Show && !e.item.subtitle.is_empty() {
                format!("{} • {}", tr::podcast(), e.item.subtitle)
            } else if let Some(name) = profile
                && e.details.playlist.as_ref().map_or_else(
                    || discover::has_mix_cover(&e.item),
                    |info| info.personalized,
                )
            {
                tr::playlist_info(format!("{} {name}", tr::made_for()))
            } else if let Some(owner) = p.catalog.owners.get(&n) {
                tr::playlist_owner(owner)
            } else if let Some(release) = e.details.release.as_deref() {
                let artists = release
                    .artists
                    .iter()
                    .map(|(_, name)| name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                let artist = if artists.is_empty() {
                    e.item.subtitle.as_str()
                } else {
                    &artists
                };
                if artist.is_empty() {
                    release.format.title().into()
                } else {
                    format!("{} • {artist}", release.format.title())
                }
            } else {
                e.item.kind.title().into()
            }
        }
        _ => unreachable!(),
    }
}

const FILTER_GAP: f32 = 8.;

// Measure the same labels used in the full-width library when the sidebar is folded.
fn library_filters(active: LibraryFilter, window: &Window, cx: &Cx) -> (Div, [f32; 6]) {
    use LibraryFilter::*;
    let mut line = row().gap(px(FILTER_GAP)).flex_none();
    let mut end = 0.;
    let mut ends = [0.; 6];
    let chip = |f: LibraryFilter| (f.label(), Cmd::LibraryCategory(f), active == f);
    let chips = [
        chip(Playlists),
        chip(Albums),
        chip(Singles),
        chip(Artists),
        chip(Podcasts),
        (tr::recent(), Cmd::Go(Page::Recent), false),
    ];
    for (i, (title, cmd, selected)) in chips.into_iter().enumerate() {
        let width = text_width(title, 14., window).ceil() + 24.;
        line = line.child(
            pill(("library-filter", i), title, selected, cmd, cx)
                .px(px(10.))
                .w(px(width))
                .justify_center()
                .flex_none()
                .debug_selector(move || match cmd {
                    Cmd::LibraryCategory(f) => format!("library-{f:?}"),
                    _ => "library-Recent".into(),
                }),
        );
        end += width;
        ends[i] = end;
        end += FILTER_GAP;
    }
    (line, ends)
}

fn filter_strip(
    active: LibraryFilter,
    motion: &mut Motion,
    width: f32,
    window: &Window,
    cx: &Cx,
) -> Div {
    let (line, ends) = library_filters(active, window, cx);
    chip_strip(line, &ends, motion, width, false, cx)
}

fn chip_strip(line: Div, ends: &[f32], motion: &mut Motion, width: f32, mix: bool, cx: &Cx) -> Div {
    const EDGE: f32 = 34.;
    let extent = ends.last().copied().unwrap_or_default();
    let state: fn(&mut Spot) -> &mut Motion = if mix {
        |s| &mut s.controls_motion
    } else {
        |s| &mut s.filter_motion
    };
    motion.constrain(extent, width);
    let x = motion.y;
    let limit = (extent - width).max(0.);
    let wheel = cx.listener(move |s, e: &ScrollWheelEvent, _, cx| {
        s.swipe = Default::default();
        state(s).horizontal_wheel(e.delta);
        if s.player.prefs.settings.instant_scroll {
            state(s).finish();
        }
        cx.stop_propagation();
        cx.notify();
    });
    let mut strip = div()
        .relative()
        .w(px(width))
        .h(px(32.))
        .overflow_hidden()
        .debug_selector(move || {
            if mix {
                "mix-filters".into()
            } else {
                "library-filters".into()
            }
        })
        .child(line.absolute().left(px(-x)).w(px(extent)))
        // Consume gestures here before the window-wide history swipe listener.
        .child(
            canvas(
                |bounds, w, _| w.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |_, hit, w, _| {
                    w.on_mouse_event(move |event, phase, w, cx| {
                        if phase == DispatchPhase::Capture && hit.should_handle_scroll(w) {
                            wheel(event, w, cx)
                        }
                    })
                },
            )
            .absolute()
            .inset_0(),
        );
    for forward in [false, true] {
        if (forward && x >= limit) || (!forward && x <= 0.) {
            continue;
        }
        // Align the next chip with the inside edge of the back arrow.
        let mut stops = ends.iter().map(|end| end + FILTER_GAP - EDGE);
        let target = if forward {
            stops.find(|&v| v > motion.target() + 0.5).unwrap_or(limit)
        } else {
            stops.rfind(|&v| v < motion.target() - 0.5).unwrap_or(0.)
        };
        let (id, icon_name, angle) = if forward {
            ("filters-next", "right", 90.)
        } else {
            ("filters-prev", "left", 270.)
        };
        let id = if mix {
            if forward { "mix-next" } else { "mix-prev" }
        } else {
            id
        };
        strip = strip.child(
            row()
                .absolute()
                .top_0()
                .h_full()
                .w(px(EDGE + 12.))
                .when(forward, |s| s.right_0().justify_end())
                .when(!forward, |s| s.left_0())
                .bg(linear_gradient(
                    angle,
                    linear_color_stop(rgba(0x12121200), 0.),
                    linear_color_stop(rgb(BG), 0.38),
                ))
                .child(
                    row()
                        .id(id)
                        .debug_selector(move || id.into())
                        .size(px(32.))
                        .rounded_full()
                        .bg(rgb(0x262626))
                        .hover(|s| s.bg(rgb(0x393939)))
                        .justify_center()
                        .cursor_pointer()
                        .on_click(cx.listener(move |s, _, _, cx| {
                            state(s).slide_to(target);
                            if s.player.prefs.settings.instant_scroll {
                                state(s).finish();
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }))
                        .child(icon(icon_name, 16., INK)),
                ),
        );
    }
    strip
}

fn liked_cover(d: f32) -> Div {
    // GPUI measures gradient stops in side lengths, including on the diagonal.
    let extra = (std::f32::consts::SQRT_2 - 1.) / 2.;
    row()
        .relative()
        .size(px(d))
        .flex_none()
        .justify_center()
        .rounded(px(5.))
        .overflow_hidden()
        .bg(linear_gradient(
            135.,
            linear_color_stop(rgb(0x4000f5), -extra),
            linear_color_stop(rgb(0xc4efda), 1. + extra),
        ))
        .child(icon("liked", d * 0.33, INK))
}
fn panel(width: f32) -> Div {
    col()
        .relative()
        .w(px(width))
        .h_full()
        .flex_none()
        .bg(rgb(BG))
        .rounded(px(PANEL_RADIUS))
        .overflow_hidden()
}

// GPUI clips children to a rectangle, even on a rounded div. Paint only the
// four outside corners after the scrolling content, video and fixed overlays.
fn corners_on(background: u32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let r = px(PANEL_RADIUS);
            let centers = bounds.inset(r);
            use Corner::*;
            for corner in [TopLeft, TopRight, BottomLeft, BottomRight] {
                let clip = Bounds::from_corner_and_size(corner, bounds.corner(corner), size(r, r));
                // The inner edge of the ring gives us an antialiased cutout.
                let ring = Bounds::centered_at(centers.corner(corner), size(r * 4., r * 4.));
                window.with_content_mask(Some(ContentMask { bounds: clip }), |w| {
                    w.paint_quad(quad(
                        ring,
                        r * 2.,
                        transparent_black(),
                        r,
                        rgb(background),
                        BorderStyle::Solid,
                    ));
                });
            }
        },
    )
    .absolute()
    .inset_0()
}
fn viewport(pane: Pane, h: f32, cx: &Cx) -> Div {
    div()
        .relative()
        .h(px(h))
        .w_full()
        .flex_none()
        .overflow_hidden()
        .on_scroll_wheel(cx.listener(move |s, e: &ScrollWheelEvent, _, cx| {
            let m = &mut s.motion[pane as usize];
            m.wheel(e.delta);
            if s.player.prefs.settings.instant_scroll {
                m.finish()
            }
            cx.stop_propagation();
            cx.notify()
        }))
}
fn thumb(m: &Motion, h: f32, pane: Pane, cx: &Cx) -> Div {
    let Some((y, len)) = m.thumb(h) else {
        return div().absolute();
    };
    let progress = m.reveal();
    let hot = m.highlighted();
    let color = if m.dragging {
        0xffffffff
    } else if hot {
        0xffffffe0
    } else {
        0xffffff66
    };
    div()
        .absolute()
        .top(px(y))
        .right(px(-14. * (1. - progress)))
        .child(
            div()
                .id(("thumb", pane as usize))
                .debug_selector(|| format!("thumb-{}", pane as usize))
                .occlude()
                .w(px(14.))
                .h(px(len))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_hover(cx.listener(move |s, on: &bool, _, cx| {
                    s.motion[pane as usize].hover(*on);
                    cx.notify()
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                        s.drag_scroll = Some((pane, e.position.y - px(y), (h - len).max(1.)));
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .h_full()
                        .w(px(if hot { 10. } else { 6. }))
                        .rounded_full()
                        .bg(rgba(color))
                        .opacity(progress)
                        .when(hot, |el| {
                            el.shadow_sm().border_1().border_color(rgba(0x00000055))
                        }),
                ),
        )
}

// Capture gestures before a scrolling child consumes them, including inside
// the queue, text inputs and overlays that occlude the rest of the window.
fn history_input(cx: &Cx) -> impl IntoElement + use<> {
    let button = cx.listener(|s, e: &MouseDownEvent, w, cx| {
        if let MouseButton::Navigate(direction) = e.button {
            cx.stop_propagation();
            s.navigate(direction == NavigationDirection::Forward, w, cx);
        }
    });
    let wheel = cx.listener(|s, e: &ScrollWheelEvent, w, cx| {
        if let Some(forward) = s.swipe.update(e, std::time::Instant::now()) {
            cx.stop_propagation();
            s.navigate(forward, w, cx)
        }
    });
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            window.on_mouse_event(move |e, phase, w, cx| {
                if phase == DispatchPhase::Capture {
                    button(e, w, cx)
                }
            });
            window.on_mouse_event(move |e, phase, w, cx| {
                if phase == DispatchPhase::Capture {
                    wheel(e, w, cx)
                }
            });
        },
    )
    .absolute()
}
fn at(y: f32, h: f32) -> Div {
    div().absolute().top(px(y)).left_0().w_full().h(px(h))
}
fn playlist_action(
    id: &'static str,
    glyph: &'static str,
    name: &'static str,
    menu: Popup,
    cx: &Cx,
) -> Stateful<Div> {
    clickable(id, Cmd::Open(menu), cx)
        .debug_selector(move || id.into())
        .rounded_full()
        .h(px(32.))
        .px(px(14.))
        .gap(px(8.))
        .bg(rgba(0xffffff1a))
        .hover(|s| s.bg(rgba(0xffffff2a)))
        .child(icon(glyph, 16., INK))
        .child(bold(name, 14., INK))
}

fn pill(id: impl Into<ElementId>, name: &str, on: bool, cmd: Cmd, cx: &Cx) -> Stateful<Div> {
    clickable(id, cmd, cx)
        .rounded_full()
        .px(px(12.))
        .h(px(32.))
        .bg(rgb(if on { INK } else { 0x2a2a2a }))
        .hover(move |e| e.bg(rgb(if on { 0xeeeeee } else { 0x373737 })))
        .child(label(name.to_owned(), 14., if on { 0 } else { INK }))
}
#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Shortcut(usize),
    Shelf(usize, usize),
    Tile(usize),
    Feature(usize),
}

struct Reveal {
    slot: Slot,
    progress: f32,
}
#[derive(Default)]
pub(super) struct PlayMotion {
    target: Rc<Cell<Option<Slot>>>,
    buttons: Vec<Reveal>,
    last: Option<std::time::Instant>,
    tint: Option<home::Tint>,
}
impl PlayMotion {
    fn step(&mut self, now: std::time::Instant) -> bool {
        let target = self.target.get();
        if let Some(slot) = target
            && !self.buttons.iter().any(|b| b.slot == slot)
        {
            self.buttons.push(Reveal { slot, progress: 0. });
        }
        let dt = self
            .last
            .map_or(0., |last| now.saturating_duration_since(last).as_secs_f32());
        let mut moving = false;
        self.buttons.retain_mut(|button| {
            let inside = target == Some(button.slot);
            let delta = if inside { dt / 0.19 } else { -dt / 0.14 };
            button.progress = (button.progress + delta).clamp(0., 1.);
            moving |= if inside {
                button.progress < 1.
            } else {
                button.progress > 0.
            };
            inside || button.progress > 0.
        });
        self.last = Some(now);
        moving
    }
    fn amount(&self, slot: Slot) -> f32 {
        let Some(item) = self.buttons.iter().find(|v| v.slot == slot) else {
            return 0.;
        };
        let t = item.progress;
        t * (2. - t)
    }
    fn watch(&self, el: Stateful<Div>, slot: Slot) -> Stateful<Div> {
        // Hit-test after layout so scrolling and async loads work even when
        // the cursor stays put. Normal hitboxes don't intercept card clicks.
        let target = self.target.clone();
        el.child(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |_, hit, window, _| {
                    let inside = hit.is_hovered(window);
                    if inside != (target.get() == Some(slot)) {
                        target.set(inside.then_some(slot));
                        window.request_animation_frame();
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
    }
}
fn card_play(
    slot: Slot,
    amount: f32,
    page: Page,
    index: Option<usize>,
    p: &Player,
    cx: &Cx,
) -> Stateful<Div> {
    let current = match (page, index) {
        (Page::Recent, Some(i)) => p.recent.get(i) == Some(&p.current),
        (Page::Liked, Some(i)) => p.prefs.liked.get(i) == Some(&p.current),
        _ => true,
    } && p.source == page;
    let small = matches!(slot, Slot::Shortcut(_));
    let (d, bottom, travel) = if small { (32., 8., 6.) } else { (48., 8., 10.) };
    clickable(
        "card-play",
        if current {
            Cmd::Toggle
        } else {
            Cmd::PlayFrom(page, index)
        },
        cx,
    )
    .absolute()
    .size(px(d))
    .justify_center()
    .rounded_full()
    .shadow_md()
    .bg(rgb(GREEN))
    .hover(|s| s.bg(rgb(0x3cea77)))
    .right(px(8.))
    .bottom(px(bottom - (1. - amount) * travel))
    .opacity(amount)
    .debug_selector(move || match slot {
        Slot::Shelf(r, i) => format!("play-shelf-{r}-{i}"),
        Slot::Feature(i) => format!("play-feature-{i}"),
        Slot::Tile(i) => format!("play-tile-{i}"),
        Slot::Shortcut(i) => format!("play-quick-{i}"),
    })
    .child(icon(
        if current && p.playing {
            "pause"
        } else {
            "play"
        },
        d * 0.46,
        SIDE,
    ))
}

impl Spot {
    fn header(&self, width: f32, window: &Window, cx: &Cx) -> Div {
        let user = self
            .live
            .as_ref()
            .map(|l| l.profile.as_str())
            .unwrap_or(tr::demo());
        let focused = self.search.focus_handle(cx).is_focused(window);
        let collapsed = width < 900. && !focused && self.search.read(cx).content.is_empty();
        let browsing = matches!(self.page, Page::Browse(_));
        let search = row()
            .id("search")
            .debug_selector(|| "search".into())
            .h(px(NAV_BUTTON))
            .w(px(if collapsed {
                NAV_BUTTON
            } else {
                search_width(width)
            }))
            .flex_none()
            .rounded_full()
            .bg(rgb(MENU))
            .border_2()
            .border_color(if focused { rgb(INK) } else { rgba(0) })
            .hover(move |e| {
                e.bg(rgb(0x2a2a2a))
                    .border_color(rgb(if focused { INK } else { 0x444444 }))
            })
            .on_click(cx.listener(|s, _, w, cx| {
                s.search.focus_handle(cx).focus(w);
                cx.stop_propagation();
                cx.notify();
            }))
            .when(collapsed, |s| s.justify_center().cursor_pointer())
            .when(!collapsed, |s| s.pl(px(10.)).pr(px(10.)).gap(px(10.)))
            .child(icon("search", 24., if focused { INK } else { SUB }));
        let search = search.when(!collapsed, |s| {
            s.child(div().h_full().min_w_0().flex_1().child(self.search.clone()))
                .when(!self.search.read(cx).content.is_empty(), |el| {
                    el.child(
                        button("clear-search", "close", 24., SUB, Cmd::ClearQuery, cx)
                            .debug_selector(|| "clear-search".into()),
                    )
                })
                .child(div().w(px(1.)).h(px(24.)).bg(rgb(0x737373)))
                .child(
                    button(
                        "browse",
                        if browsing { "browse-active" } else { "browse" },
                        24.,
                        if browsing { INK } else { SUB },
                        Cmd::Go(Page::Browse(None)),
                        cx,
                    )
                    .debug_selector(|| "browse".into())
                    .tooltip(|_, cx| cx.new(|_| Tip(tr::browse_all())).into()),
                )
        });
        row()
            .h(px(BAR))
            .w_full()
            .flex_none()
            .px(px(8.))
            .gap(px(NAV_GAP))
            .child(
                row()
                    .when(collapsed, |s| s.w(px(120.)))
                    .when(!collapsed, |s| s.flex_1())
                    .child(
                        clickable("brand", Cmd::Go(Page::Home), cx)
                            .ml(px(12.))
                            .mr(px(16.))
                            .child(icon("Spotvoreny-Mark-White.svg", intro::ICON, INK)),
                    )
                    .child(button(
                        "back",
                        "left",
                        27.,
                        if self.back.is_empty() { 0x393939 } else { SUB },
                        Cmd::History(false),
                        cx,
                    ))
                    .child(button(
                        "forward",
                        "right",
                        27.,
                        if self.forward.is_empty() {
                            0x393939
                        } else {
                            SUB
                        },
                        Cmd::History(true),
                        cx,
                    )),
            )
            .child(
                clickable("home", Cmd::Go(Page::Home), cx)
                    .debug_selector(|| "home".into())
                    .tooltip(|_, cx| cx.new(|_| Tip(tr::home())).into())
                    .rounded_full()
                    .size(px(NAV_BUTTON))
                    .flex_none()
                    .justify_center()
                    .bg(rgb(MENU))
                    .hover(|e| e.bg(rgb(0x333333)))
                    .child(icon(
                        if self.page == Page::Home {
                            "home-active"
                        } else {
                            "home"
                        },
                        24.,
                        if self.page == Page::Home { INK } else { SUB },
                    )),
            )
            .child(search)
            .child(
                row()
                    .flex_1()
                    .gap(px(8.))
                    .justify_end()
                    .child(
                        button("history", "history", 20., SUB, Cmd::Go(Page::Recent), cx)
                            .tooltip(|_, cx| cx.new(|_| Tip(tr::recently_played())).into()),
                    )
                    .child(
                        clickable("settings", Cmd::Open(Popup::Profile), cx)
                            .debug_selector(|| "profile".into())
                            .tooltip(|_, cx| cx.new(|_| Tip(tr::profile())).into())
                            .size(px(NAV_BUTTON))
                            .justify_center()
                            .rounded_full()
                            .bg(rgb(MENU))
                            .hover(|s| s.bg(rgb(0x2a2a2a)))
                            .when(user.is_empty(), |s| s.child(icon("settings", 20., SUB)))
                            .when(!user.is_empty(), |s| {
                                let image = self.live.as_ref().map_or("", |l| l.avatar.as_str());
                                s.child(avatar(user, image, 32.))
                            }),
                    ),
            )
    }
    fn library_pending(&self) -> bool {
        // Liked Songs and Saved Episodes exist before any library data arrives.
        self.library_order.len() <= 1 + usize::from(self.player.catalog.episodes.is_some())
            && (self.player.catalog.saved.busy
                || self.live.as_ref().is_some_and(|l| l.loading_library))
    }
    fn filtered_pending(&self) -> bool {
        let c = &self.player.catalog;
        if self.library_filter == LibraryFilter::Podcasts {
            return c.shows.busy && c.shows.ids.is_empty();
        }
        self.filtered_library.is_empty()
            && (c.saved.busy
                || match self.library_filter {
                    LibraryFilter::Albums | LibraryFilter::Singles => c.albums.busy,
                    LibraryFilter::Artists => c.artists.busy,
                    _ => self.library_pending(),
                })
            || self.library_filter == LibraryFilter::All && self.library_pending()
    }
    fn playlist_description(&self, page: Page) -> Option<&str> {
        let text = match page {
            Page::List(i) => {
                let list = self.player.prefs.playlists.get(i)?;
                if list.description.trim().is_empty() {
                    let n = self
                        .player
                        .catalog
                        .entries
                        .iter()
                        .position(|e| e.item.uri == list.uri)?;
                    return self.playlist_description(Page::Media(n));
                }
                &list.description
            }
            Page::Media(n) => {
                let catalog = &self.player.catalog;
                let item = &catalog.entries.get(n)?.item;
                if item.kind == Kind::Show {
                    return Some(catalog.entries[n].details.bio.trim());
                }
                if item.kind != Kind::Playlist
                    || catalog.owners.get(&n) == Some(&item.subtitle)
                    || item.subtitle == item.kind.title()
                {
                    return None;
                }
                &item.subtitle
            }
            _ => return None,
        };
        let text = text.trim();
        (!text.is_empty()).then_some(text)
    }

    fn description_link(&self, width: f32, window: &Window, cx: &Cx) -> Option<Stateful<Div>> {
        let text = self.playlist_description(self.page)?;
        Some(
            clickable(
                "playlist-description",
                Cmd::Open(Popup::Description(self.page)),
                cx,
            )
            .debug_selector(|| "playlist-description".into())
            .max_w_full()
            .overflow_hidden()
            .flex_none()
            .child(text_link(
                single_line(text, width - 2., 14., window),
                14.,
                0xd5d5d5,
            )),
        )
    }
    fn hero(
        &self,
        width: f32,
        layout: &MediaLayout,
        color: u32,
        dark: u32,
        window: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let d = layout.art;
        let name = self.page_title(self.page);
        let profile = self
            .live
            .as_ref()
            .map(|l| l.profile.as_str())
            .unwrap_or(tr::demo());
        let mine = !profile.is_empty()
            && (self.page == Page::Liked
                || matches!(self.page, Page::List(_))
                    && self
                        .live
                        .as_ref()
                        .is_none_or(|l| l.owned(&self.player, self.page)));
        let (cover, owner, kind) = match self.page {
            Page::Liked => (liked_cover(d), profile, tr::playlist()),
            Page::List(i) => {
                let pl = &self.player.prefs.playlists[i];
                (
                    artwork(&pl.image, pl.art, d, self.live.is_some()),
                    if mine && (self.live.is_some() || pl.owner.is_empty()) {
                        profile
                    } else {
                        &pl.owner
                    },
                    if pl.public == Some(true) {
                        tr::public_playlist()
                    } else {
                        tr::playlist()
                    },
                )
            }
            _ => (
                row()
                    .size(px(d))
                    .bg(rgb(0x303030))
                    .justify_center()
                    .child(icon("history", d * 0.4, INK)),
                profile,
                tr::library(),
            ),
        };
        let saves = match self.page {
            Page::List(i) => self.player.prefs.playlists[i].saves,
            _ => None,
        };
        let inset = layout.pad;
        let text_width = width - d - 3. * inset;
        let description = self.description_link(text_width, window, cx);
        let title = page_heading(
            name,
            text_width,
            layout.title_size(width, description.is_some()),
            window,
        );
        row()
            .relative()
            .w_full()
            .h(px(layout.hero))
            .items_end()
            .px(px(inset))
            .pb(px(inset))
            .gap(px(inset))
            .child(gradient(180., color, dark))
            .child(
                div()
                    .shadow_lg()
                    .flex_none()
                    .debug_selector(|| "playlist-square".into())
                    .child(cover),
            )
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(5.))
                    .child(label(kind, 14., INK))
                    .child(title.mb(px(2.)))
                    .children(description)
                    .child(
                        self.playlist_facts(
                            PlaylistFacts {
                                owner,
                                mine: mine && (self.live.is_some() || owner == profile),
                                saves,
                                tracks: (!self.rows.is_empty() || self.table_len() == 0)
                                    .then_some(self.rows.len()),
                                seconds: Some(self.total_ms / 1_000),
                            },
                            text_width,
                            window,
                            cx,
                        ),
                    ),
            )
    }
    fn shuffle_button(&self, toolbar: bool, cx: &Cx) -> Stateful<Div> {
        let p = &self.player;
        let page = if toolbar { self.page } else { p.source };
        let (id, cmd, size) = if toolbar {
            ("mix", Cmd::ListShuffle, 30.)
        } else {
            ("shuffle", Cmd::Shuffle, 18.)
        };
        let live = self.live.as_ref();
        let enhanced = live.is_some_and(|l| l.smart.enhanced(p, page));
        let busy = live.is_some_and(|l| l.smart.loading(p, page));
        let active = live.is_some_and(|l| l.smart.order(p, page).is_some())
            || (p.shuffle && (page == p.source || !live.is_some_and(|l| l.owned(p, page))));
        button(
            id,
            if busy { "more" } else { "shuffle" },
            size,
            if active || busy { GREEN } else { SUB },
            cmd,
            cx,
        )
        .relative()
        .debug_selector(move || id.into())
        .when(active, |s| s.child(active_dot()))
        .when(enhanced, |s| {
            s.child(bold("✦", 13., GREEN).absolute().top(px(-3.)).right_0())
        })
        .when(busy || enhanced, |s| {
            s.tooltip(|_, cx| cx.new(|_| Tip("Smart Shuffle")).into())
        })
    }
    fn toolbar(&self, width: f32, layout: &MediaLayout, cx: &Cx) -> Div {
        let active = self.player.playing && self.player.source == self.page;
        let media = if let Page::Media(n) = self.page {
            Some(n)
        } else {
            None
        };
        let preview = matches!(self.page, Page::List(_) | Page::Media(_))
            && !self.rows.is_empty()
            && (width >= 470. || !self.filter_open);
        row()
            .h(px(layout.toolbar))
            .px(px(layout.pad))
            .gap(px(if width < 520. || self.filter_open && width < 625. {
                8.
            } else {
                layout.pad
            }))
            .w_full()
            .child(play("start", active, true, cx).size(px(layout.play)))
            .when(preview, |s| s.child(self.track_preview_button(cx)))
            .when(
                !self.live.as_ref().is_some_and(live::Live::dj_active),
                |s| s.child(self.shuffle_button(true, cx)),
            )
            .when_some(media, |s, n| {
                s.when_some(self.player.playlist_saved(n), |el, saved| {
                    el.child(playlist_button(
                        n,
                        saved,
                        self.player.catalog.entries[n].details.saving,
                        cx,
                    ))
                })
            })
            .when(
                media.is_none() && Link::Page(self.page).available(&self.player),
                |s| s.child(share_button("share-list", Link::Page(self.page), SUB, cx)),
            )
            .child(
                button(
                    "list-options",
                    "more",
                    28.,
                    SUB,
                    Cmd::Open(if media.is_some() {
                        Popup::Media(self.page)
                    } else {
                        Popup::List
                    }),
                    cx,
                )
                .debug_selector(|| "list-options".into()),
            )
            .child(space())
            .when(self.filter_open, |s| {
                s.child(
                    div()
                        .h(px(33.))
                        .min_w_0()
                        .w(px((width * 0.23).min(210.)))
                        .bg(rgb(0x292929))
                        .rounded(px(4.))
                        .px(px(7.))
                        .debug_selector(|| "playlist-input".into())
                        .child(self.filter.clone()),
                )
            })
            .child(
                button("filter", "search", 18., SUB, Cmd::Filter, cx)
                    .debug_selector(|| "playlist-filter".into()),
            )
            .child(
                action("sort", Cmd::Open(Popup::Sort), cx)
                    .debug_selector(|| "sort".into())
                    .gap(px(8.))
                    .h(px(32.))
                    .pr(px(6.))
                    .when(
                        (width >= 550. || self.page == Page::Liked) && !self.filter_open,
                        |s| {
                            s.child(
                                label(self.sort.name(), 14., SUB)
                                    .max_w(px((width * 0.22).min(180.))),
                            )
                        },
                    )
                    .child(icon("list", 19., SUB)),
            )
    }
    fn profile(&mut self, width: f32, h: f32, window: &mut Window, cx: &mut Cx) -> Div {
        let catalog = &self.player.catalog;
        let (target, data, info, fallback_name, fallback_photo) = if let Page::Media(n) = self.page
        {
            let entry = &catalog.entries[n];
            (
                Target::Detail(n),
                &entry.data,
                entry.details.public_profile.as_deref(),
                &entry.item.name,
                &entry.item.image,
            )
        } else {
            let l = self.live.as_ref().expect("signed-in profile");
            (
                Target::Profile,
                &catalog.profile,
                catalog.profile_info.as_ref(),
                &l.profile,
                &l.avatar,
            )
        };
        let link = Link::Page(self.page);
        let name = info
            .map(|p| &p.name)
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback_name);
        let photo = info
            .map(|p| &p.photo)
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback_photo);
        let layout = MediaLayout::new(width, h);
        let header = layout.hero;
        let pad = layout.pad;
        let tone = cover_tone(photo, 0, true, window, cx).unwrap_or(0x594e80ff);
        let dark = glow_base(tone);
        let mut stats = Vec::new();
        if let Some(info) = info {
            if info.total > 0 {
                stats.push(format!(
                    "{} · {}",
                    tr::public_playlists(),
                    tr::grouped(info.total)
                ));
            }
            if let Some(n) = info.followers {
                stats.push(tr::profile_followers(n));
            }
            if let Some(n) = info.following {
                stats.push(tr::following_count(tr::grouped(n)));
            }
        }
        let title_width = width - 3. * pad - layout.art;
        let stats = stats.join(" • ");
        let lines = if text_width(&stats, 14., window) > title_width {
            stats.split_once(" • ")
        } else {
            None
        };
        let hero = row()
            .size_full()
            .p(px(pad))
            .gap(px(pad))
            .items_end()
            .child(gradient(180., tone, dark))
            .child(profile_photo(name, photo, layout.art).shadow_lg())
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.))
                    .child(label(tr::profile(), 14., INK))
                    .child(page_heading(
                        name,
                        title_width,
                        layout.title_size(width, lines.is_some()),
                        window,
                    ))
                    .when(info.is_none() && data.busy, |el| {
                        el.child(skeleton::line(0.42, 13.))
                    })
                    .when(!stats.is_empty(), |el| {
                        let stat =
                            |text| label(single_line(text, title_width, 14., window), 14., INK);
                        if let Some((first, rest)) = lines {
                            el.child(col().child(stat(first)).child(stat(rest)))
                        } else {
                            el.child(stat(&stats))
                        }
                    }),
            );
        let order = &self.profile_order;
        let title_top = header + layout.toolbar;
        let top = title_top + 36.;
        let grid = discover::Grid::fit(width, pad);
        let cols = grid.columns;
        let stride = grid.stride;
        let size = grid.d;
        let step = stride + 49.;
        let pending = data.busy && order.is_empty();
        let m = &mut self.motion[0];
        let end = top + step * order.len().div_ceil(cols) as f32;
        let more = data.busy || data.error.is_some() || data.next.is_some();
        m.constrain(end + if more || order.is_empty() { 68. } else { 4. }, h);
        let mut v = viewport(Pane::Main, h, cx)
            .child(at(-m.y, header).child(hero))
            .child(glow_tail(header - m.y, dark))
            .child(
                at(header - m.y, layout.toolbar).child(
                    row()
                        .size_full()
                        .px(px(pad))
                        .gap(px(12.))
                        .when(self.page == Page::Profile, |el| {
                            el.child(
                                button(
                                    "profile-preferences",
                                    "settings",
                                    24.,
                                    SUB,
                                    Cmd::Go(Page::Settings),
                                    cx,
                                )
                                .debug_selector(|| "profile-preferences".into())
                                .tooltip(|_, cx| cx.new(|_| Tip(tr::settings())).into()),
                            )
                        })
                        .when(link.available(&self.player), |el| {
                            el.child(share_button("share-profile", link, SUB, cx))
                                .child(space())
                                .child(pill(
                                    "open-profile",
                                    tr::open_in_spotify(),
                                    false,
                                    Cmd::OpenSpotify(link),
                                    cx,
                                ))
                        }),
                ),
            )
            .when(!order.is_empty() || pending, |el| {
                el.child(at(title_top - m.y, 36.).px(px(pad)).child(bold(
                    tr::public_playlists(),
                    24.,
                    INK,
                )))
            });
        if pending {
            for i in order.len()..cols * 2 {
                v = v.child(
                    at(top - m.y + (i / cols) as f32 * step + 12., step)
                        .pl(px(pad + (i % cols) as f32 * stride))
                        .child(skeleton::card(size, false)),
                );
            }
        }
        if self.live.as_ref().is_some_and(|l| !l.metadata_ready) {
            v = v.child(
                at(top - m.y, 68.).child(
                    row()
                        .px(px(pad))
                        .gap(px(12.))
                        .child(label(tr::playlists_require_session(), 14., SUB).min_w_0())
                        .child(pill(
                            "profile-settings",
                            tr::settings(),
                            false,
                            Cmd::Go(Page::Settings),
                            cx,
                        )),
                ),
            );
        } else if more && !pending {
            v = v.child(discover::more(data, target, end - m.y, cx));
        } else if order.is_empty() && !pending {
            v = v.child(
                at(title_top - m.y, 68.)
                    .px(px(pad))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(bold(tr::no_public_playlists(), 20., INK)),
            );
        }
        let y = m.y;
        for r in scroll::visible(top - y, h, step, order.len().div_ceil(cols)) {
            for c in 0..cols {
                let i = r * cols + c;
                let Some(&page) = order.get(i) else {
                    break;
                };
                let (title, cover) = library_art(&self.player, page, size, self.live.is_some());
                let title = single_line(title, size, 16., window);
                let slot = Slot::Tile(i);
                let amount = self.play_motion.amount(slot);
                let command = self.card_command(Preview::Page(page), Cmd::Go(page));
                v = v.child(
                    page_menu(
                        self.play_motion
                            .watch(action(("tile", i), command, cx), slot),
                        &self.player,
                        page,
                        cx,
                    )
                    .absolute()
                    .top(px(top + step * r as f32 - y))
                    .left(px(pad - 12. + stride * c as f32))
                    .when(self.column_preview() == Some(Preview::Page(page)), |s| {
                        s.bg(rgb(LINE))
                    })
                    .debug_selector(|| match page {
                        Page::List(i) => format!("playlist-{i}"),
                        Page::Media(i) => format!("tile-pin-{i}"),
                        _ => unreachable!("profile entries are public playlists"),
                    })
                    .w(px(stride))
                    .h(px(step))
                    .flex_col()
                    .items_start()
                    .p(px(12.))
                    .gap(px(5.))
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .size(px(size))
                            .child(cover)
                            .when(amount > 0., |s| {
                                s.child(card_play(slot, amount, page, None, &self.player, cx))
                            }),
                    )
                    .child(label(title, 16., INK).w_full().hover_underline(None))
                    .child(label(tr::playlist(), 14., SUB).w_full()),
                );
            }
        }
        v.child(thumb(&self.motion[0], h, Pane::Main, cx))
    }
    fn content(&mut self, width: f32, h: f32, window: &mut Window, cx: &mut Cx) -> Div {
        if self.page == Page::Library {
            return self.sidebar(width, h, window, cx);
        }
        if self.player.catalog.profile_data(self.page).is_some() {
            return panel(width).child(self.profile(width, h, window, cx));
        }
        if self.page == Page::Home {
            return self.home(width, h, window, cx);
        }
        if let Page::Episode(id) = self.page {
            return self.episode_page(id, width, h, window, cx);
        }
        if let Page::Media(i) = self.page
            && self.player.catalog.entries[i].item.kind == Kind::Show
        {
            return self.show_page(i, width, h, window, cx);
        }
        if let Page::Media(i) | Page::About(i) = self.page {
            return self.media(i, width, h, window, cx);
        }
        if self.page == Page::Settings {
            return self.settings(width, h, window, cx);
        }
        if let Page::Browse(id) = self.page {
            return self.browse_page(id, width, h, window, cx);
        }
        if self.page == Page::Search {
            return self.search_page(width, h, window, cx);
        }
        let layout = MediaLayout::new(width, h);
        let hero = layout.hero;
        let edit = match self.page {
            Page::List(i)
                if h >= 500.
                    && self
                        .live
                        .as_ref()
                        .is_none_or(|l| l.owned(&self.player, self.page)) =>
            {
                Some(i)
            }
            _ => None,
        };
        let header = hero + layout.toolbar + if edit.is_some() { 44. } else { 0. };
        let stride = if self.player.prefs.settings.dense {
            40.
        } else {
            56.
        };
        let count = self.table_len();
        let older = self.page == Page::Recent
            && self
                .live
                .as_ref()
                .is_some_and(|l| l.recent_before.is_some());
        // Keep the manual continuation below the empty state when filtering.
        let rows_height = if older && count == 0 {
            62.
        } else {
            count as f32 * stride
        };
        let end = header + TRACK_HEADER + rows_height;
        let m = &mut self.motion[0];
        m.constrain(end + if older { 76. } else { 26. }, h);
        if std::mem::take(&mut self.reveal_selection)
            && let Some(index) = self.selected
        {
            m.show();
            m.jump(header + TRACK_HEADER + (index as f32 + 0.5) * stride - h * 0.55)
        }
        let y = m.y;
        let mut v = viewport(Pane::Main, h, cx);
        if older && let Some(l) = &mut self.live {
            if h > 0.
                && end - m.target() <= h + 4. * stride
                && !l.recent_failed
                && !self.filter_open
            {
                l.load_older_recent();
            }
            if end - y < h {
                let mut bar = row().h_full().px(px(24.)).gap(px(12.));
                if l.loading_recent {
                    bar = bar.child(skeleton::block(16.).w(px(130.)).h(px(32.)));
                } else {
                    if l.recent_failed {
                        bar = bar.child(label(tr::load_failed(), 14., SUB).min_w_0());
                    }
                    bar = bar.child(
                        pill(
                            "recent-more",
                            if l.recent_failed {
                                tr::retry()
                            } else {
                                tr::show_more()
                            },
                            false,
                            Cmd::RecentMore,
                            cx,
                        )
                        .debug_selector(|| "recent-more".into()),
                    );
                }
                v = v.child(at(end - y, 68.).child(bar));
            }
        }
        let color = match self.page {
            Page::List(i) => {
                let pl = &self.player.prefs.playlists[i];
                cover_tone(&pl.image, pl.art, self.live.is_some(), window, cx).unwrap_or(0x354968ff)
            }
            Page::Liked => 0x533ba0ff,
            Page::Recent => 0x22615bff,
            _ => 0x354968ff,
        };
        let dark = if matches!(self.page, Page::List(_)) {
            playlist_base(color)
        } else {
            glow_base(color)
        };
        if y < hero + GLOW_HEIGHT {
            v = v.child(glow_tail(hero - y, dark));
        }
        if y < hero + layout.toolbar {
            v = v
                .child(
                    page_menu(
                        at(-y, hero).id("playlist-header"),
                        &self.player,
                        self.page,
                        cx,
                    )
                    .child(self.hero(width, &layout, color, dark, window, cx)),
                )
                .child(at(hero - y, layout.toolbar).child(self.toolbar(width, &layout, cx)))
        }
        if let Some(i) = edit
            && y < header
        {
            v = v.child(
                at(header - 44. - y, 44.).child(
                    row()
                        .size_full()
                        .px(px(layout.pad))
                        .gap(px(8.))
                        .child(playlist_action(
                            "playlist-columns",
                            "list",
                            tr::columns(),
                            Popup::Columns,
                            cx,
                        ))
                        .child(playlist_action(
                            "rename-playlist",
                            "pencil",
                            tr::rename(),
                            Popup::Edit(Some(i)),
                            cx,
                        )),
                ),
            );
        }
        panel(width).child(
            v.child(self.table(width, h, header - y, stride, window, cx))
                .children(self.pinned_playlist(width, hero - y, dark, window, cx))
                .child(thumb(&self.motion[0], h, Pane::Main, cx)),
        )
    }

    fn popular_artist(&self) -> Option<&catalog::Details> {
        let (Page::Media(n) | Page::About(n)) = self.page else {
            return None;
        };
        let entry = &self.player.catalog.entries[n];
        (entry.item.kind == Kind::Artist).then_some(&entry.details)
    }

    fn table_len(&self) -> usize {
        // Only limit the rows we paint. Playback still gets the entire top ten.
        if !self.rows.is_empty() {
            return match self.popular_artist() {
                Some(detail) if !detail.popular_expanded => self.rows.len().min(POPULAR_PREVIEW),
                _ => self.rows.len(),
            };
        }
        let p = &self.player;
        let loading = match self.page {
            Page::Media(n) => p.catalog.entries[n].data.busy,
            page => self.live.as_ref().is_some_and(|l| match page {
                Page::Liked => l.loading_liked,
                Page::Recent => l.loading_recent,
                Page::List(i) => l.loading_list.as_deref().is_some_and(|id| {
                    p.prefs
                        .playlists
                        .get(i)
                        .is_some_and(|pl| pl.uri.strip_prefix("spotify:playlist:") == Some(id))
                }),
                _ => false,
            }),
        };
        if !loading {
            return 0;
        }
        // Artist releases can arrive before tracks. Keep their tabs visible.
        if self.popular_artist().is_some() {
            2
        } else {
            6
        }
    }
    fn table(
        &self,
        width: f32,
        h: f32,
        start: f32,
        stride: f32,
        window: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let p = &self.player;
        let dense = p.prefs.settings.dense;
        let episodes = (self.page == Page::Search && self.find.tab == search::Tab::Episodes)
            || matches!(self.page,Page::Media(n) if p.catalog.entries[n].item.kind==Kind::Show);
        let popular = self.popular_artist().is_some();
        let inset = content_inset(width);
        let pad = inset + 10.;
        let playlist = if let Page::Media(n) = self.page {
            self.player.catalog.entries[n].details.playlist.as_deref()
        } else {
            None
        };
        let pin = self.playlist_pin_height();
        let hide = playlist.is_some_and(|p| p.personalized);
        let show_people = self.has_contributors() && !p.prefs.settings.hide_contributors;
        let gap = if show_people && width < 525. { 7. } else { 14. };
        let hide_width = if hide { 12. + gap } else { 0. };
        let rows_start = start + if popular { 0. } else { TRACK_HEADER };
        let album =
            matches!(self.page, Page::Media(i) if p.catalog.entries[i].item.kind == Kind::Album);
        let editable = self.customizable();
        let layout = if editable {
            let mut columns = p.prefs.settings.columns.clone();
            columns.0.retain(|c| *c != mix::Column::AddedBy);
            if self.spotify_playlist() {
                columns.0.retain(|c| *c != mix::Column::Added);
            }
            if show_people {
                columns.0.push(mix::Column::AddedBy);
            }
            columns::Layout::new(width - hide_width, &columns)
        } else {
            let column = if popular || album {
                mix::Column::Plays
            } else {
                mix::Column::Album
            };
            columns::Layout::new(width, &mix::Columns(vec![column, mix::Column::Duration]))
        };
        let plays = layout.plays_width > 0.;
        let compact = layout.stacked;
        let plays_width = if popular && !compact {
            // Keep plays near 62% after reserving save, duration and menu.
            (width * 0.38 - pad - 2. * 32. - 45. - 3. * gap).max(layout.plays_width)
        } else {
            layout.plays_width
        };
        let plays_pad = (plays_width - 136.).clamp(0., 24.);
        let plays_size = if compact { 12. } else { 14. };
        let duration_width = if compact { plays_width } else { 45. };
        let count = self.table_len();
        // Keep the sticky header, number and hover target aligned across the whole list.
        let digits = count.max(1).ilog10() + 1;
        let number_width = px((digits as f32 * 10.).max(26.));
        let base = || row().w_full().px(px(10.)).gap(px(gap)).flex_none();
        let cover_size = if album {
            0.
        } else if dense {
            29.
        } else {
            40.
        };
        let mut table = div().absolute().inset_0();
        if self.rows.is_empty() && count > 0 {
            table = table.debug_selector(|| "loading-tracks".into());
            for i in scroll::visible(rows_start, h, stride, count) {
                table = table.child(
                    at(rows_start + i as f32 * stride, stride)
                        .px(px(inset))
                        .child(
                            base()
                                .child(skeleton::block(4.).w(px(10.)).h(px(9.)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .h_full()
                                        .child(skeleton::track(i, cover_size)),
                                )
                                .children(layout.cells.iter().map(|&(_, w)| {
                                    div().w(px(w)).flex_none().child(skeleton::line(0.65, 11.))
                                }))
                                .when(plays && !compact, |s| {
                                    s.child(
                                        div().w(px(plays_width)).child(skeleton::line(0.65, 10.)),
                                    )
                                })
                                .child(div().w(px(32.)).flex_none())
                                .when(layout.duration, |s| {
                                    s.child(
                                        skeleton::block(4.)
                                            .w(px(duration_width))
                                            .h(px(10.))
                                            .flex_none(),
                                    )
                                })
                                .child(div().w(px(32.)).flex_none()),
                        ),
                );
            }
        } else if self.rows.is_empty() && !popular {
            let status = tr::tracks_not_found();
            table = table.child(at(start + 72., 34.).child(label(status, 15., SUB).text_center()))
        }
        // The sticky column header occludes the first 45 pixels once pinned.
        let top = if !popular && start < pin {
            pin + 45.
        } else {
            0.
        };
        let visible_count = count.min(self.rows.len());
        let rows = scroll::visible(rows_start - top, h - top, stride, visible_count);
        if editable {
            self.load_columns(&layout.cells, rows.clone());
            if self.has_contributors() {
                self.load_contributors(if show_people { rows.clone() } else { 0..0 });
            }
        }
        // The song is the only flexible cell. Each fixed sibling also consumes a gap.
        let song_width = width
            - hide_width
            - 2. * pad
            - f32::from(number_width)
            - gap
            - 2. * (32. + gap)
            - layout.cells.iter().map(|(_, w)| w + gap).sum::<f32>()
            - if plays && !compact {
                plays_width + gap
            } else {
                0.
            }
            - if layout.duration {
                duration_width + gap
            } else {
                0.
            };
        for i in scroll::adjacent(rows.clone(), visible_count).filter(|_| cover_size > 0.) {
            let url = track_image(&p.tracks[self.rows[i]], cover_size);
            if !url.is_empty() {
                let key = (art_resource(url), thumb_edge(cover_size, window));
                assets::thumbnail(window, &key, cx);
            }
        }
        for index in rows {
            let id = self.rows[index];
            let t = &p.tracks[id];
            let active = p.current == id && !t.unavailable();
            let cmd = if active && p.source == self.page {
                Cmd::Toggle
            } else {
                Cmd::Choose(index)
            };
            let suggested = self
                .live
                .as_ref()
                .is_some_and(|l| l.smart.suggested(p, self.page, id));
            let number = row()
                .when(!t.unavailable(), |s| {
                    s.group_hover("track-row", |s| s.opacity(0.))
                })
                .justify_center()
                .w(number_width)
                .flex_none()
                .when(active && p.playing, |s| s.child(icon("eq", 18., GREEN)))
                .when(suggested && !(active && p.playing), |s| {
                    s.child(
                        bold("✦", 18., GREEN)
                            .debug_selector(move || format!("smart-track-{index}")),
                    )
                })
                .when(!suggested && !(active && p.playing), |s| {
                    s.child(
                        label(
                            (index + 1).to_string(),
                            if dense { 14. } else { 16. },
                            if active { GREEN } else { SUB },
                        )
                        .flex_none()
                        .debug_selector(move || format!("track-number-{index}")),
                    )
                });
            let play_count = || {
                let value = p.catalog.plays.get(&t.uri).copied();
                let cell = row()
                    .w(px(plays_width))
                    .flex_none()
                    .justify_end()
                    .pr(px(plays_pad))
                    .overflow_hidden()
                    .debug_selector(move || format!("track-plays-{index}"));
                if value.is_none()
                    && matches!(self.page, Page::Media(n) if p.catalog.entries[n].data.busy)
                {
                    cell.child(skeleton::block(4.).w(px(76.)).h(px(10.)))
                } else {
                    let full = tr::play_count(value);
                    let shown = single_line(&full, plays_width - plays_pad, plays_size, window);
                    let shortened = shown != full;
                    cell.child(
                        line_label(shown, plays_size, SUB)
                            .id("play-count")
                            .debug_selector(move || format!("track-plays-text-{index}"))
                            .when(shortened, |s| full_text_tip(s, &full)),
                    )
                }
            };
            let tr = base()
                .id(("track", index))
                .h(px(stride))
                .rounded(px(4.))
                .group("track-row")
                .when(self.selected == Some(index), |s| s.bg(rgba(0xffffff31)))
                .hover(|s| s.bg(rgba(0xffffff1a)))
                .debug_selector(|| format!("track-{id}"))
                .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                    s.queue_selection = None;
                    s.navigation.preview = None;
                    s.selected = Some(index);
                    s.focus.focus(w);
                    if e.click_count() == 2 {
                        s.dispatch(cmd, w, cx)
                    }
                    cx.notify()
                }))
                .map(|el| track_menu(el, id, cx))
                .child(
                    row()
                        .relative()
                        .w(number_width)
                        .h_full()
                        .flex_none()
                        .justify_center()
                        .child(number)
                        .when(!t.unavailable(), |s| {
                            s.child(
                                clickable(("row-play", index), cmd, cx)
                                    .absolute()
                                    .inset_0()
                                    .justify_center()
                                    .debug_selector(|| format!("row-play-{index}"))
                                    .opacity(0.)
                                    .group_hover("track-row", |s| s.opacity(1.))
                                    .child(icon(
                                        if active && p.source == self.page && p.playing {
                                            "pause"
                                        } else {
                                            "play"
                                        },
                                        17.,
                                        INK,
                                    )),
                            )
                        }),
                )
                .child(song(
                    t,
                    cover_size,
                    active,
                    dense,
                    Some((id, cx)),
                    song_width,
                    window,
                ))
                .children(layout.cells.iter().map(|&(column, album_width)| {
                    if column == mix::Column::AddedBy {
                        return self.contributor_cell(index, album_width, window);
                    }
                    if column != mix::Column::Album {
                        return self.column_value(column, t, album_width, index);
                    }
                    let text = single_line(&t.album, album_width - 2., 14., window);
                    row()
                        .w(px(album_width))
                        .flex_none()
                        .overflow_hidden()
                        .when(t.uri.starts_with("spotify:episode:"), |el| {
                            el.child(label(text.clone(), 14., SUB))
                        })
                        .when(
                            !t.uri.starts_with("spotify:episode:") && !text.is_empty(),
                            |el| {
                                el.child(
                                    clickable(
                                        ("row-album", index),
                                        Cmd::Visit(id, Destination::Album),
                                        cx,
                                    )
                                    .debug_selector(move || format!("row-album-{index}"))
                                    .when(text != t.album, |el| full_text_tip(el, &t.album))
                                    .max_w_full()
                                    .child(text_link(text, 14., SUB)),
                                )
                            },
                        )
                }))
                .when(plays && !compact, |s| s.child(play_count()))
                .when(hide, |s| {
                    s.child(
                        clickable(("hide-track", index), Cmd::HideInPlaylist(id), cx)
                            .debug_selector(move || format!("hide-track-{index}"))
                            .w(px(12.))
                            .h(px(32.))
                            .flex_none()
                            .justify_center()
                            .opacity(0.)
                            .group_hover("track-row", |el| el.opacity(1.))
                            .tooltip(|_, cx| cx.new(|_| Tip(tr::hide_in_playlist())).into())
                            .child(icon("close", 16., SUB)),
                    )
                })
                .when(!t.uri.starts_with("spotify:episode:"), |s| {
                    let liked = self.likes.contains(&id);
                    s.child(
                        heart(id, liked, cx).when(!liked || self.page == Page::Liked, |s| {
                            s.opacity(0.).group_hover("track-row", |s| s.opacity(1.))
                        }),
                    )
                })
                .when(t.uri.starts_with("spotify:episode:"), |s| {
                    let liked = self.likes.contains(&id);
                    s.child(episodes::save(id, liked, cx).when(!liked, |s| {
                        s.opacity(0.).group_hover("track-row", |s| s.opacity(1.))
                    }))
                })
                .when(layout.duration, |s| {
                    s.child(
                        col()
                            .debug_selector(move || format!("track-duration-{index}"))
                            .w(px(duration_width))
                            .flex_none()
                            .items_end()
                            .child(label(t.display_duration(), 14., SUB))
                            .when(t.uri.starts_with("spotify:episode:"), |s| {
                                s.children(episodes::progress(t, active.then_some(p.position)))
                            })
                            .when(compact, |s| s.child(play_count())),
                    )
                })
                .child(
                    button("more", "more", 19., INK, Cmd::Open(Popup::Track(id)), cx)
                        .debug_selector(move || format!("track-menu-{index}"))
                        .opacity(0.)
                        .group_hover("track-row", |s| s.opacity(1.)),
                );
            table = table.child(
                at(rows_start + index as f32 * stride, stride)
                    .px(px(inset))
                    .child(tr),
            );
        }
        let divider = || {
            div()
                .absolute()
                .left_0()
                .h(px(16.))
                .w(px(1.))
                .bg(rgb(0x606060))
                .opacity(0.)
                .group_hover("table-heading", |s| s.opacity(1.))
        };
        let mut heading = |sort: Sort| {
            let duration = sort == Sort::Duration;
            let count = sort == Sort::Plays;
            let avatars = sort == Sort::AddedBy
                && layout
                    .cells
                    .iter()
                    .any(|&(c, w)| c == mix::Column::AddedBy && w <= 46.);
            let name = if episodes && sort == Sort::Album {
                tr::release_date()
            } else if sort == Sort::Date
                && layout.cells.iter().any(|&(column, w)| {
                    column == mix::Column::Added && w < if self.sort == sort { 124. } else { 108. }
                })
            {
                tr::added_column()
            } else {
                sort.name()
            };
            let active = self.sort == sort;
            let down = sort.descending(self.desc);
            let arrow = if down { "▼" } else { "▲" };
            // Text runs need their foreground before layout, just like HoverLabel.
            let hover = window.use_keyed_state(("sort-hover", sort as usize), cx, |_, _| false);
            let highlighted = *hover.read(cx);
            let color = if highlighted { INK } else { SUB };
            let target = clickable(sort.name(), Cmd::Sort(sort), cx)
                .debug_selector(move || format!("column-{sort:?}"))
                .gap(px(4.))
                .min_w_0()
                .overflow_hidden()
                .when(duration, |s| s.child(icon("time", 16., color)))
                .when(avatars, |s| {
                    full_text_tip(s.child(icon("artist", 16., color)), name)
                })
                .when(count, |s| {
                    let arrow_width = if active {
                        text_width(arrow, 10., window).ceil() + 4.
                    } else {
                        0.
                    };
                    let room = plays_width - plays_pad - arrow_width;
                    let shown = single_line(name, room, plays_size, window);
                    let shortened = shown != name;
                    s.when(shortened, |s| full_text_tip(s, name)).child(
                        line_label(shown, plays_size, color)
                            .min_w_0()
                            .debug_selector(|| "column-Plays-text".into())
                            .when(highlighted, |el| {
                                el.debug_selector(|| "highlighted-sort".into())
                            }),
                    )
                })
                .when(!duration && !avatars && !count, |s| {
                    s.child(label(name, 14., color).min_w_0().when(highlighted, |el| {
                        el.debug_selector(|| "highlighted-sort".into())
                    }))
                })
                .when(active, |s| s.child(label(arrow, 10., GREEN).flex_none()))
                .on_hover(move |on, _, cx| {
                    hover.update(cx, |value, cx| {
                        *value = *on;
                        cx.notify();
                    })
                });
            row()
                .debug_selector(move || format!("column-cell-{sort:?}"))
                .relative()
                .h_full()
                .min_w_0()
                .when(
                    !popular && !compact && !matches!(sort, Sort::Title | Sort::Artist),
                    |s| s.child(divider()),
                )
                .when(duration, |s| {
                    s.justify_center().when(!compact, |s| s.pl(px(20.)))
                })
                .when(!duration, |s| s.px(px(gap / 2.)))
                .when(count, |s| s.justify_end().pr(px(gap / 2. + plays_pad)))
                .child(target.when(!compact && !popular, |v| v.mb(px(8.))))
        };
        if popular {
            // Share the Popular row so long translations stay clear of the sort target.
            let after = pad + 32. + gap + if compact { 0. } else { 32. + 45. + 2. * gap };
            let right = if count > 0 { after - gap / 2. } else { inset };
            let sort =
                (count > 0).then(|| heading(Sort::Plays).w(px(plays_width + gap)).flex_none());
            let room = width - inset - right - if count > 0 { plays_width + gap } else { 0. };
            let title = single_line_weight(tr::popular(), room, 24., FontWeight::BOLD, window);
            return table.child(
                at(start - 48., 38.)
                    .flex()
                    .pl(px(inset))
                    .pr(px(right))
                    .child(
                        line_label(title, 24., INK)
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::BOLD)
                            .debug_selector(|| "popular-heading".into()),
                    )
                    .children(sort),
            );
        }
        // Half-gaps align the labels with the track values without enlarging the targets.
        let head = row()
            .group("table-heading")
            .w_full()
            .h_full()
            .relative()
            // Keep the whole header as a scroll target, including the space below its rule.
            .child(at(if compact { 44. } else { 36. }, 1.).bg(rgba(0xffffff1a)))
            .child(
                label("#", 14., SUB)
                    .when(!compact, |v| v.mb(px(8.)))
                    .w(number_width)
                    .ml(px(10.))
                    .mr(px(gap / 2.))
                    .text_center()
                    .flex_none(),
            )
            .child(
                heading(if self.sort == Sort::Artist {
                    Sort::Artist
                } else {
                    Sort::Title
                })
                .flex_1(),
            )
            .children(layout.cells.iter().map(|&(c, w)| {
                if let Some(sort) = c.sort() {
                    heading(sort).w(px(w + gap)).flex_none().into_any_element()
                } else {
                    row()
                        .relative()
                        .debug_selector(|| "column-Waveform".into())
                        .child(divider())
                        .w(px(w + gap))
                        .px(px(gap / 2.))
                        .flex_none()
                        .child(label(c.name(), 14., SUB).mb(px(8.)))
                        .into_any_element()
                }
            }))
            .when(plays && !compact, |s| {
                s.child(heading(Sort::Plays).w(px(plays_width + gap)).flex_none())
            })
            .child(div().w(px(32. + gap + hide_width)).flex_none())
            .when(!compact && layout.duration, |s| {
                s.child(heading(Sort::Duration).w(px(45. + gap)).flex_none())
            })
            .when(compact, |s| {
                s.child(
                    col()
                        .relative()
                        .w(px(duration_width + gap))
                        .flex_none()
                        .items_end()
                        .child(divider())
                        .child(
                            heading(Sort::Duration)
                                .h(px(22.))
                                .w(px(42.))
                                .mr(px(gap / 2.)),
                        )
                        .child(heading(Sort::Plays).h(px(20.)).w_full()),
                )
            })
            .child(
                row()
                    .w(px(42. + gap / 2.))
                    .h_full()
                    .flex_none()
                    .when(editable, |s| {
                        s.child(
                            clickable("columns", Cmd::Open(Popup::Columns), cx)
                                .debug_selector(|| "column-options".into())
                                .h_full()
                                .w(px(40.))
                                .justify_center()
                                .child(label(
                                    "▼",
                                    11.,
                                    if self.popup == Some(Popup::Columns) {
                                        INK
                                    } else {
                                        SUB
                                    },
                                )),
                        )
                        .when(self.popup != Some(Popup::Columns), |s| {
                            s.opacity(0.)
                                .group_hover("table-heading", |s| s.opacity(1.))
                        })
                    }),
            );
        let bottom = rows_start + stride * count as f32;
        table.child(
            at(start.max(pin).min(bottom - 45.), 45.)
                .px(px(inset))
                .when(start < pin, |el| el.bg(rgb(0x1f1f1f)))
                .block_mouse_except_scroll()
                .child(head),
        )
    }
    fn scroll_volume(&mut self, e: &ScrollWheelEvent, _: &mut Window, cx: &mut Cx) {
        let delta = e.delta.pixel_delta(px(36.));
        if delta.y.abs() <= delta.x.abs() || self.slider.is_some() || self.popup.is_some() {
            return;
        }
        cx.stop_propagation();
        // GPUI on Linux reports three lines per wheel notch. Match Ctrl+Up/Down
        // and accumulate fine scrolls until the device can use a whole percent.
        let change = f32::from(delta.y) * 5. / (3. * 36.);
        if self.wheel_volume_fraction * change < 0. {
            self.wheel_volume_fraction = 0.;
        }
        let total = self.wheel_volume_fraction + change;
        self.wheel_volume_fraction = total.fract();
        let current = (self.player.volume * 100.).round();
        let next = (current + total.trunc()).clamp(0., 100.);
        if next != current {
            self.volume(next / 100.);
            cx.notify();
        }
    }

    fn footer_height(&self) -> f32 {
        if self
            .live
            .as_ref()
            .is_some_and(|l| l.devices.remote.is_some())
        {
            FOOT + CONNECT_BAR
        } else {
            FOOT
        }
    }

    fn connect_bar(&self, cx: &Cx) -> Option<Div> {
        let device = self.live.as_ref()?.devices.remote.as_ref()?;
        Some(
            div()
                .flex_none()
                .w_full()
                .h(px(CONNECT_BAR + 8.))
                .px(px(8.))
                .pb(px(8.))
                .child(
                    clickable("connect-status", Cmd::Open(Popup::Device), cx)
                        .debug_selector(|| "connect-status".into())
                        .size_full()
                        .bg(rgb(GREEN))
                        .hover(|s| s.bg(rgb(0x3cea77)))
                        .justify_end()
                        .px(px(10.))
                        .gap(px(6.))
                        .child(icon(device.icon(), 15., SIDE))
                        .child(
                            bold(
                                format!("{} · {}", tr::active_device(), device.name),
                                12.,
                                SIDE,
                            )
                            .min_w_0(),
                        ),
                ),
        )
    }

    fn footer(&self, width: f32, cx: &Cx) -> Div {
        let p = &self.player;
        let t = p.track();
        let episode = t.uri.starts_with("spotify:episode:");
        let wide = width >= 980.;
        let cover = if width >= 900. { 56. } else { 48. };
        let dj = self
            .live
            .as_ref()
            .filter(|l| crate::dj::is_dj(&l.status.context));
        let speaking = dj.is_some_and(live::Live::dj_speaking);
        let transport = |id: &'static str, cmd| {
            if speaking {
                row()
                    .id(id)
                    .size(px(32.))
                    .flex_none()
                    .justify_center()
                    .child(icon(id, 18., 0x535353))
            } else {
                button(id, id, 18., SUB, cmd, cx)
            }
            .debug_selector(move || id.into())
        };
        let controls = row()
            .gap(px(if wide { 8. } else { 5. }))
            .justify_center()
            .when(episode, |s| {
                s.child(
                    button(
                        "footer-chapters",
                        "list",
                        17.,
                        SUB,
                        Cmd::Episode(p.current, podcast::Action::Chapters),
                        cx,
                    )
                    .debug_selector(|| "footer-chapters".into())
                    .tooltip(|_, cx| cx.new(|_| Tip(tr::chapters())).into())
                    .when(
                        self.live
                            .as_ref()
                            .is_none_or(|l| l.chapters(p.current).is_empty()),
                        |b| b.invisible(),
                    ),
                )
            })
            .child(if episode {
                episodes::skip(false, cx).into_any_element()
            } else if self.live.as_ref().is_some_and(live::Live::dj_active) {
                // Balance the DJ control so Play stays centered over the seek bar.
                div().size(px(32.)).flex_none().into_any_element()
            } else {
                self.shuffle_button(false, cx).into_any_element()
            })
            .child(transport("prev", Cmd::Prev).when(wide, |s| s.mr(px(8.))))
            .child(if speaking {
                row()
                    .id("play")
                    .debug_selector(|| "play".into())
                    .size(px(32.))
                    .flex_none()
                    .rounded_full()
                    .justify_center()
                    .bg(rgb(0x535353))
                    .child(icon("pause", 19., SIDE))
            } else {
                if self
                    .live
                    .as_ref()
                    .is_some_and(|l| l.status.buffering.is_some())
                {
                    clickable("play", Cmd::Toggle, cx)
                        .debug_selector(|| "play".into())
                        .size(px(32.))
                        .flex_none()
                        .rounded_full()
                        .justify_center()
                        .tooltip(|_, cx| cx.new(|_| Tip(tr::pause_buffering())).into())
                        .child(
                            skeleton::block(17.)
                                .size(px(32.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon("more", 20., INK)),
                        )
                } else {
                    play("play", p.playing, false, cx)
                        .tooltip(|_, cx| cx.new(|_| Tip(tr::play_pause())).into())
                }
            })
            .child(transport("next", Cmd::Next).when(wide, |s| s.ml(px(8.))))
            .child(if episode {
                episodes::skip(true, cx).into_any_element()
            } else if let Some(l) = dj {
                self.dj_control(l, cx).into_any_element()
            } else {
                button(
                    "repeat",
                    "repeat",
                    19.,
                    if p.repeat == Repeat::Off { SUB } else { GREEN },
                    Cmd::Repeat,
                    cx,
                )
                .relative()
                .tooltip({
                    let mode = p.repeat;
                    move |_, cx| {
                        cx.new(|_| {
                            Tip(match mode {
                                Repeat::Off => tr::repeat_all(),
                                Repeat::All => tr::repeat_one(),
                                Repeat::One => tr::repeat_off(),
                            })
                        })
                        .into()
                    }
                })
                .when(p.repeat != Repeat::Off, |s| s.child(active_dot()))
                .when(p.repeat == Repeat::One, |s| {
                    s.child(
                        bold("1", 10., GREEN)
                            .absolute()
                            .right_0()
                            .top_0()
                            .bg(rgb(SIDE)),
                    )
                })
                .into_any_element()
            });
        let controls = controls.when(episode, |s| {
            s.child(
                button(
                    "sleep-timer",
                    "time",
                    17.,
                    if self.sleep_timer.is_some() {
                        GREEN
                    } else {
                        SUB
                    },
                    Cmd::Open(Popup::SleepTimer),
                    cx,
                )
                .debug_selector(|| "sleep-timer".into())
                .tooltip(|_, cx| cx.new(|_| Tip(tr::sleep_timer())).into()),
            )
        });
        let drag = self.slider.as_ref();
        let seek = drag
            .filter(|d| d.kind == Slider::Seek)
            .map(|d| d.value)
            .unwrap_or(p.position as f32 / t.seconds.max(1) as f32)
            .clamp(0., 1.);
        let volume = drag
            .filter(|d| d.kind == Slider::Volume)
            .map(|d| d.value)
            .unwrap_or(p.volume);
        let mut clock_font = font("Inter");
        clock_font.features = FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]));
        // Reserve both clock slots even for short tracks and during scrubbing.
        let clock = |text: String| {
            label(text, 12., SUB)
                .font(clock_font.clone())
                .w(px(if episode && t.seconds >= 3600 {
                    59.
                } else {
                    46.
                }))
                .flex_none()
        };
        let duration = |secs: u32| {
            if episode {
                podcast_page::stamp(u64::from(secs) * 1000)
            } else {
                duration(secs)
            }
        };
        let elapsed = (seek * t.seconds as f32).round() as u32;
        let end = if p.prefs.settings.remaining_time {
            format!("−{}", duration(t.seconds.saturating_sub(elapsed)))
        } else {
            duration(t.seconds)
        };
        let meter = row()
            .w_full()
            .gap(px(8.))
            .child(clock(duration(elapsed)).text_right())
            .child(marked_slider(
                Slider::Seek,
                seek,
                drag.is_some_and(|d| d.kind == Slider::Seek),
                self.live
                    .as_ref()
                    .map(|l| l.chapters(p.current))
                    .unwrap_or_default(),
                t.duration_ms(),
                cx,
            ))
            .child(
                clickable("duration", Cmd::ToggleRemaining, cx)
                    .debug_selector(|| "duration".into())
                    .h(px(22.))
                    .flex_none()
                    .child(clock(end).hover(|s| s.text_color(rgb(INK)))),
            );
        let (device, color, device_icon) = if let Some(l) = &self.live {
            if let Some(d) = l
                .devices
                .remote
                .as_ref()
                .or_else(|| l.devices.list.iter().find(|d| d.active))
            {
                (d.name.as_str(), SUB, d.icon())
            } else if l.status.logged_in {
                ("Soloist", SUB, "devices")
            } else {
                (tr::devices(), SUB, "devices")
            }
        } else {
            match p.device {
                Device::Soloist => ("Soloist", SUB, "devices"),
                Device::Phone => ("iPhone", SUB, "phone"),
                Device::Offline => (tr::offline(), 0xffad73, "devices"),
            }
        };
        let right = row()
            .flex_1()
            .min_w_0()
            .justify_end()
            .when_some(self.live.as_ref(), |s, l| {
                s.child(
                    button(
                        "lyrics",
                        "lyrics",
                        18.,
                        if l.full_lyrics { GREEN } else { SUB },
                        if episode {
                            Cmd::Episode(p.current, podcast::Action::Transcript)
                        } else {
                            Cmd::Lyrics
                        },
                        cx,
                    )
                    .relative()
                    .when(l.full_lyrics, |s| s.child(active_dot()))
                    .debug_selector(|| "lyrics".into())
                    .tooltip(move |_, cx| {
                        cx.new(|_| {
                            Tip(if episode {
                                tr::transcript()
                            } else {
                                tr::lyrics()
                            })
                        })
                        .into()
                    }),
                )
            })
            .when(
                !self.live.as_ref().is_some_and(live::Live::dj_active),
                |el| {
                    el.child(
                        button(
                            "queue",
                            "queue",
                            19.,
                            if self.queue { GREEN } else { SUB },
                            Cmd::Queue,
                            cx,
                        )
                        .relative()
                        .when(self.queue, |s| s.child(active_dot()))
                        .debug_selector(|| "queue".into())
                        .tooltip(|_, cx| cx.new(|_| Tip(tr::queue())).into()),
                    )
                },
            )
            .child(full_text_tip(
                button(
                    "device",
                    device_icon,
                    19.,
                    if self.devices_open() || self.popup == Some(Popup::Device) {
                        GREEN
                    } else {
                        color
                    },
                    if self.devices_open() {
                        Cmd::CloseDevices
                    } else {
                        Cmd::Open(Popup::Device)
                    },
                    cx,
                )
                .debug_selector(|| "device".into())
                .relative()
                .when(
                    self.devices_open() || self.popup == Some(Popup::Device),
                    |s| s.child(active_dot()),
                ),
                device,
            ))
            .child(
                row()
                    .w(px(if wide { 125. } else { 78. }))
                    .when(wide, |s| s.mr(px(8.)))
                    .on_scroll_wheel(cx.listener(Self::scroll_volume))
                    .child(
                        button(
                            "mute",
                            if p.volume > 0. { "vol" } else { "mute" },
                            19.,
                            SUB,
                            Cmd::Mute,
                            cx,
                        )
                        .debug_selector(|| "mute".into()),
                    )
                    .child(slider(
                        Slider::Volume,
                        volume,
                        drag.is_some_and(|d| d.kind == Slider::Volume),
                        cx,
                    )),
            )
            .when(wide && !p.prefs.settings.disable_now_playing, |s| {
                let shown = self.now_track.is_some() && !self.large;
                s.child(
                    button(
                        "info",
                        "mini",
                        18.,
                        SUB,
                        if shown { Cmd::CollapseNow } else { Cmd::Artist },
                        cx,
                    )
                    .debug_selector(|| "toggle-now".into())
                    .tooltip(|_, cx| cx.new(|_| Tip(tr::now_playing())).into()),
                )
            })
            .child(
                button(
                    "large",
                    if self.large_before_fullscreen.is_some() {
                        "exit-fullscreen"
                    } else {
                        "expand"
                    },
                    18.,
                    SUB,
                    Cmd::Fullscreen,
                    cx,
                )
                .debug_selector(|| "fullscreen".into())
                .tooltip(|_, cx| cx.new(|_| Tip(tr::fullscreen())).into()),
            );
        row()
            .flex_none()
            .h(px(if self.footer_height() > FOOT {
                FOOT - 8.
            } else {
                FOOT
            }))
            .w_full()
            .px(px(8.))
            .gap(px(8.))
            .pt(px(16.))
            .items_start()
            .relative()
            .overflow_hidden()
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .h(px(56.))
                    .gap(px(8.))
                    .child(
                        row()
                            .id("now")
                            .debug_selector(|| "now".into())
                            .when(self.live.is_none() || !t.uri.is_empty(), |el| {
                                track_menu(el, p.current, cx)
                            })
                            .max_w(px(width * 0.24 - 42.))
                            .min_w_0()
                            .ml(px(8.))
                            .gap(px(16.))
                            .child(div().flex_none().child(
                                if p.prefs.settings.disable_now_playing {
                                    track_art(t, cover).into_any_element()
                                } else {
                                    clickable("now-cover", Cmd::Artist, cx)
                                        .debug_selector(|| "now-cover".into())
                                        .child(track_art(t, cover))
                                        .into_any_element()
                                },
                            ))
                            .when(
                                self.live
                                    .as_ref()
                                    .is_some_and(|l| l.smart.suggested(p, p.source, p.current)),
                                |s| s.child(bold("✦", 17., GREEN).flex_none()),
                            )
                            .child(self.footer_text.clone()),
                    )
                    .child(if episode {
                        episodes::save(p.current, self.likes.contains(&p.current), cx)
                    } else {
                        heart(p.current, self.likes.contains(&p.current), cx)
                    }),
            )
            .child(
                col()
                    .items_center()
                    .gap(px(5.))
                    .w(px(player_controls_width(width)))
                    .flex_none()
                    .child(controls)
                    .child(meter),
            )
            .child(right.h(px(56.)))
    }
    fn queue_panel(&mut self, width: f32, h: f32, window: &Window, cx: &Cx) -> Div {
        let p = &self.player;
        let history = self.queue_history;
        let count = if history {
            p.recent.len()
        } else {
            p.manual.len() + p.upcoming.len()
        };
        let removable = !history && self.live.is_none();
        let m = &mut self.motion[Pane::Queue as usize];
        let h = h - if history {
            80.
        } else if count == 0 {
            172.
        } else {
            220.
        };
        m.constrain(64. * count as f32, h);
        let mut v = viewport(Pane::Queue, h, cx);
        for i in scroll::visible(-m.y, h, 64., count) {
            let id = if history {
                p.recent[i]
            } else if i < p.manual.len() {
                p.manual[i]
            } else {
                p.upcoming[i - p.manual.len()]
            };
            let play = if history {
                Cmd::PlaySingle(id)
            } else {
                Cmd::QueueJump(i)
            };
            v = v.child(
                at(64. * i as f32 - m.y, 64.).px(px(8.)).child(
                    row()
                        .id(("queued", i))
                        .map(|el| track_menu(el, id, cx))
                        .relative()
                        .group("queued")
                        .rounded(px(6.))
                        .when(self.queue_selection == Some((i, id)), |s| {
                            s.bg(rgba(0xffffff31))
                        })
                        .hover(|s| s.bg(rgba(0xffffff1a)))
                        .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                            s.queue_selection = Some((i, id));
                            s.selected = None;
                            s.focus.focus(w);
                            if e.click_count() == 2 {
                                s.dispatch(play, w, cx)
                            }
                            cx.notify()
                        }))
                        .debug_selector(move || {
                            if history {
                                format!("history-{i}")
                            } else {
                                format!("queued-{i}")
                            }
                        })
                        .size_full()
                        .px(px(8.))
                        .child(song(
                            &p.tracks[id],
                            48.,
                            false,
                            false,
                            None,
                            width - 32. - if removable { 32. } else { 0. },
                            window,
                        ))
                        .when(!p.tracks[id].unavailable(), |s| {
                            s.child(
                                clickable(("queue-play", i), play, cx)
                                    .absolute()
                                    .left(px(8.))
                                    .top(px(8.))
                                    .size(px(48.))
                                    .bg(rgba(0x00000099))
                                    .justify_center()
                                    .opacity(0.)
                                    .group_hover("queued", |s| s.opacity(1.))
                                    .child(icon("play", 17., INK)),
                            )
                        })
                        .when(removable, |s| {
                            s.child(
                                button("remove", "close", 16., SUB, Cmd::QueueRemove(i), cx)
                                    .opacity(0.)
                                    .group_hover("queued", |s| s.opacity(1.)),
                            )
                        }),
                ),
            )
        }
        if history && count == 0 {
            if self.live.as_ref().is_some_and(|l| l.loading_recent) {
                for i in 0..4 {
                    v = v.child(
                        at(i as f32 * 64., 64.)
                            .px(px(16.))
                            .child(skeleton::track(i, 48.)),
                    );
                }
            } else {
                v = v.child(label(tr::empty_history(), 14., SUB).m(px(16.)));
            }
        }
        let available = (width - 96.).max(60.);
        let queue_width = (text_width(tr::queue(), 14., window) * 1.15).min(available * 0.48);
        let history_width = available - queue_width;
        let history_title = if text_width(tr::recently_played(), 14., window) * 1.12 > history_width
        {
            tr::recent()
        } else {
            tr::recently_played()
        };
        let tab = |id: &'static str, text: &'static str, recent: bool| {
            let active = recent == history;
            let room = if recent { history_width } else { queue_width };
            let title = single_line_weight(text, room, 14., FontWeight::BOLD, window);
            clickable(id, Cmd::QueueHistory(recent), cx)
                .debug_selector(move || id.into())
                .min_w_0()
                .h(px(36.))
                .rounded_none()
                .when(active, |s| s.border_b_2().border_color(rgb(GREEN)))
                .child(bold(title, 14., if active { INK } else { SUB }).min_w_0())
        };
        let panel = panel(width).occlude().child(
            row()
                .h(px(80.))
                .pb(px(16.))
                .w_full()
                .pl(px(20.))
                .pr(px(16.))
                .gap(px(24.))
                .flex_none()
                .child(tab("queue-tab", tr::queue(), false).flex_none())
                .child(tab("history-tab", history_title, true))
                .child(space())
                .child(button("dismiss", "close", 19., SUB, Cmd::Queue, cx)),
        );
        if history {
            return panel.child(v.child(thumb(m, h, Pane::Queue, cx)));
        }
        panel
            .child(
                bold(tr::now_playing(), 16., INK)
                    .pl(px(16.))
                    .h(px(28.))
                    .flex_none(),
            )
            .child(row().h(px(64.)).px(px(16.)).flex_none().child(song(
                p.track(),
                48.,
                true,
                false,
                None,
                width - 32.,
                window,
            )))
            .when(count > 0, |s| {
                s.child(
                    bold(tr::next_up(), 16., INK)
                        .pl(px(16.))
                        .pt(px(20.))
                        .h(px(48.))
                        .flex_none(),
                )
            })
            .child(v.child(thumb(m, h, Pane::Queue, cx)))
    }
    fn details(&mut self, width: f32, h: f32, window: &mut Window, cx: &mut Cx) -> Div {
        let t = self.player.track();
        let Some(l) = self
            .live
            .as_ref()
            .filter(|l| l.full_lyrics || l.side_lyrics)
        else {
            return self.now_playing(width, h, window, cx);
        };
        let episode = t.uri.starts_with("spotify:episode:");
        let sidebar = !l.full_lyrics;
        let colors = l.words.as_ref().and_then(|words| words.colors);
        let cover = if colors.is_none() {
            cover_tone(
                if t.image.is_empty() {
                    &t.thumbnail
                } else {
                    &t.image
                },
                t.art,
                true,
                window,
                cx,
            )
        } else {
            None
        };
        let theme = self.lyric_motion.theme(colors, cover, window);
        let controls = theme.active;
        let mut view = panel(width)
            .occlude()
            .debug_selector(|| {
                if sidebar {
                    "lyrics-panel".into()
                } else {
                    "lyrics-full".into()
                }
            })
            .child(
                row()
                    .h(px(58.))
                    .flex_none()
                    .w_full()
                    .px(px(16.))
                    .gap(px(4.))
                    .child(
                        bold(
                            if episode {
                                tr::transcript()
                            } else {
                                tr::lyrics()
                            },
                            if sidebar { 15. } else { 17. },
                            controls,
                        )
                        .min_w_0(),
                    )
                    .when(episode, |s| {
                        let id = self.player.current;
                        s.child(episodes::video_button(id, l, controls, cx))
                    })
                    .child(space())
                    .when(
                        !sidebar && Link::Track(self.player.current).available(&self.player),
                        |s| {
                            s.child(share_button(
                                "share-current",
                                Link::Track(self.player.current),
                                controls,
                                cx,
                            ))
                        },
                    )
                    .when(sidebar, |el| {
                        el.child(
                            button("full-lyrics", "open-panel", 17., controls, Cmd::Lyrics, cx)
                                .debug_selector(|| "full-lyrics".into())
                                .tooltip(|_, cx| cx.new(|_| Tip(tr::fullscreen())).into()),
                        )
                    })
                    .child(
                        button(
                            "hide",
                            "close",
                            18.,
                            controls,
                            if sidebar {
                                Cmd::SideLyrics
                            } else {
                                Cmd::Lyrics
                            },
                            cx,
                        )
                        .debug_selector(|| "close-lyrics".into()),
                    ),
            );
        view = if let Some(video) = self.ready_video(cx) {
            view.bg(rgba(0))
                .child(video.read(cx).backdrop(rgb(theme.background).into()))
        } else {
            view.bg(rgb(theme.background))
        };
        let mut h = h;
        if let Some(video) = &self.episode_video {
            let video_height = ((width - 32.) * 9. / 16.).min(h * 0.45);
            h -= video_height;
            view = view.child(
                video
                    .element(cx)
                    .flex_none()
                    .mx(px(16.))
                    .h(px(video_height))
                    .rounded(px(7.)),
            );
        }
        if t.uri.is_empty() || l.loading {
            return view
                .child(
                    clickable("open-track", Cmd::OpenTrack(self.player.current), cx)
                        .hover(|s| s.bg(rgba(0xffffff11)))
                        .px(px(16.))
                        .h(px(60.))
                        .flex_none()
                        .child(
                            song(t, 46., false, false, None, width - 32., window)
                                .hover_underline(None),
                        ),
                )
                .child(if t.uri.is_empty() {
                    label(tr::play_first(), 15., theme.active).m(px(18.))
                } else {
                    skeleton::lyrics()
                });
        }
        if l.words.is_none() {
            return view.child(
                col()
                    .flex_1()
                    .gap(px(18.))
                    .items_center()
                    .justify_center()
                    .child(bold(
                        l.lyric_error.unwrap_or_else(|| {
                            if episode {
                                tr::no_transcript()
                            } else {
                                tr::no_lyrics()
                            }
                        }),
                        20.,
                        theme.active,
                    ))
                    .child(pill(
                        "retry-lyrics",
                        if l.metadata_ready {
                            tr::try_again()
                        } else {
                            tr::settings()
                        },
                        true,
                        if l.metadata_ready {
                            Cmd::RetryLyrics
                        } else {
                            Cmd::SettingsTab(SettingsTab::Connections)
                        },
                        cx,
                    )),
            );
        };
        if episode {
            self.transcript_lines(view, theme, width, h, cx)
        } else {
            self.lyric_lines(view, theme, width, h, window, cx)
        }
    }

    fn large_view(&self, width: f32, h: f32, window: &mut Window, cx: &mut Cx) -> Div {
        let t = self.player.track();
        let id = self.player.current;
        let episode = t.uri.starts_with("spotify:episode:");
        let fullscreen = self.large_before_fullscreen.is_some();
        let tone =
            cover_tone(&t.image, t.art, self.live.is_some(), window, cx).unwrap_or(0x414141ff);
        let d = (f32::from(window.viewport_size().height) * 0.58)
            .round()
            .min(h - 96.)
            .min(width - 48.);
        let valid = self.live.is_none() || !t.uri.is_empty();
        let controls = row()
            .absolute()
            .top(px(16.))
            .right(px(16.))
            .gap(px(8.))
            .when_some(
                self.live.as_ref().filter(|l| {
                    episode
                        && l.metadata_ready
                        && !matches!(l.video_source(id), Some(podcast::video::Source::Missing))
                }),
                |s, l| s.child(episodes::video_switch(id, l, cx)),
            )
            .when(
                valid && !t.artist.is_empty() && !episode && t.artist_link(0).is_some(),
                |s| {
                    s.child(
                        button(
                            "large-artist",
                            "artist",
                            18.,
                            INK,
                            Cmd::Visit(id, Destination::Artist(0)),
                            cx,
                        )
                        .tooltip(|_, cx| cx.new(|_| Tip(tr::artist())).into()),
                    )
                },
            )
            .when(valid && self.live.is_some(), |s| {
                s.child(
                    button(
                        "large-lyrics",
                        "lyrics",
                        18.,
                        INK,
                        if episode {
                            Cmd::Episode(id, podcast::Action::Transcript)
                        } else {
                            Cmd::Lyrics
                        },
                        cx,
                    )
                    .tooltip(move |_, cx| {
                        cx.new(|_| {
                            Tip(if episode {
                                tr::transcript()
                            } else {
                                tr::lyrics()
                            })
                        })
                        .into()
                    }),
                )
            })
            .when(valid, |s| {
                s.child(div().w(px(1.)).h(px(24.)).bg(rgba(0xffffff33)))
                    .child(
                        button(
                            "large-menu",
                            "more",
                            18.,
                            INK,
                            Cmd::Open(Popup::Track(id)),
                            cx,
                        )
                        .tooltip(|_, cx| cx.new(|_| Tip(tr::actions())).into()),
                    )
            })
            .child(
                button(
                    "large-fullscreen",
                    if fullscreen {
                        "exit-fullscreen"
                    } else {
                        "expand"
                    },
                    18.,
                    INK,
                    Cmd::Fullscreen,
                    cx,
                )
                .debug_selector(|| "large-fullscreen".into())
                .tooltip(move |_, cx| {
                    cx.new(|_| {
                        Tip(if fullscreen {
                            tr::collapse()
                        } else {
                            tr::fullscreen()
                        })
                    })
                    .into()
                }),
            )
            .when(!fullscreen, |s| {
                s.child(
                    button("collapse", "shrink-panel", 18., INK, Cmd::Large, cx)
                        .debug_selector(|| "collapse".into())
                        .tooltip(|_, cx| cx.new(|_| Tip(tr::collapse())).into()),
                )
            });
        row()
            .relative()
            .w_full()
            .h(px(h))
            .flex_none()
            .debug_selector(|| "expanded-player".into())
            .justify_center()
            .map(|s| {
                if let Some(view) = self.ready_video(cx) {
                    s.child(view.read(cx).backdrop(linear_gradient(
                        180.,
                        linear_color_stop(rgba(tone), 0.),
                        linear_color_stop(rgba(glow_base(tone)), 1.),
                    )))
                } else {
                    s.child(gradient(180., tone, glow_base(tone)))
                }
            })
            .child(if let Some(video) = &self.episode_video {
                video.element(cx).w(px(width)).h(px(h))
            } else if let Some(view) = self.ready_canvas(cx) {
                let height = (h - 48.).min(width * 16. / 9.);
                div()
                    .relative()
                    .w(px(height * 9. / 16.))
                    .h(px(height))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .child(view.frames.read(cx).slot()),
                    )
            } else {
                track_art(t, d)
                    .shadow_lg()
                    .debug_selector(|| "expanded-cover".into())
            })
            .when_some(self.music_video_label(INK), |s, label| {
                s.child(label.absolute().top(px(23.)).left(px(20.)))
            })
            .child(controls)
    }

    fn overlay(&mut self, menu: Popup, width: f32, height: f32, cx: &Cx) -> Div {
        let p = &self.player;
        let modal = matches!(
            menu,
            Popup::Edit(_) | Popup::New(_) | Popup::Description(_) | Popup::ClearSearches
        );
        let mut lines: Vec<(&'static str, String, Cmd, bool)> = vec![];
        let mut note = None;
        let add_option = |source| {
            (
                "plus",
                tr::add_to_playlist().into(),
                Cmd::Submenu(Flyout::Add(source)),
                false,
            )
        };
        let mut custom_note = None;
        let title = match menu {
            Popup::Eq(dialog) => return self.eq_dialog(dialog, height, cx),
            Popup::Languages => return self.language_menu(height, cx),
            Popup::ClearSearches => {
                note = Some(tr::clear_searches_note());
                tr::clear_searches_title()
            }
            Popup::Dj(_) => {
                // In a running session the footer draws the menu at the button.
                // Before playback, use the DJ card's context menu position.
                if let Some(l) = &self.live
                    && !dj::is_dj(&l.status.context)
                {
                    return div().absolute().child(
                        anchored()
                            .position(self.anchor)
                            .snap_to_window_with_margin(px(8.))
                            .child(self.dj_panel(l, None, cx)),
                    );
                }
                return div().absolute();
            }
            Popup::PlaylistPreview(i) => return self.playlist_preview(i, width, height, cx),
            Popup::Photo(n) => return self.photo_view(n, width, height, cx),
            Popup::EpisodeFilter => {
                use podcast::Filter::*;
                for filter in [All, Unplayed, InProgress] {
                    lines.push((
                        "list",
                        filter.label().into(),
                        Cmd::EpisodeFilter(filter),
                        filter == self.podcast.filter,
                    ));
                }
                tr::episodes()
            }
            Popup::EpisodeOrder => {
                lines.push((
                    "sort",
                    tr::newest_first().into(),
                    Cmd::OldestFirst(false),
                    !self.podcast.oldest_first,
                ));
                lines.push((
                    "sort",
                    tr::oldest_first().into(),
                    Cmd::OldestFirst(true),
                    self.podcast.oldest_first,
                ));
                tr::sort()
            }
            Popup::SleepTimer => {
                if self.sleep_timer.is_some() {
                    lines.push(("close", tr::off().into(), Cmd::SleepTimer(None), false));
                }
                for n in [5, 10, 15, 30, 45, 60] {
                    lines.push(("time", tr::minutes(n), Cmd::SleepTimer(Some(n)), false));
                }
                lines.push((
                    "time",
                    tr::end_episode().into(),
                    Cmd::SleepTimer(Some(0)),
                    matches!(self.sleep_timer, Some((_, None))),
                ));
                tr::sleep_timer()
            }
            Popup::Description(page) => {
                custom_note = self.playlist_description(page).map(str::to_owned);
                if matches!(page,Page::Media(n) if p.catalog.entries[n].item.kind==Kind::Show) {
                    tr::episode_description()
                } else {
                    tr::description()
                }
            }
            Popup::LibrarySort => {
                return self.menu_overlay(self.library_sort_menu(height, cx), false, cx);
            }
            Popup::Profile => return self.menu_overlay(self.profile_menu(cx), false, cx),
            Popup::Device => {
                lines.push((
                    "devices",
                    tr::this_computer().into(),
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
                        tr::disconnect().into(),
                        Cmd::Connect(Device::Offline),
                        false,
                    ))
                }
                lines.push((
                    "reload",
                    tr::reconnect_soloist().into(),
                    Cmd::Connect(Device::Soloist),
                    false,
                ));
                note = Some(if p.device == Device::Offline {
                    tr::queue_saved()
                } else {
                    tr::simulated()
                });
                tr::playback_device()
            }
            Popup::Track(id) => {
                let song = !p.tracks[id].uri.starts_with("spotify:episode:");
                if !song {
                    self.episode_actions(id, &mut lines);
                }
                lines.push(add_option(AddSource::Track(id)));
                if song {
                    let liked = self.likes.contains(&id);
                    lines.push((
                        if liked { "saved" } else { "save" },
                        if liked { tr::unlike() } else { tr::like() }.into(),
                        Cmd::Like(id),
                        liked,
                    ));
                }
                if let Page::List(i) = self.page
                    && p.prefs.playlists[i].tracks.contains(&id)
                {
                    lines.push((
                        "close",
                        tr::remove_from_playlist().into(),
                        Cmd::Remove(id),
                        false,
                    ));
                }
                if !p.tracks[id].unavailable()
                    && !self.live.as_ref().is_some_and(live::Live::dj_active)
                {
                    lines.push(("add", tr::add_to_queue().into(), Cmd::QueueAdd(id), false));
                }
                if song {
                    lines.push((
                        "radio",
                        tr::go_radio().into(),
                        Cmd::Visit(id, Destination::Radio),
                        false,
                    ));
                    let track = &p.tracks[id];
                    let mut artists =
                        (0..track.artists.len().max(1)).filter(|&i| track.artist_link(i).is_some());
                    if let Some(first) = artists.next() {
                        lines.push((
                            "artist",
                            tr::go_artist().into(),
                            if artists.next().is_some() {
                                Cmd::Submenu(Flyout::Artists(id))
                            } else {
                                Cmd::Visit(id, Destination::Artist(first))
                            },
                            false,
                        ));
                    }
                    lines.push((
                        "album",
                        tr::go_album().into(),
                        Cmd::Visit(id, Destination::Album),
                        false,
                    ));
                }
                if p.tracks[id]
                    .episode
                    .as_ref()
                    .is_some_and(|e| !e.description.is_empty())
                {
                    lines.push((
                        "list",
                        tr::episode_description().into(),
                        Cmd::Episode(id, podcast::Action::Tab(podcast::Tab::Description)),
                        false,
                    ));
                }
                if Link::Track(id).available(p) {
                    lines.push((
                        "share",
                        tr::copy_link().into(),
                        Cmd::CopyLink(Link::Track(id)),
                        false,
                    ));
                    lines.push((
                        "external",
                        tr::open_in_spotify().into(),
                        Cmd::OpenTrack(id),
                        false,
                    ))
                }
                ""
            }
            Popup::Media(page) => {
                if let Page::Media(n) = page {
                    let entry = &p.catalog.entries[n];
                    match entry.item.kind {
                        Kind::Artist => {
                            if let Some(on) = entry.details.follow {
                                lines.push((
                                    if on { "saved" } else { "save" },
                                    if on { tr::following() } else { tr::follow() }.into(),
                                    Cmd::SaveItem(n),
                                    on,
                                ));
                            }
                            lines.push(("artist", tr::about_artist().into(), Cmd::About(n), false));
                        }
                        Kind::Show if Link::Page(page).available(p) => {
                            self.show_actions(n, &mut lines)
                        }
                        Kind::Album => lines.push((
                            "compact",
                            tr::compact().into(),
                            Cmd::Dense,
                            p.prefs.settings.dense,
                        )),
                        _ => {}
                    }
                }
                if self.live.is_some() && p.dj_uri(page).is_some() {
                    lines.push((
                        "ask-dj",
                        tr::dj_ask().into(),
                        Cmd::Open(Popup::Dj(page)),
                        false,
                    ));
                }
                if let Page::Media(n) = page
                    && self.hidden_tracks(n).is_some()
                {
                    lines.push((
                        "reload",
                        tr::restore_hidden().into(),
                        Cmd::RestoreHidden(n),
                        false,
                    ));
                }
                if p.can_add_playlist(page) {
                    lines.push(add_option(AddSource::Playlist(page)));
                }
                if let Page::Media(n) = page
                    && let Some(saved) = p.playlist_saved(n)
                {
                    lines.push((
                        if saved { "saved" } else { "save" },
                        if saved {
                            tr::remove_library()
                        } else {
                            tr::add_library()
                        }
                        .into(),
                        Cmd::SaveItem(n),
                        saved,
                    ));
                }
                if Link::Page(page).available(p) {
                    lines.push((
                        "share",
                        tr::copy_link().into(),
                        Cmd::CopyLink(Link::Page(page)),
                        false,
                    ));
                    if let Page::Media(n) = page
                        && matches!(p.catalog.entries[n].item.kind, Kind::Show | Kind::Profile)
                    {
                        lines.push((
                            "external",
                            tr::open_in_spotify().into(),
                            Cmd::OpenSpotify(Link::Page(page)),
                            false,
                        ));
                    }
                }
                ""
            }
            Popup::List => {
                if p.can_add_playlist(self.page) {
                    lines.push(add_option(AddSource::Playlist(self.page)));
                }
                if let Page::List(i) = self.page {
                    if Link::Page(self.page).available(p) {
                        lines.push((
                            "share",
                            tr::copy_link().into(),
                            Cmd::CopyLink(Link::Page(self.page)),
                            false,
                        ));
                    }
                    lines.push((
                        "pencil",
                        tr::rename().into(),
                        Cmd::Open(Popup::Edit(Some(i))),
                        false,
                    ))
                }
                if self.live.is_none() {
                    lines.push(("add", tr::queue_list().into(), Cmd::AppendList, false));
                }
                lines.push((
                    "compact",
                    tr::compact().into(),
                    Cmd::Dense,
                    p.prefs.settings.dense,
                ));
                self.page_title(self.page)
            }
            Popup::Saved(id) => return self.saved_menu(id, width, height, cx),
            Popup::Columns => {
                return self.menu_overlay(self.column_menu(width, height, cx), false, cx);
            }
            Popup::Sort => {
                return self.menu_overlay(self.sort_menu(width, height, cx), false, cx);
            }
            Popup::New(_) => {
                note = Some(tr::new_playlist_hint());
                tr::new_playlist()
            }
            Popup::Edit(i) => {
                if i.is_some() {
                    tr::rename()
                } else {
                    tr::new_playlist()
                }
            }
        };
        let note = custom_note.or_else(|| note.map(str::to_owned));
        let compact = matches!(
            menu,
            Popup::Track(_)
                | Popup::Media(_)
                | Popup::List
                | Popup::EpisodeFilter
                | Popup::EpisodeOrder
        );
        let divider = |cmd: Cmd| {
            matches!(
                cmd,
                Cmd::Visit(_, Destination::Radio) | Cmd::CopyLink(Link::Track(_))
            )
        };
        let mw = if matches!(menu, Popup::Description(_)) {
            (width - 72.).min(540.)
        } else if modal {
            390.
        } else if matches!(menu, Popup::Track(id) if p.tracks[id].uri.starts_with("spotify:episode:"))
            || matches!(menu, Popup::Media(Page::Media(n)) if p.catalog.entries[n].item.kind == Kind::Show)
        {
            274.
        } else if compact {
            232.
        } else {
            294.
        };
        let mh = if compact {
            16. + lines.len() as f32 * 32.
                + lines.iter().filter(|line| divider(line.2)).count() as f32 * 9.
        } else if modal {
            320.
        } else {
            (61. + lines.len() as f32 * 41. + if note.is_some() { 62. } else { 0. })
                .min(height - 22.)
        };
        let place = |pos: Pixels, extent: f32, limit: f32| {
            let pos = f32::from(pos);
            let start = if pos + extent + 8. <= limit {
                pos + 2.
            } else {
                pos - extent - 2.
            };
            start.clamp(6., (limit - extent - 6.).max(6.))
        };
        let x = if compact {
            place(self.anchor.x, mw, width)
        } else {
            (f32::from(self.anchor.x) - mw / 2.).clamp(10., (width - mw - 10.).max(10.))
        };
        let y = place(self.anchor.y, mh, height);
        let mut card = col()
            .id("popup")
            .debug_selector(|| "menu".into())
            .occlude()
            .max_h(px((height - 22.).max(100.)))
            .overflow_y_scroll()
            .bg(rgb(if modal { 0x282828 } else { MENU }))
            .p(px(if modal { 16. } else { 8. }))
            .w(px(mw))
            .rounded(px(if modal { 12. } else { 8. }))
            .shadow_lg()
            .when(!modal, |s| s.absolute().left(px(x)).top(px(y)))
            .when(!compact, |s| {
                s.child(
                    row()
                        .h(px(42.))
                        .flex_none()
                        .pl(px(10.))
                        .justify_between()
                        .child(bold(title.to_owned(), if modal { 19. } else { 15. }, INK).flex_1())
                        .child(button("close", "close", 17., SUB, Cmd::Close, cx)),
                )
            });
        let mut offset = if compact { 8. } else { 50. };
        let mut child = None;
        for (i, (name, title, cmd, on)) in lines.into_iter().enumerate() {
            let color = if on { GREEN } else { INK };
            if compact && divider(cmd) {
                offset += 9.;
                card = card.child(div().flex_none().h(px(1.)).my(px(4.)).bg(rgba(0xffffff21)));
            }
            let submenu = if let Cmd::Submenu(item) = cmd {
                Some(item)
            } else {
                None
            };
            let active = submenu.is_some() && self.playlist_menu.child == submenu;
            if active {
                child = Some((submenu.unwrap(), y + offset));
            }
            offset += if compact { 32. } else { 40. };
            card = card.child(
                clickable(("option", i), cmd, cx)
                    .when(active, |s| s.bg(rgb(0x3e3e3e)))
                    .when(compact, |s| {
                        s.on_hover(cx.listener(move |s, on: &bool, w, cx| {
                            if *on && s.popup == Some(menu) {
                                s.hover_submenu(submenu, w, cx);
                            }
                        }))
                    })
                    .when(!compact, |s| s.hover(|s| s.bg(rgba(0xffffff11))))
                    .debug_selector(|| {
                        if matches!(cmd, Cmd::CopyLink(_)) {
                            "copy-link".into()
                        } else {
                            format!("option-{i}")
                        }
                    })
                    .px(px(9.))
                    .gap(px(10.))
                    .h(px(if compact { 32. } else { 40. }))
                    .flex_none()
                    .when(compact, |s| {
                        s.rounded(px(5.)).hover(|s| s.bg(rgb(0x353535)))
                    })
                    .child(icon(
                        name,
                        if compact { 16. } else { 18. },
                        if compact && !on { SUB } else { color },
                    ))
                    .child(label(title, 14., color).flex_1())
                    .when(on && !compact, |s| s.child(icon("check", 16., GREEN)))
                    .when(submenu.is_some(), |s| s.child(icon("right", 14., SUB))),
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
                    .when(matches!(menu, Popup::Description(_)), |el| {
                        el.debug_selector(|| "full-description".into())
                            .w_full()
                            .text_size(px(15.))
                            .line_height(px(23.))
                            .text_color(rgb(INK))
                            .whitespace_normal()
                    })
                    .child(text),
            )
        }
        if matches!(menu, Popup::Edit(_) | Popup::New(_)) {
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
                        .debug_selector(|| "submit".into())
                        .justify_center()
                        .bg(rgb(GREEN))
                        .hover(|s| s.bg(rgb(0x3cea77)))
                        .h(px(40.))
                        .child(bold(
                            if matches!(menu, Popup::New(_)) {
                                tr::create()
                            } else {
                                tr::save()
                            },
                            15.,
                            SIDE,
                        )),
                );
        }
        if menu == Popup::ClearSearches {
            card = card.child(
                row()
                    .justify_end()
                    .mt(px(12.))
                    .gap(px(12.))
                    .child(
                        pill("cancel-clear", tr::cancel(), false, Cmd::Close, cx)
                            .debug_selector(|| "cancel-clear".into()),
                    )
                    .child(
                        clickable("confirm-clear", Cmd::ClearSearches, cx)
                            .debug_selector(|| "confirm-clear".into())
                            .rounded_full()
                            .bg(rgb(GREEN))
                            .hover(|s| s.bg(rgb(0x3cea77)))
                            .px(px(20.))
                            .h(px(38.))
                            .child(bold(tr::clear_searches_confirm(), 14., SIDE)),
                    ),
            );
        }
        let overlay = self.menu_overlay(card, modal, cx);
        if let Some((child, top)) = child {
            return overlay.child(self.submenu(child, (x, top, mw), (width, height), cx));
        }
        overlay
    }
    fn menu_overlay(&self, card: Stateful<Div>, modal: bool, cx: &Cx) -> Div {
        div()
            .absolute()
            .inset_0()
            .when(modal, |s| s.flex().items_center().justify_center())
            .child(
                div()
                    .id("mask")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .when(modal, |s| s.bg(rgba(0x00000088)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|s, _, w, cx| s.dispatch(Cmd::Close, w, cx)),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, _, w, cx| s.dispatch(Cmd::Close, w, cx)),
                    ),
            )
            .child(card)
    }
}
impl Spot {
    fn title(&self) -> &str {
        match self.web.stage {
            Setup::Account => return tr::login_title(),
            Setup::Connections => return tr::setup_title(),
            Setup::Restoring => return "Spotvoreny",
            Setup::Player => {}
        }
        let track = self.player.track();
        let name = track.title.trim();
        if self.live.as_ref().is_some_and(|live| {
            (live.devices.remote.is_none() && !live.status.logged_in)
                || live.status.idle
                || self.player.current == 0
        }) || name.is_empty()
            || name == track.uri
        {
            return "Spotvoreny";
        }
        name
    }

    fn sync_window_title(&mut self, window: &mut Window) {
        // Setup and playback can share a view, but use different native windows.
        let id = window.window_handle().window_id();
        let title = self.title();
        if self
            .window_title
            .as_ref()
            .is_some_and(|(last, text)| *last == id && text == title)
        {
            return;
        }
        // Keep external metadata within Wayland's message size and string limits.
        let caption: String = title
            .chars()
            .filter(|c| !c.is_control())
            .take(512)
            .collect();
        window.set_window_title(&caption);
        self.window_title = Some((id, title.to_owned()));
    }
}

impl Render for Spot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        assets::begin_frame(window, cx);
        // Navigation, search and the queue can all dismiss the expanded player.
        if !self.large && self.large_before_fullscreen.take().is_some() && window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        let fullscreen = self.large_before_fullscreen.is_some();
        self.sync_window_title(window);
        let viewport = window.viewport_size();
        let width = f32::from(viewport.width).max(760.);
        let height = f32::from(viewport.height).max(490.);
        self.sync_canvas(window, cx);
        self.sync_episode_video(window, cx);
        let now = std::time::Instant::now();
        let elapsed = Intro::frame(&mut self.intro, now);
        let root = col()
            .size_full()
            .relative()
            .text_color(rgb(INK))
            .font_family("Inter")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key));
        let splash = elapsed.map(|t| {
            window.request_animation_frame();
            intro::overlay(t, cx)
        });
        if self.intro.as_ref().is_some_and(Intro::revealing) {
            return root.children(splash);
        }
        if self.web.stage != Setup::Player {
            return root
                .child(self.setup_window(width, height, window, cx))
                .when(self.popup == Some(Popup::Languages), |s| {
                    s.child(self.language_menu(height, cx))
                })
                .children(splash);
        }
        let filters_moving = self.filter_motion.step(now) | self.controls_motion.step(now);
        if self.play_motion.step(now) || filters_moving {
            window.request_animation_frame();
        }
        for (i, m) in self.motion.iter_mut().enumerate() {
            let moving = m.step(now);
            let dragging = self
                .drag_scroll
                .is_some_and(|(pane, _, _)| pane as usize == i);
            if m.animate_thumb(now, dragging) || moving {
                window.request_animation_frame()
            }
        }
        self.refresh(cx);
        let lyrics = self.live.as_ref().is_some_and(|l| l.full_lyrics);
        let (side, mid, panel) = self.panel_widths(width);
        let previous = self.previous_column();
        let expanded = self.expanded_library() && previous.is_none();
        let content_width = if expanded { side + 8. + mid } else { mid };
        let footer_height = self.footer_height();
        let h = height - footer_height - if fullscreen { 8. } else { BAR };
        let body = if self.large && !self.devices_open() {
            div()
                .px(px(8.))
                .w_full()
                .flex_none()
                .child(self.large_view(width - 16., h, window, cx))
        } else {
            row()
                .relative()
                .flex_none()
                .h(px(h))
                .w_full()
                .px(px(8.))
                .gap(px(8.))
                .when(!expanded, |s| {
                    let left = if let Some(page) = previous {
                        self.navigation_panel(page, side, h, cx)
                    } else {
                        self.sidebar(side, h, window, cx)
                    };
                    s.child(left.child(corners_on(SIDE)))
                })
                .child(
                    (if lyrics {
                        self.details(mid, h, window, cx)
                    } else {
                        self.content(content_width, h, window, cx)
                    })
                    .when(self.pending_link.is_some(), |s| {
                        s.child(
                            skeleton::block(2.)
                                .absolute()
                                .top_0()
                                .left_0()
                                .w_full()
                                .h(px(4.)),
                        )
                    })
                    .child(corners_on(SIDE)),
                )
                .when(panel > 0., |s| {
                    s.child(
                        (if self.devices_open() {
                            self.device_panel(panel, cx)
                        } else if self.queue {
                            self.queue_panel(panel, h, window, cx)
                        } else if let Some(item) = self.column_preview() {
                            self.preview_panel(item, panel, h, window, cx)
                        } else {
                            self.details(panel, h, window, cx)
                        })
                        .child(corners_on(SIDE)),
                    )
                })
                .when(!expanded, |s| {
                    s.child(self.divider(panels::Edge::Library, 8. + side, side, mid, cx))
                })
                .when(panel > 0., |s| {
                    s.child(self.divider(panels::Edge::Player, width - panel - 16., panel, mid, cx))
                })
        };
        root.on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
            if !e.dragging() {
                if s.drag_scroll.take().is_some() {
                    cx.notify();
                }
                if s.slider.take().is_some() {
                    cx.notify()
                }
            } else if let Some(drag) = &mut s.slider {
                drag.update(e.position);
                if drag.kind == Slider::Volume
                    && s.live.as_ref().is_none_or(|l| l.devices.remote.is_none())
                    && (s.player.volume - drag.value).abs() >= 0.01
                {
                    let v = drag.value;
                    s.volume(v)
                }
                cx.notify()
            }
            if let Some((pane, offset, span)) = s.drag_scroll {
                s.motion[pane as usize].show();
                s.motion[pane as usize].jump_fraction(f32::from(e.position.y - offset) / span);
                cx.notify()
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|s, e: &MouseUpEvent, _, cx| {
                if let Some((pane, _, _)) = s.drag_scroll.take() {
                    s.motion[pane as usize].show();
                    cx.notify();
                }
                if let Some(mut drag) = s.slider.take() {
                    drag.update(e.position);
                    match drag.kind {
                        Slider::Volume => s.volume(drag.value),
                        Slider::Seek if drag.track == s.player.current => {
                            s.seek_ms((drag.value * s.player.track().seconds as f32 * 1000.) as u64)
                        }
                        Slider::Seek => (),
                        Slider::Gain(_) | Slider::Crossfade => {
                            if let Some(setting) = drag.audio_setting() {
                                s.audio_action(playback::Action::Edit(setting));
                            }
                        }
                        Slider::Bars => s.edit_visualizer(
                            Edit::Bars(visualizer::Style::bars_from_fraction(drag.value)),
                            cx,
                        ),
                        Slider::Fps => s.edit_visualizer(
                            Edit::Fps(visualizer::Style::from_fraction(drag.value)),
                            cx,
                        ),
                    }
                    cx.notify()
                }
            }),
        )
        .when(fullscreen, |s| s.pt(px(8.)))
        .when(!fullscreen, |s| s.child(self.header(width, window, cx)))
        .child(body)
        .when(splash.is_none(), |s| s.child(history_input(cx)))
        .child(self.footer(width, cx))
        .children(self.connect_bar(cx))
        .when_some(
            self.live
                .as_ref()
                .filter(|l| l.issue.is_none())
                .and_then(live::Live::dj_progress),
            |root, text| {
                root.child(
                    row()
                        .absolute()
                        .bottom(px(footer_height + 16.))
                        .w_full()
                        .justify_center()
                        .child(
                            row()
                                .debug_selector(|| "dj-progress".into())
                                .rounded_full()
                                .bg(rgb(0x2359c7))
                                .shadow_md()
                                .gap(px(9.))
                                .px(px(18.))
                                .py(px(10.))
                                .child(icon("dj-jump", 18., INK))
                                .child(bold(text, 14., INK)),
                        ),
                )
            },
        )
        .when_some(
            self.live.as_ref().filter(|l| {
                l.status.stalled
                    && l.issue.is_none()
                    && l.dj_progress().is_none()
                    && self.popup.is_none()
                    && self.notice.is_none()
            }),
            |s, l| {
                let ms = l
                    .status
                    .millis(false)
                    .unwrap_or(u64::from(self.player.position) * 1000);
                s.child(
                    row()
                        .absolute()
                        .bottom(px(footer_height + 14.))
                        .w_full()
                        .justify_center()
                        .child(
                            row()
                                .rounded(px(10.))
                                .shadow_md()
                                .gap(px(14.))
                                .bg(rgb(0x282828))
                                .p(px(12.))
                                .child(label(
                                    tr::buffering(duration(self.player.position)),
                                    14.,
                                    INK,
                                ))
                                .when(
                                    !l.dj_active() && !self.player.track().uri.is_empty(),
                                    |el| {
                                        el.child(
                                            pill(
                                                "retry-buffer",
                                                tr::retry_position(),
                                                false,
                                                Cmd::SeekMs(ms),
                                                cx,
                                            )
                                            .debug_selector(|| "retry-buffer".into()),
                                        )
                                    },
                                ),
                        ),
                )
            },
        )
        .when_some(self.live.as_ref().and_then(|l| l.issue), |s, issue| {
            s.child(
                row()
                    .absolute()
                    .bottom(px(footer_height + 14.))
                    .w_full()
                    .justify_center()
                    .child(
                        row()
                            .bg(rgb(0x282828))
                            .rounded(px(10.))
                            .shadow_md()
                            .gap(px(14.))
                            .p(px(12.))
                            .child(label(issue.message(), 14., INK))
                            .child(pill(
                                "retry-session",
                                if self.live.as_ref().is_some_and(|l| l.retrying) {
                                    tr::connecting()
                                } else {
                                    tr::retry()
                                },
                                false,
                                Cmd::RetrySession,
                                cx,
                            ))
                            .child(pill(
                                "renew-session",
                                if self.live.as_ref().is_some_and(|l| l.busy) {
                                    tr::cancel()
                                } else {
                                    tr::relogin()
                                },
                                false,
                                Cmd::Reauthorize,
                                cx,
                            )),
                    ),
            )
        })
        .when_some(self.notice.clone(), |s, (text, _)| {
            s.child(
                row()
                    .absolute()
                    .bottom(px(footer_height
                        + if self
                            .live
                            .as_ref()
                            .is_some_and(|l| l.issue.is_some() || l.dj_progress().is_some())
                        {
                            84.
                        } else {
                            16.
                        }))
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
        .when_some(
            match self.page {
                Page::About(i) => Some(i),
                _ => None,
            },
            |s, i| s.child(self.about(i, width, height, cx)),
        )
        .when(self.search_history_open(window, cx), |s| {
            s.child(self.recent_dropdown(width, height, cx))
        })
        .when_some(self.popup, |s, m| {
            s.child(self.overlay(m, width, height, cx))
        })
        .when(self.panel_drag.is_some(), |s| {
            s.child(self.resize_overlay(cx))
        })
        .children(splash)
    }
}

#[cfg(test)]
mod tests {
    use super::{PlayMotion, Slot, fit_heading};
    use gpui::TestAppContext;

    #[test]
    fn play_reveal_reverses_and_stops_at_rest() {
        let mut m = PlayMotion::default();
        let t = std::time::Instant::now();
        let at = |ms| t + std::time::Duration::from_millis(ms);
        let slot = Slot::Tile(2);
        m.target.set(Some(slot));
        assert!(m.step(t));
        assert_eq!(m.amount(slot), 0.);
        assert!(m.step(at(80)));
        let middle = m.amount(slot);
        assert!((0.3..0.9).contains(&middle));
        m.target.set(None);
        assert!(m.step(at(110)));
        assert!(m.amount(slot) < middle && m.amount(slot) > 0.);
        m.target.set(Some(slot));
        assert!(!m.step(at(320)));
        assert_eq!(m.amount(slot), 1.);
        assert!(!m.step(at(4000)));
        m.target.set(None);
        assert!(m.step(at(4016)));
        assert!(!m.step(at(4200)));
        assert!(m.buttons.is_empty());
    }

    #[test]
    fn measured_prefix_keeps_mixed_direction_labels_and_emoji_intact() {
        let title = "موسيقى 👩🏽‍🎤 — Київ";
        for expected in ["موسيقى…", "موسيقى 👩🏽‍🎤…", "موسيقى 👩🏽‍🎤 — К…"]
        {
            let budget = expected.chars().count();
            let shown = super::measured_ellipsis(title, |s| s.chars().count() <= budget);
            assert_eq!(shown, expected);
        }
    }

    #[gpui::test]
    fn heading_preserves_artist_name_and_shortens_only_long_titles(cx: &mut TestAppContext) {
        let cx = cx.add_empty_window();
        cx.update(|window, _| {
            for width in [285., 410., 648., 980.] {
                assert_eq!(
                    fit_heading("mikeeysmind", width, 86., window).0,
                    "mikeeysmind"
                );
                assert_eq!(fit_heading("HEARTBURN", width, 86., window).0, "HEARTBURN");
            }
            let title = "Виконавець 👩🏽‍🎤 ".repeat(40);
            let album = super::single_line(&title, 135., 14., window);
            assert!(album.starts_with("Виконавець") && album.ends_with('…'));
            assert!(super::text_width(&album, 14., window) <= 135.);
            assert_eq!(super::single_line("A\nB", 135., 14., window), "A B");
            let (short, size) = fit_heading(&title, 285., 86., window);
            assert_eq!(size, 23.);
            assert!(short.starts_with("Виконавець") && short.ends_with('…'));
        });
    }
}
