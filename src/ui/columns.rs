use super::*;
use crate::mix::{Column, Columns};
use Column::*;

pub(super) struct Layout {
    pub cells: Vec<(Column, f32)>,
    pub duration: bool,
    pub plays_width: f32,
    pub stacked: bool,
}
impl Layout {
    pub fn new(width: f32, columns: &Columns) -> Self {
        let duration = columns.0.contains(&Duration);
        let plays = columns.0.contains(&Plays);
        let stacked = plays && duration && width < 565.;
        let plays_width = if !plays {
            0.
        } else if width < 565. {
            112.
        } else {
            136.
        };
        // On narrow tables the count and duration occupy two lines of one cell.
        let time_and_plays = if stacked {
            plays_width + 14.
        } else {
            (if duration { 59. } else { 0. }) + if plays { plays_width + 14. } else { 0. }
        };
        let shared = matches!(columns.0.as_slice(), [Album, Added, Duration, AddedBy]);
        // Standard playlists drop Date added before Album, then keep the
        // remaining room for the cover and song. With a custom layout, keep
        // the most recently enabled column visible for as long as possible.
        let (priority, title) = match columns.0.as_slice() {
            [Album, Added, Duration] => (&[Added, Album, Duration][..], 232.),
            [Album, Duration] => (columns.0.as_slice(), 232.),
            [Album, Added, Duration, AddedBy] => (&[Added, Album, AddedBy][..], 232.),
            [Album, Duration, AddedBy] => (&[Album, AddedBy][..], 232.),
            custom => (custom, (width * 0.18).clamp(116., 160.)),
        };
        let mut room =
            width - 2. * (content_inset(width) + 10.) - 40. - 2. * 46. - time_and_plays - title;
        let mut cells = Vec::new();
        for &c in priority.iter().rev() {
            let minimum = match c {
                Album if shared => 120.,
                Album => 80.,
                // A compact avatar stack stays useful between two sidebars.
                AddedBy if shared && room >= 268. => 120.,
                AddedBy if room >= 222. => 112.,
                AddedBy if width >= 390. => 46.,
                AddedBy => 24.,
                Added if shared => 110.,
                Added | Released => 100.,
                Bpm => 46.,
                Key => (tr::musical_key().chars().count() as f32 * 7. + 22.).clamp(52., 120.),
                Waveform => 90.,
                Duration | Plays => continue,
            };
            if (room >= minimum + 14. || c == AddedBy) && !cells.iter().any(|&(v, _)| v == c) {
                room -= minimum + 14.;
                cells.push((c, minimum));
            }
        }
        cells.sort_by_key(|(c, _)| *c as usize);
        let flexible = cells
            .iter()
            .filter(|(c, _)| !matches!(c, Bpm | Key))
            .count()
            .max(1) as f32;
        for (c, w) in &mut cells {
            let ideal = match c {
                Album => (width * 0.24).min(330.),
                AddedBy if *w > 46. => 144.,
                Added if shared => 134.,
                Added | Released => 154.,
                Waveform => 185.,
                _ => *w,
            };
            // Allocate spare space to titles before expanding optional cells.
            let spare = (room - (width * 0.05).min(48.)).max(0.);
            *w += (ideal - *w).min(spare / flexible).max(0.).floor();
        }
        Self {
            cells,
            duration,
            plays_width,
            stacked,
        }
    }
}

impl Spot {
    pub(crate) fn customizable(&self) -> bool {
        match self.page {
            Page::List(_) | Page::Liked | Page::Recent => true,
            Page::Media(i) => matches!(
                self.player.catalog.entries[i].item.kind,
                Kind::Playlist | Kind::Radio
            ),
            _ => false,
        }
    }

