use super::*;
use crate::mix::{Column, Columns};
use Column::*;

pub(super) struct Layout {
    pub cells: Vec<(Column, f32)>,
    pub duration: bool,
}
impl Layout {
    pub fn new(width: f32, columns: &Columns) -> Self {
        let duration = columns.0.contains(&Duration);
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
        let mut room = width
            - 2. * (content_inset(width) + 10.)
            - 40.
            - 2. * 46.
            - if duration { 59. } else { 0. }
            - title;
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
                Duration => continue,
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
        Self { cells, duration }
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
    use super::{Bpm, Column, Columns, Key, Layout, Released, Waveform};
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
                .filter(|c| *c != Column::AddedBy)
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
    }
}
