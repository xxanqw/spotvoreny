use crate::{
    account::valid,
    model::{Id, Page, Player},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Link {
    Track(Id),
    Page(Page),
}

fn parts(uri: &str) -> Option<(&str, &str)> {
    let (kind, id) = uri.strip_prefix("spotify:")?.split_once(':')?;
    if !matches!(
        kind,
        "track" | "album" | "artist" | "playlist" | "episode" | "show"
    ) || !valid(id)
    {
        return None;
    }
    Some((kind, id))
}
impl Link {
    fn uri(self, p: &Player) -> Option<&str> {
        Some(match self {
            Self::Track(id) => &p.tracks.get(id)?.uri,
            Self::Page(Page::List(i)) => &p.prefs.playlists.get(i)?.uri,
            Self::Page(Page::Media(n) | Page::About(n)) => &p.catalog.entries.get(n)?.item.uri,
            _ => return None,
        })
    }
    pub fn available(self, p: &Player) -> bool {
        if self == Self::Page(Page::Profile) {
            return p.catalog.profile_url.is_some();
        }
        self.uri(p).and_then(parts).is_some()
    }
    pub fn url(self, p: &Player) -> Option<String> {
        if self == Self::Page(Page::Profile) {
            return p.catalog.profile_url.as_ref().map(ToString::to_string);
        }
        let (kind, id) = parts(self.uri(p)?)?;
        Some(format!("https://open.spotify.com/{kind}/{id}"))
    }
}
#[test]
fn public_links_only() {
    let id = "37i9dQZF1DXcBWIGoYBM5M";
    let mut p = Player::empty();
    for kind in ["artist", "album", "track", "playlist", "episode", "show"] {
        p.tracks[0].uri = format!("spotify:{kind}:{id}");
        assert_eq!(
            Link::Track(0).url(&p).unwrap(),
            format!("https://open.spotify.com/{kind}/{id}")
        );
    }
    for uri in [
        "spotify:collection:tracks",
        "spotify:track:bad",
        "spotify:local:file",
        "demo:artist:Kavinsky",
        "spotify:track:37i9dQZF1DXcBWIGoYBM5M?si=a",
        "spotify:station:track:37i9dQZF1DXcBWIGoYBM5M",
    ] {
        assert!(parts(uri).is_none());
    }
}
