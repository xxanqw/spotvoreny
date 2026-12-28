//! Attribution belongs to a playlist occurrence. A track can appear twice,
//! with different contributors, or appear in several playlists at once.
use crate::{account, model::Id};
use futures_util::{StreamExt, stream};
use librespot_core::Session;
use librespot_protocol::playlist4_external::{FormatListAttribute, SelectedListContent};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub image: String,
}

impl User {
    pub fn new(id: &str, name: &str, image: &str) -> Option<Self> {
        let id = id.strip_prefix("spotify:user:").unwrap_or(id).trim();
        if matches!(id, "" | "." | ".." | "spotify")
            || id.len() > 256
            || id.chars().any(char::is_control)
        {
            return None;
        }
        let image = if reqwest::Url::parse(image).is_ok_and(|url| crate::assets::spotify_art(&url))
        {
            image
        } else {
            ""
        };
        Some(Self {
            id: id.into(),
            name: name.trim().into(),
            image: image.into(),
        })
    }
}

pub const PROFILE_BATCH: usize = 6;

async fn profile(session: &Session, id: &str) -> Option<User> {
    let url = account::profile_url(id)?;
    let segment = url.path().strip_prefix("/user/")?;
    let path = format!(
        "/user-profile-view/v3/profile/{segment}?playlist_limit=0&artist_limit=0&episode_limit=0"
    );
    let bytes = session
        .spclient()
        .request(&reqwest::Method::GET, &path, None, None)
        .await
        .ok()?;
    let data: Value = serde_json::from_slice(&bytes).ok()?;
    if data["uri"].as_str()?.strip_prefix("spotify:user:")? != id {
        return None;
    }
    User::new(
        id,
        data["name"].as_str()?,
        data["image_url"].as_str().unwrap_or_default(),
    )
}

