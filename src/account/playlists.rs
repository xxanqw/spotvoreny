use super::*;
use crate::i18n as tr;

pub enum AddItems {
    Track(String),
    Playlist(String),
    Liked,
}

pub enum AddTo {
    New(String),
    Existing(String),
}

// Keep one entry per source row until all pages have arrived. Null and local
// items still count towards the next Spotify offset.
fn read_page(page: &Value, uris: &mut Vec<String>, total: &mut Option<usize>) -> Result<bool> {
    let rows = page["items"].as_array().context("missing playlist items")?;
    let count = page["total"].as_u64().context("missing total")? as usize;
    ensure!(*total.get_or_insert(count) == count, "playlist changed");
    if let Some(offset) = page["offset"].as_u64() {
        ensure!(offset as usize == uris.len(), "unexpected offset");
    }
    let more = page["next"].is_string();
    ensure!(!more || !rows.is_empty(), "empty page");
    uris.extend(rows.iter().map(|row| {
        let item = if row["item"].is_object() {
            &row["item"]
        } else {
            &row["track"]
        };
        string(&item["uri"])
    }));
    ensure!(
        if more {
            uris.len() < count
        } else {
            uris.len() == count
        },
        "incomplete playlist"
    );
    Ok(more)
}

impl Api {
    pub(super) async fn create_playlist(&self, name: &str) -> Result<Playlist> {
        let v = self
            .http
            .post(format!("{API}/me/playlists"))
            .json(&json!({"name":name,"public":false}))
            .bearer_auth(&self.access)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        playlist(&v).context("playlist")
    }

    pub(super) async fn source_items(&self, source: AddItems) -> Result<Vec<String>> {
        let path = match source {
            AddItems::Track(uri) => {
                ensure!(playlist_item_uri(&uri));
                return Ok(vec![uri]);
            }
            AddItems::Liked => "/me/tracks".to_owned(),
            AddItems::Playlist(id) => {
                ensure!(valid(&id));
                // This also handles Spotify mixes that the Web API won't list.
                let key = format!("{}{id}", crate::discovery::PLAYLIST_ITEMS);
                if let Some(credentials) = &self.credentials
                    && let Ok(batch) = self
                        .catalog
                        .load(credentials, crate::i18n::current(), &key, 0)
                        .await
                {
                    return Ok(batch.playlist_uris);
                }
                format!("/playlists/{id}/items")
            }
        };
        let mut uris = Vec::new();
        let mut total = None;
        loop {
            let offset = uris.len().to_string();
            let mut params = vec![("limit", "50"), ("offset", &offset)];
            if path.starts_with("/playlists/") {
                params.push(("additional_types", "track,episode"));
                params.push(("fields", "items(item(uri),track(uri)),next,total,offset"));
            }
            let page = self.get(&path, &params).await?;
            if !read_page(&page, &mut uris, &mut total)? {
                return Ok(uris);
            }
        }
    }

    pub(super) async fn add_items(&self, source: AddItems, destination: AddTo) -> Result<Reply> {
        if let AddTo::Existing(id) = &destination {
            ensure!(valid(id) && !matches!(&source, AddItems::Playlist(from) if from == id));
        }
        let mut uris = self.source_items(source).await?;
        let original = uris.len();
        uris.retain(|uri| playlist_item_uri(uri));
        let skipped = original - uris.len();
        if uris.is_empty() && skipped > 0 {
            return Ok(Reply::AddFailed(tr::no_available_tracks()));
        }
        let (id, created) = match destination {
            AddTo::Existing(id) => {
                if uris.is_empty() {
                    return Ok(Reply::AddFailed(tr::empty_playlist()));
                }
                (id, None)
            }
            AddTo::New(name) => {
                let list = self.create_playlist(&name).await?;
                let id = list.uri.trim_start_matches("spotify:playlist:").to_owned();
                (id, Some(list))
            }
        };
        // Sequential appends preserve order and repeats. Never retry a POST
        // after a timeout, since Spotify may already have applied it.
        let mut added = 0;
        for chunk in uris.chunks(100) {
            let result = self
                .http
                .post(format!("{API}/playlists/{id}/items"))
                .bearer_auth(&self.access)
                .json(&json!({"uris":chunk}))
                .send()
                .await
                .and_then(reqwest::Response::error_for_status);
            if let Err(error) = result {
                if added == 0 && created.is_none() {
                    return Err(error.into());
                }
                break;
            }
            added += chunk.len();
        }
        Ok(Reply::Added {
            created,
            id,
            added,
            total: uris.len(),
            skipped,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copy_pages_preserve_repeats_and_count_unavailable_rows() {
        let mut uris = vec![];
        let mut total = None;
        let first = json!({"total":4,"offset":0,"next":"next","items":[{"item":{"uri":"a"}},{"item":null}]});
        let second = json!({"total":4,"offset":2,"next":null,"items":[{"track":{"uri":"b"}},{"track":{"uri":"a"}}]});
        assert!(read_page(&first, &mut uris, &mut total).unwrap());
        assert!(!read_page(&second, &mut uris, &mut total).unwrap());
        assert_eq!(uris, ["a", "", "b", "a"]);
    }
    #[test]
    fn copy_refuses_incomplete_or_changed_sources() {
        for page in [
            json!({"total":2, "items":[{"item":null}], "next": null}),
            json!({"total":2, "items":[], "next":"next"}),
            json!({"total":1, "items":[{"item":null}], "next":null}),
            json!({"total":2, "offset":1, "items":[{"item":null}], "next":"next"}),
        ] {
            assert!(read_page(&page, &mut vec![], &mut Some(2)).is_err());
        }
    }
}