    pub(super) fn load_columns(&self, cells: &[(Column, f32)], visible: std::ops::Range<usize>) {
        let Some(l) = self.live.as_ref() else { return };
        if !l.metadata_ready
            || l.mix_busy.get()
            || l.mix_retry.is_some_and(|at| at > std::time::Instant::now())
        {
            return;
        }
        let p = &self.player;
        // Fill the viewport first. Only an explicit sort needs offscreen data.
        let visible_ids = &self.rows[visible];
        let sorting = self.sort.part().filter(|_| !l.mix_queue.is_empty());
        for part in cells.iter().filter_map(|(c, _)| c.part()).chain(sorting) {
            let mut uris = Vec::new();
            for &id in visible_ids {
                let t = &p.tracks[id];
                if p.catalog.mix.missing(part, t)
                    && account::track_id(&t.uri).is_some()
                    && !uris.contains(&t.uri)
                {
                    uris.push(t.uri.clone());
                    if uris.len() == mix::BATCH_SIZE {
                        break;
                    }
                }
            }
            if !uris.is_empty() {
                l.mix_busy.set(true);
                l.request(account::Request::Mix(mix::Request { part, uris }));
                return;
            }
        }
        if let Some(part) = sorting {
            let uris = l
                .mix_queue
                .iter()
                .rev()
                .filter(|&&id| p.catalog.mix.missing(part, &p.tracks[id]))
                .take(mix::BATCH_SIZE)
                .map(|&id| p.tracks[id].uri.clone())
                .collect();
            l.mix_busy.set(true);
            l.request(account::Request::Mix(mix::Request { part, uris }));
        }
    }

    pub(super) fn column_value(&self, c: Column, t: &Track, width: f32, index: usize) -> Div {
        let library = &self.player.catalog.mix;
        let cell = row()
            .w(px(width))
            .flex_none()
            .overflow_hidden()
            .debug_selector(move || format!("value-{c:?}-{index}"));
        let attr = library.attrs.get(&t.uri);
        let loading = c.part().is_some_and(|part| library.missing(part, t))
            && account::track_id(&t.uri).is_some()
            && self.live.as_ref().is_some_and(|l| l.mix_busy.get());
        if loading {
            return cell.child(skeleton::block(3.).w(px(width * 0.72)).h(px(10.)));
        }
        match c {
            Bpm => {
                if let Some(bpm) = attr.and_then(|a| a.bpm) {
                    return cell.child(label(bpm.to_string(), 14., SUB));
                }
            }
            Key => {
                if let Some((key, color)) = attr.and_then(|a| a.key.as_ref()) {
                    return cell.child(
                        bold(key.clone(), 12., 0x101010)
                            .bg(rgb(*color))
                            .rounded(px(4.))
                            .px(px(5.)),
                    );
                }
            }
            Waveform => {
                if let Some(w) = library.waves.get(&t.uri).filter(|w| !w.is_empty()) {
                    let samples = w.clone();
                    return cell.child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| paint_wave(bounds, &samples, window),
                        )
                        .w_full()
                        .h(px(30.)),
                    );
                }
            }
            Released | Added => {
                let date = if c == Released {
                    library.release(t)
                } else if let Some(entry) = self.playlist_entry(index) {
                    &entry.date
                } else {
                    &t.date
                };
                if !date.is_empty() {
                    return cell.child(label(tr::short_date(date), 14., SUB));
                }
            }
            _ => {}
        }
        cell.child(label("—", 14., SUB))
    }
}