pub async fn profiles(session: &Session, ids: Vec<String>) -> Vec<User> {
    stream::iter(ids.into_iter().take(PROFILE_BATCH))
        .map(|id| async move { profile(session, &id).await })
        .buffer_unordered(3)
        .filter_map(std::future::ready)
        .collect()
        .await
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reason {
    Added,
    Track,
    Artist,
    Blend,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credit {
    pub user: User,
    pub reason: Reason,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attribution {
    pub people: Vec<Credit>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub date: String,
}

pub fn added_by(user: Option<User>) -> Attribution {
    Attribution {
        people: user
            .into_iter()
            .map(|user| Credit {
                user,
                reason: Reason::Added,
            })
            .collect(),
        date: String::new(),
    }
}

pub fn web(row: &Value) -> Attribution {
    let by = &row["added_by"];
    let id = by["id"]
        .as_str()
        .or_else(|| by["uri"].as_str()?.strip_prefix("spotify:user:"));
    let mut entry = added_by(id.and_then(|id| {
        User::new(
            id,
            by["display_name"].as_str().unwrap_or_default(),
            &account::art(&by["images"]),
        )
    }));
    entry.date = row["added_at"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .take(10)
        .collect();
    entry
}

// The playlist snapshot can contain thousands of entries while we only
// resolve metadata for the first 30. A later contributor still counts.
pub fn authors(raw: &SelectedListContent) -> Vec<User> {
    let mut ids = std::collections::HashSet::new();
    let mut people = raw
        .contents
        .items
        .iter()
        .map(|row| row.attributes.added_by())
        .filter(|&id| ids.insert(id))
        .filter_map(|id| User::new(id, "", ""))
        .collect::<Vec<_>>();
    if let Some(owner) = people.iter().position(|u| u.id == raw.owner_username()) {
        people[..=owner].rotate_right(1);
    }
    people
}

fn attr<'a>(attrs: &'a [FormatListAttribute], key: &str) -> Option<&'a str> {
    attrs.iter().find(|kv| kv.key() == key).map(|kv| kv.value())
}

pub fn item(raw: &SelectedListContent, position: usize) -> Attribution {
    let Some(row) = raw.contents.items.get(position) else {
        return Attribution::default();
    };
    if raw.owner_username() != "spotify" {
        let mut entry = added_by(User::new(row.attributes.added_by(), "", ""));
        let ms = row.attributes.timestamp();
        if ms > 0
            && let Ok(timestamp) = librespot_core::date::Date::from_timestamp_ms(ms)
        {
            entry.date = timestamp.date().to_string();
        }
        return entry;
    }
    // A Blend's added_by is only one of the participants. It cannot tell
    // whether they listened to this track or just to the artist.
    if raw.attributes.format() != "blend" {
        return Attribution::default();
    }
    Attribution {
        people: blend(
            &row.attributes.format_attributes,
            &raw.attributes.format_attributes,
        ),
        date: String::new(),
    }
}

fn blend(attrs: &[FormatListAttribute], list: &[FormatListAttribute]) -> Vec<Credit> {
    let kinds = attr(attrs, "multiUserAttributionType").unwrap_or_default();
    let mut result = Vec::new();
    let mut push = |index: usize, user: User, description: Option<&str>| {
        if result.iter().any(|c: &Credit| c.user.id == user.id) {
            return;
        }
        let matches = |key| description.is_some() && description == attr(list, key);
        let reason = match kinds.split(',').nth(index) {
            Some("TRACK_ATTRIBUTION") => Reason::Track,
            Some("ARTIST_ATTRIBUTION") => Reason::Artist,
            _ if matches("track_attributed_desc") => Reason::Track,
            _ if matches("artist_attributed_desc") => Reason::Artist,
            _ if matches("user_added_desc") => Reason::Added,
            _ => Reason::Blend,
        };
        result.push(Credit { user, reason });
    };
    if let Some(value) = attr(attrs, "multiUserAttributionMetadata")
        && let Ok(data) = serde_json::from_str::<Value>(value)
        && let Some(users) = data["attributed_users"].as_array()
    {
        for (i, u) in users.iter().enumerate() {
            if let Some(user) = User::new(
                u["username"].as_str().unwrap_or_default(),
                u["display_name"].as_str().unwrap_or_default(),
                u["image_url"].as_str().unwrap_or_default(),
            ) {
                push(i, user, u["description"].as_str());
            }
        }
    } else if let Some(ids) = attr(attrs, "multiUserAttributionUsernamesV2") {
        // Use the member directory by ID. Display names can contain commas.
        for (i, id) in ids.split(',').enumerate() {
            let field = |key| attr(list, &format!("blend.userinfo-{id}.{key}")).unwrap_or_default();
            if let Some(user) = User::new(id, field("name"), field("profileimage")) {
                push(i, user, None);
            }
        }
    }
    result
}

#[derive(Clone, Default)]
pub struct Credits {
    rows: Vec<Attribution>,
    authors: Vec<User>,
    seen: std::collections::HashSet<String>,
    social: bool,
}

impl Credits {
    // Count distinct credited users across the entire loaded playlist, never
    // just the filtered rows or the current page. An editable list can have
    // a single contributor even when collaboration is enabled.
    pub fn append(&mut self, start: usize, rows: Vec<Attribution>) {
        if start == 0 {
            *self = Self::default();
        }
        if rows.is_empty() {
            return;
        }
        for entry in &rows {
            if let Some(person) = entry.people.first() {
                if person.reason != Reason::Added || entry.people.len() > 1 {
                    self.social = true;
                } else {
                    self.remember(&person.user);
                }
            }
        }
        self.rows.resize_with(start, Attribution::default);
        self.rows.extend(rows);
    }

    pub fn visible(&self) -> bool {
        self.social || self.authors.len() > 1
    }

    fn remember(&mut self, user: &User) {
        if !self.seen.contains(&user.id) {
            self.seen.insert(user.id.clone());
            self.authors.push(user.clone());
        }
    }

    pub fn include_authors(&mut self, authors: &[User]) {
        for user in authors {
            self.remember(user);
        }
        if let Some(owner) = authors.first()
            && let Some(i) = self.authors.iter().position(|a| a.id == owner.id)
        {
            self.authors[..=i].rotate_right(1);
        }
    }

    pub fn authors(&self) -> impl ExactSizeIterator<Item = &User> {
        self.authors.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&Attribution> {
        self.rows.get(index)
    }

    pub fn remove(&mut self, ids: &[Id], id: Id) {
        let rows = std::mem::take(&mut self.rows);
        let kept = rows
            .into_iter()
            .zip(ids)
            .filter_map(|(row, &n)| (n != id).then_some(row))
            .collect();
        self.append(0, kept);
    }
}

// Stable sorting and filtering preserve the relative order of equal track
// IDs. Smart Shuffle may add suggestions with no source occurrence at all.
pub fn positions(source: &[Id], displayed: &[Id]) -> Vec<usize> {
    if source == displayed {
        return vec![];
    }
    // Link duplicate occurrences without allocating a vector per unique ID.
    let mut positions = HashMap::<Id, usize>::with_capacity(source.len());
    let mut next = vec![usize::MAX; source.len()];
    for (i, &id) in source.iter().enumerate().rev() {
        if let Some(later) = positions.insert(id, i) {
            next[i] = later;
        }
    }
    displayed
        .iter()
        .map(|id| {
            let Some(i) = positions.get_mut(id) else {
                return usize::MAX;
            };
            let Some(&later) = next.get(*i) else {
                return usize::MAX;
            };
            std::mem::replace(i, later)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use librespot_protocol::playlist4_external::Item;
    use serde_json::json;

    fn field(key: &str, value: &str) -> FormatListAttribute {
        let mut a = FormatListAttribute::default();
        a.set_key(key.into());
        a.set_value(value.into());
        a
    }

    fn playlist(
        owner: &str,
        format: &str,
        attributes: Vec<FormatListAttribute>,
    ) -> SelectedListContent {
        let mut list = SelectedListContent::default();
        list.set_owner_username(owner.into());
        list.attributes
            .mut_or_insert_default()
            .set_format(format.into());
        let mut row = Item::default();
        let data = row.attributes.mut_or_insert_default();
        data.set_added_by("owner".into());
        data.set_timestamp(1_735_689_600_000);
        data.format_attributes = attributes;
        list.contents.mut_or_insert_default().items.push(row);
        list
    }

    #[test]
    fn blend_pairs_each_person_with_their_own_listening_reason() {
        let value = json!({"attributed_users":[
            {"username":"first","display_name":"A, B","image_url":"https://i.scdn.co/image/photo"},
            {"username":"second","display_name":"Sam","image_url":"file:///tmp/no"},
            {"username":"first","display_name":"Duplicate"},
            {"display_name":"Unknown"}
        ]});
        let mut list = playlist(
            "spotify",
            "blend",
            vec![
                field("multiUserAttributionMetadata", &value.to_string()),
                field(
                    "multiUserAttributionType",
                    "ARTIST_ATTRIBUTION,TRACK_ATTRIBUTION",
                ),
            ],
        );
        let entry = item(&list, 0);
        assert_eq!(entry.people.len(), 2);
        assert_eq!(entry.people[0].reason, Reason::Artist);
        assert_eq!(entry.people[0].user.name, "A, B");
        assert_eq!(entry.people[0].user.image, "https://i.scdn.co/image/photo");
        assert_eq!(entry.people[1].reason, Reason::Track);
        assert!(entry.people[1].user.image.is_empty());
        assert!(entry.date.is_empty());
        list.attributes
            .mut_or_insert_default()
            .set_format("daily-mix".into());
        assert!(item(&list, 0).people.is_empty());
        list.set_owner_username("human".into());
        list.attributes
            .mut_or_insert_default()
            .set_name("A + B".into());
        let entry = item(&list, 0);
        assert_eq!(entry.people.len(), 1);
        assert_eq!(entry.people[0].reason, Reason::Added);
        assert_eq!(entry.people[0].user.id, "owner");
        assert_eq!(entry.date, "2025-01-01");
    }

    #[test]
    fn blend_recovers_from_bad_json_without_guessing_from_added_by() {
        let mut list = playlist(
            "spotify",
            "blend",
            vec![field("multiUserAttributionMetadata", "{")],
        );
        assert!(item(&list, 0).people.is_empty());
        list.attributes
            .mut_or_insert_default()
            .format_attributes
            .extend([
                field("blend.userinfo-a.name", "Asha"),
                field("blend.userinfo-b.name", "Bo, B"),
            ]);
        list.contents.mut_or_insert_default().items[0]
            .attributes
            .mut_or_insert_default()
            .format_attributes
            .push(field("multiUserAttributionUsernamesV2", "b,a"));
        let entry = item(&list, 0);
        assert_eq!(entry.people[0].user.name, "Bo, B");
        assert_eq!(entry.people[1].user.name, "Asha");
        assert_eq!(entry.people[0].reason, Reason::Blend);
        assert!(item(&list, 99).people.is_empty());
    }

    #[test]
    fn a_single_author_even_with_unknown_rows_never_enables_credits() {
        let a = web(&json!({"added_by":{"id":"a","display_name":"Alex"}}));
        let b = web(&json!({"added_by":{"uri":"spotify:user:b","display_name":"Alex"}}));
        let mut c = Credits::default();
        c.append(
            0,
            vec![a.clone(), web(&json!({"added_by":null})), a.clone()],
        );
        assert!(!c.visible());
        c.append(3, vec![web(&json!({"added_by":{"id":"spotify"}}))]);
        assert!(!c.visible());
        c.append(4, vec![b.clone()]);
        assert!(c.visible());
        assert_eq!(c.authors().len(), 2);
        assert_eq!(c.get(4), Some(&b));
        c.remove(&[0, 1, 2, 3, 4], 4);
        assert!(!c.visible());
        c.append(0, vec![b]);
        assert_eq!(c.authors().len(), 1);
        assert!(!c.visible());
    }

    #[test]
    fn shared_snapshot_includes_a_later_author_without_crediting_an_absent_owner() {
        let mut raw = playlist("owner", "", vec![]);
        let rows = &mut raw.contents.mut_or_insert_default().items;
        rows[0]
            .attributes
            .mut_or_insert_default()
            .set_added_by("guest".into());
        assert_eq!(authors(&raw).len(), 1);
        let rows = &mut raw.contents.mut_or_insert_default().items;
        rows.resize(35, rows[0].clone());
        rows[34]
            .attributes
            .mut_or_insert_default()
            .set_added_by("owner".into());
        let mut credits = Credits::default();
        credits.append(0, vec![item(&raw, 0); 30]);
        assert!(!credits.visible());
        credits.include_authors(&authors(&raw));
        assert!(credits.visible());
        assert_eq!(
            credits.authors().map(|u| u.id.as_str()).collect::<Vec<_>>(),
            ["owner", "guest"]
        );
        assert_eq!(credits.get(0).unwrap().people[0].user.id, "guest");
    }

    #[test]
    fn occurrence_positions_skip_suggestions_and_preserve_filtered_duplicates() {
        assert_eq!(
            positions(&[0, 1, 0, 2], &[1, 0, 7, 0]),
            [1, 0, usize::MAX, 2]
        );
        assert!(positions(&[2, 1], &[2, 1]).is_empty());
    }
}
