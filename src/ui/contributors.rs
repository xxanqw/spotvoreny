use super::*;
use crate::playlist::credits::{Attribution, Credit, PROFILE_BATCH, Reason, User};

impl Spot {
    pub(crate) fn has_contributors(&self) -> bool {
        self.player
            .credits(self.page)
            .is_some_and(|(_, c)| c.visible())
    }

    pub(super) fn playlist_entry(&self, index: usize) -> Option<&Attribution> {
        let (_, credits) = self.player.credits(self.page)?;
        let position = self.credit_positions.get(index).copied().unwrap_or(index);
        credits.get(position)
    }

    pub(crate) fn contributor<'a>(&'a self, user: &'a User) -> (&'a str, &'a str) {
        if let Some(l) = &self.live {
            if user.id == l.user_id && !l.profile.is_empty() {
                return (
                    &l.profile,
                    if l.avatar.is_empty() {
                        &user.image
                    } else {
                        &l.avatar
                    },
                );
            }
            if let Some(profile) = l.contributors.get(&user.id)
                && !profile.name.is_empty()
            {
                return (
                    &profile.name,
                    if profile.image.is_empty() {
                        &user.image
                    } else {
                        &profile.image
                    },
                );
            }
        }
        let name = if !user.name.is_empty() {
            &user.name
        } else if let Page::List(i) = self.page
            && let Some(list) = self.player.prefs.playlists.get(i)
            && list.owner_id == user.id
            && !list.owner.is_empty()
        {
            &list.owner
        } else {
            &user.id
        };
        (name, &user.image)
    }

    pub(super) fn load_contributors(&self, visible: std::ops::Range<usize>) {
        let Some(l) = self.live.as_ref() else { return };
        if !l.metadata_ready
            || l.contributors_busy.get()
            || l.contributors_retry
                .is_some_and(|at| at > std::time::Instant::now())
        {
            return;
        }
        let Some((_, credits)) = self.player.credits(self.page) else {
            return;
        };
        let users = visible
            .filter_map(|index| self.playlist_entry(index))
            .flat_map(|entry| entry.people.iter().map(|c| &c.user));
        // Resolve unique visible authors first. A Blend already supplies names
        // and images, and the current account has its own cached profile.
        let mut ids = Vec::new();
        for user in users.chain(credits.authors().take(if self.sort == Sort::AddedBy {
            usize::MAX
        } else {
            3
        })) {
            if user.name.is_empty()
                && user.id != l.user_id
                && !l.contributors.contains_key(&user.id)
                && !ids.contains(&user.id)
            {
                ids.push(user.id.clone());
                if ids.len() == PROFILE_BATCH {
                    break;
                }
            }
        }
        if !ids.is_empty() {
            l.contributors_busy.set(true);
            l.request(account::Request::Contributors(ids));
        }
    }

    pub(super) fn contributor_summary(
        &self,
        budget: f32,
        size: f32,
        window: &Window,
        cx: &Cx,
    ) -> Option<(Div, f32)> {
        let (_, credits) = self.player.credits(self.page)?;
        let count = credits.authors().len();
        if self.spotify_playlist() || count < 2 || budget < 46. {
            return None;
        }
        let mut line = row()
            .flex_none()
            .debug_selector(|| "playlist-contributors".into());
        let shown = count.min(if budget >= 100. { 3 } else { 2 });
        let mut used = 2. + shown as f32 * 22.;
        let mut names = Vec::new();
        for (i, person) in credits.authors().take(shown).enumerate() {
            let (name, image) = self.contributor(person);
            names.push(name);
            let id = ("playlist-contributor", i);
            let profile = if self.live.as_ref().is_some_and(|l| l.user_id == person.id) {
                clickable(id, Cmd::Go(Page::Profile), cx)
            } else {
                row().id(id)
            };
            let profile = profile
                .flex_none()
                .size(px(24.))
                .debug_selector(move || format!("playlist-contributor-{i}"))
                .when(i > 0, |s| s.ml(px(-2.)))
                .child(person_avatar(name, image, 24.));
            line = line.child(full_text_tip(profile, name));
        }
        let mut label_text = names.join(", ");
        if count > shown {
            label_text.push_str(&format!(" +{}", count - shown));
        }
        let text = single_line(&label_text, budget - used - 8., size, window);
        if budget - used > 46. && !text.is_empty() {
            let width = text_width(&text, size, window).ceil() + 2.;
            used += width + 6.;
            let label = label(text, size, INK)
                .id("playlist-contributor-names")
                .w(px(width))
                .flex_none()
                .ml(px(6.));
            line = line.child(full_text_tip(label, &label_text));
        }
        Some((line.w(px(used)), used))
    }

    fn credit_tip(&self, credit: &Credit) -> String {
        let (name, _) = self.contributor(&credit.user);
        match credit.reason {
            Reason::Track => format!("{name} · {}", tr::listened_track()),
            Reason::Artist => format!("{name} · {}", tr::listened_artist()),
            Reason::Blend => format!("{} {name}", tr::made_for()),
            Reason::Added => name.to_owned(),
        }
    }

    pub(super) fn contributor_cell(&self, index: usize, width: f32, window: &Window) -> Div {
        let empty = row()
            .debug_selector(move || format!("value-AddedBy-{index}"))
            .flex_none()
            .w(px(width))
            .overflow_hidden();
        let Some(entry) = self.playlist_entry(index).filter(|e| !e.people.is_empty()) else {
            return empty;
        };
        let people = &entry.people;
        let size = if self.player.prefs.settings.dense {
            20.
        } else {
            24.
        };
        let slots = (((width - 2.) / (size - 2.)).floor() as usize).max(1);
        let limit = if people.len() > slots {
            slots - 1
        } else {
            people.len()
        };
        let show_name = !self.spotify_playlist() && people.len() == 1 && width > 46.;
        let mut stack = row().id(("contributors", index)).max_w_full().flex_none();
        for (i, person) in people[..limit].iter().enumerate() {
            let (name, image) = self.contributor(&person.user);
            let mut item = row()
                .id(("contributor", i))
                .debug_selector(move || format!("contributor-{index}-{i}"))
                .flex_none()
                .gap(px(8.))
                .when(i > 0, |s| s.ml(px(-2.)))
                .child(person_avatar(name, image, size));
            if show_name {
                let text = single_line(name, width - size - 10., 14., window);
                item = item.child(label(text, 14., SUB));
            }
            stack = stack.child(full_text_tip(item, &self.credit_tip(person)));
        }
        if limit < people.len() {
            let tip = people[limit..]
                .iter()
                .map(|p| self.credit_tip(p))
                .collect::<Vec<_>>()
                .join(" • ");
            let rest = row()
                .id("remaining")
                .debug_selector(move || format!("contributors-more-{index}"))
                .size(px(size))
                .rounded_full()
                .bg(rgb(0x424242))
                .justify_center()
                .when(limit > 0, |s| s.ml(px(-2.)))
                .child(bold(format!("+{}", people.len() - limit), 11., INK));
            stack = stack.child(full_text_tip(rest, &tip));
        }
        empty.child(stack)
    }
}