fn paint_wave(bounds: Bounds<Pixels>, samples: &[[u8; 3]], window: &mut Window) {
    // Draw the three overlapping envelopes in frequency order.
    for (band, color) in [0x315bde, 0xd78c3d, 0xffebce].into_iter().enumerate() {
        let mut shape = PathBuilder::fill();
        shape.move_to(point(bounds.left(), bounds.bottom()));
        // Preserve the quieter mids and highs over a bass-heavy track.
        let gain = [1.0, 1.48, 1.85][band];
        for (i, sample) in samples.iter().enumerate() {
            let x = i as f32 / (samples.len() - 1).max(1) as f32;
            shape.line_to(point(
                bounds.left() + bounds.size.width * x,
                bounds.bottom() - bounds.size.height * (sample[band] as f32 * gain / 255.).min(1.),
            ));
        }
        shape.line_to(point(bounds.right(), bounds.bottom()));
        shape.close();
        if let Ok(path) = shape.build() {
            window.paint_path(path, rgb(color))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Bpm, Column, Columns, Key, Layout, Page, Player, Released, Sort, Spot, Waveform};
    use gpui::{
        Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext, VisualTestContext,
        point, px, size,
    };

    fn click(cx: &mut VisualTestContext, id: &'static str) {
        let target = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        cx.simulate_mouse_move(target.center(), None, Modifiers::default());
        cx.simulate_click(target.center(), Modifiers::default());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn playlist_plays_is_optional_and_independent_of_duration(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(760.), px(900.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("column-Plays").is_none());
        click(cx, "column-options");
        click(cx, "toggle-Plays");
        cx.simulate_keystrokes("escape");
        let plays = cx.debug_bounds("column-Plays").unwrap();
        assert!(cx.debug_bounds("column-Duration").unwrap().bottom() <= plays.top());
        click(cx, "column-Duration");
        assert_eq!(spot.read_with(cx, |s, _| s.sort), Sort::Duration);
        click(cx, "column-options");
        click(cx, "toggle-Duration");
        cx.simulate_keystrokes("escape");
        click(cx, "column-Plays");
        assert_eq!(spot.read_with(cx, |s, _| s.sort), Sort::Plays);
        click(cx, "column-options");
        click(cx, "toggle-Plays");
        spot.read_with(cx, |s, _| {
            assert!(!s.player.prefs.settings.columns.0.contains(&Column::Plays));
            assert_eq!(s.sort, Sort::Custom);
        });
    }

    #[gpui::test]
    fn plays_heading_and_values_keep_their_hit_targets_across_tables(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.prefs.settings.columns.toggle(Column::Plays);
            for (id, plays) in [(1, 999), (2, 5_289_123_456), (3, 999), (4, u64::MAX)] {
                let uri = format!("spotify:track:{id:022}");
                p.tracks[id].uri = uri.clone();
                p.catalog.plays.insert(uri, plays);
            }
            p.prefs.playlists[0].tracks = (0..5).collect();
            for section in [0, 2, 3] {
                let n = p.catalog.sections[section].1.ids[0];
                p.catalog.entries[n].data.ids = (0..5).collect();
            }
            Spot::new(w, cx, p)
        });
        let [playlist, album, artist] = spot.read_with(cx, |s, _| {
            [0, 2, 3].map(|i| Page::Media(s.player.catalog.sections[i].1.ids[0]))
        });
        for (width, dense) in [(760., true), (1800., false)] {
            cx.simulate_resize(size(px(width), px(1000.)));
            for page in [Page::List(0), playlist, album, artist] {
                spot.update(cx, |s, cx| {
                    s.player.prefs.settings.dense = dense;
                    s.player.current = 0;
                    s.change(page, cx);
                    cx.notify();
                });
                cx.run_until_parked();
                for (step, expected) in [[4, 2, 1, 3, 0], [1, 3, 2, 4, 0], [0, 1, 2, 3, 4]]
                    .into_iter()
                    .enumerate()
                {
                    let cell = cx.debug_bounds("column-cell-Plays").unwrap();
                    let target = cx.debug_bounds("column-Plays").unwrap();
                    let value = cx.debug_bounds("track-plays-0").unwrap();
                    let text = cx.debug_bounds("track-plays-text-0").unwrap();
                    if page == artist {
                        assert!(cx.debug_bounds("popular-heading").unwrap().right() <= cell.left());
                    }
                    assert!(target.left() >= cell.left() && target.right() <= cell.right());
                    assert!(target.top() >= cell.top() && target.bottom() <= cell.bottom());
                    assert!(text.left() >= value.left() && text.right() <= value.right());
                    assert!(
                        (target.right() - text.right()).abs() <= px(1.),
                        "{page:?} {width} {target:?} {text:?}"
                    );
                    let x = if step == 0 {
                        target.left() + px(1.)
                    } else {
                        target.right() - px(1.)
                    };
                    let pos = point(x, target.center().y);
                    cx.simulate_mouse_move(pos, None, Modifiers::default());
                    assert_eq!(cx.debug_bounds("column-Plays").unwrap(), target);
                    let label = cx.debug_bounds("highlighted-sort").unwrap();
                    assert!(label.left() >= target.left() && label.right() <= target.right());
                    cx.simulate_click(pos, Modifiers::default());
                    spot.read_with(cx, |s, _| {
                        assert_eq!(s.rows, expected, "{page:?} {width} step {step}");
                        assert!(s.selected.is_none());
                    });
                }
                // Clicks on the number behave like the rest of the track row.
                let text = cx.debug_bounds("track-plays-text-2").unwrap();
                let row = cx.debug_bounds("track-2").unwrap();
                assert!(text.top() >= row.top() && text.bottom() <= row.bottom());
                let position = point(text.right() - px(1.), text.center().y);
                cx.simulate_click(position, Modifiers::default());
                assert_eq!(spot.read_with(cx, |s, _| s.selected), Some(2));
                cx.simulate_event(MouseDownEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 2,
                    ..Default::default()
                });
                cx.simulate_event(MouseUpEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 2,
                    ..Default::default()
                });
                assert_eq!(spot.read_with(cx, |s, _| s.player.current), 2);
            }
        }
    }

    #[test]
    fn standard_playlist_keeps_the_title_readable_between_two_sidebars() {
        let visible = |width| {
            Layout::new(width, &Columns::default())
                .cells
                .into_iter()
                .map(|(c, _)| c)
                .collect::<Vec<_>>()
        };
        assert!(visible(528.).is_empty());
        assert_eq!(visible(628.), [Column::Album]);
        assert_eq!(visible(720.), [Column::Album, Column::Added]);
    }

    #[test]
    fn all_columns_fit_a_desktop_table_and_the_latest_survives_narrowing() {
        let all = Columns(
            Column::ALL
                .into_iter()
                .filter(|c| !matches!(c, Column::AddedBy | Column::Plays))
                .collect(),
        );
        let layout = Layout::new(1030., &all);
        assert!(layout.duration);
        assert_eq!(layout.cells.len(), 6);
        for col in [Bpm, Key, Waveform, Released] {
            let mut columns = Columns::default();
            columns.toggle(col);
            let layout = Layout::new(696., &columns);
            assert_eq!(layout.cells.len(), 3);
            assert!(
                Layout::new(510., &columns)
                    .cells
                    .iter()
                    .any(|(c, _)| *c == col)
            );
        }
    }

    #[test]
    fn shared_playlists_keep_avatars_after_dropping_dates_and_names() {
        use Column::{Added, AddedBy, Album, Duration};
        let columns = Columns(vec![Album, Added, Duration, AddedBy]);
        let cells = |width| Layout::new(width, &columns).cells;
        assert_eq!(
            cells(1008.).iter().map(|(c, _)| *c).collect::<Vec<_>>(),
            [Album, AddedBy, Added]
        );
        assert_eq!(
            cells(840.).iter().map(|(c, _)| *c).collect::<Vec<_>>(),
            [Album, AddedBy]
        );
        assert_eq!(cells(420.), [(AddedBy, 46.)]);
        let all = Layout::new(1300., &Columns(Column::ALL.to_vec()));
        assert_eq!(all.cells.len(), 7);
        assert!(all.duration);
        assert!(all.plays_width > 0. && !all.stacked);
    }
}