fn person_avatar(name: &str, image: &str, size: f32) -> Div {
    const COLORS: [u32; 6] = [0x9be2bd, 0xffc880, 0xc3b4ff, 0xf6a7c7, 0x9cc7ff, 0xf5df85];
    let color = name
        .bytes()
        .fold(0usize, |n, b| n.wrapping_mul(31).wrapping_add(b as usize));
    avatar(name, image, size).bg(rgb(COLORS[color % COLORS.len()]))
}

#[cfg(test)]
mod tests {
    use super::{Attribution, Credit, Item, Kind, Page, Player, Reason, Spot, Target, User, tr};
    use crate::{
        catalog::Batch,
        playlist::{Info, credits::web},
    };
    use gpui::{Modifiers, TestAppContext, VisualTestContext, px, size};
    use serde_json::json;

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"));
        cx.simulate_mouse_move(bounds.center(), None, Modifiers::default());
        cx.simulate_click(bounds.center(), Modifiers::default());
        cx.run_until_parked();
    }

    fn entry(name: &str, day: u8) -> Attribution {
        web(
            &json!({"added_by":{"id":name,"display_name":name},"added_at":format!("2025-01-{day:02}T00:00:00Z")}),
        )
    }

    #[gpui::test]
    fn authors_and_dates_sort_per_occurrence_and_survive_filtering(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut player = Player::demo();
            player.prefs.settings.disable_now_playing = true;
            player.tracks[0].title = "Twice".into();
            player.tracks[1].title = "Once".into();
            let list = &mut player.prefs.playlists[0];
            list.tracks = vec![0, 1, 0];
            list.credits
                .append(0, vec![entry("Zoë", 2), entry("Ana", 1), entry("Ana", 3)]);
            Spot::new(w, cx, player)
        });
        cx.simulate_resize(size(px(1800.), px(860.)));
        cx.run_until_parked();
        let displayed = |cx: &mut VisualTestContext| {
            spot.read_with(cx, |s, _| {
                s.rows
                    .iter()
                    .enumerate()
                    .map(|(i, &id)| {
                        let row = s.playlist_entry(i).unwrap();
                        (id, row.people[0].user.name.clone(), row.date.clone())
                    })
                    .collect::<Vec<_>>()
            })
        };
        assert!(cx.debug_bounds("playlist-contributors").is_some());
        assert!(cx.debug_bounds("contributor-0-0").is_some());
        assert!(cx.debug_bounds("column-AddedBy").is_some());
        assert!(cx.debug_bounds("column-Date").is_some());
        let custom = displayed(cx);
        assert_eq!(custom[0].1, "Zoë");
        assert_eq!(custom[2].1, "Ana");
        click(cx, "column-AddedBy");
        assert_eq!(
            displayed(cx),
            [custom[1].clone(), custom[2].clone(), custom[0].clone()]
        );
        click(cx, "column-Date");
        assert_eq!(
            displayed(cx),
            [custom[2].clone(), custom[0].clone(), custom[1].clone()]
        );
        click(cx, "column-Title");
        assert_eq!(
            displayed(cx),
            [custom[1].clone(), custom[0].clone(), custom[2].clone()]
        );
        spot.update(cx, |s, cx| {
            s.filter_open = true;
            s.filter.update(cx, |f, cx| f.set("Once", cx));
            s.invalidate();
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(displayed(cx), [custom[1].clone()]);
        assert!(cx.debug_bounds("column-AddedBy").is_some());
        let title_width = cx.debug_bounds("column-cell-Title").unwrap().size.width;
        click(cx, "column-options");
        click(cx, "toggle-AddedBy");
        assert!(spot.read_with(cx, |s, _| s.player.prefs.settings.hide_contributors));
        // GPUI retains old debug selectors. Check the current title geometry.
        assert!(cx.debug_bounds("column-cell-Title").unwrap().size.width > title_width);
        click(cx, "toggle-AddedBy");
        assert_eq!(
            cx.debug_bounds("column-cell-Title").unwrap().size.width,
            title_width
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        spot.update(cx, |s, cx| {
            s.player.prefs.playlists[0].remove(0);
            s.player.prefs.playlists[0].collaborative = true;
            s.invalidate();
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(displayed(cx), [custom[1].clone()]);
        assert!(!spot.read_with(cx, |s, _| s.has_contributors()));
        assert!(cx.debug_bounds("column-cell-Title").unwrap().size.width > title_width);
    }

    #[gpui::test]
    fn single_author_collaborative_list_does_not_offer_an_author_column(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            let list = &mut p.prefs.playlists[0];
            list.collaborative = true;
            list.credits
                .append(0, vec![entry("Ana", 1); list.tracks.len()]);
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(1800.), px(860.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("column-Date").is_some());
        assert!(cx.debug_bounds("column-AddedBy").is_none());
        assert!(cx.debug_bounds("playlist-contributors").is_none());
        assert!(cx.debug_bounds("contributor-0-0").is_none());
        click(cx, "column-options");
        assert!(cx.debug_bounds("toggle-AddedBy").is_none());
    }

    #[gpui::test]
    fn blend_shows_both_independent_hints_without_date_or_false_author(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.prefs.settings.disable_now_playing = true;
            p.tracks[0].uri = "spotify:track:0000000000000000000001".into();
            p.tracks[1].uri = "spotify:track:0000000000000000000002".into();
            let n = p.catalog.add(Item {
                name: "Test".into(),
                kind: Kind::Playlist,
                uri: "spotify:playlist:1111111111111111111111".into(),
                art: 1,
                image: String::new(),
                subtitle: "Spotify".into(),
            });
            let person = |name, reason| Credit {
                user: User::new(name, name, "").unwrap(),
                reason,
            };
            let a = person("Asha", Reason::Track);
            let b = person("Bo", Reason::Artist);
            p.catalog.apply(
                Target::Detail(n),
                0,
                Batch {
                    playlist: Some(Box::new(Info {
                        spotify: true,
                        personalized: true,
                        total: 3,
                        ..Default::default()
                    })),
                    credits: vec![
                        Attribution {
                            people: vec![a.clone(), b.clone()],
                            ..Default::default()
                        },
                        Attribution {
                            people: vec![b],
                            ..Default::default()
                        },
                    ],
                    next: Some(2),
                    ..Default::default()
                },
                vec![0, 1],
            );
            p.catalog.apply(
                Target::Detail(n),
                2,
                Batch {
                    credits: vec![Attribution {
                        people: vec![a],
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                vec![0],
            );
            let mut s = Spot::new(w, cx, p);
            s.page = Page::Media(n);
            s
        });
        for width in [1900., 940., 760.] {
            cx.simulate_resize(size(px(width), px(860.)));
            cx.run_until_parked();
            let a = cx.debug_bounds("contributor-0-0").unwrap();
            let b = cx.debug_bounds("contributor-0-1").unwrap();
            assert!(a.left() < b.left() && b.left() < a.right());
            assert!(cx.debug_bounds("column-AddedBy").is_some());
            assert!(cx.debug_bounds("column-Date").is_none());
            assert!(cx.debug_bounds("contributor-1-1").is_none());
            assert!(cx.debug_bounds("playlist-contributors").is_none());
            assert!(b.right() < cx.debug_bounds("track-duration-0").unwrap().left());
        }
        spot.read_with(cx, |s, _| {
            let first = &s.playlist_entry(0).unwrap().people;
            assert_eq!(
                s.credit_tip(&first[0]),
                format!("Asha · {}", tr::listened_track())
            );
            assert_eq!(
                s.credit_tip(&first[1]),
                format!("Bo · {}", tr::listened_artist())
            );
            assert_eq!(s.playlist_entry(2).unwrap().people[0].user.name, "Asha");
        });
        spot.update(cx, |s, cx| {
            let Page::Media(n) = s.page else { panic!() };
            let key = s.hidden_key(n);
            let uri = s.player.tracks[0].uri.clone();
            s.player
                .prefs
                .settings
                .hidden_tracks
                .entry(key)
                .or_default()
                .insert(uri);
            s.invalidate();
            cx.notify();
        });
        cx.run_until_parked();
        spot.read_with(cx, |s, _| {
            assert_eq!(s.rows, [1]);
            assert_eq!(s.playlist_entry(0).unwrap().people[0].user.name, "Bo");
        });
    }
}
