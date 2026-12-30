use crate::i18n as tr;
use crate::{
    account::valid,
    model::{Id, Page, Player},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Link {
    Track(Id),
    Page(Page),
}

pub(crate) fn parts(uri: &str) -> Option<(&str, &str)> {
    let (kind, id) = uri.strip_prefix("spotify:")?.split_once(':')?;
    if kind == "user" {
        return crate::account::valid_user(id).then_some((kind, id));
    }
    if !matches!(
        kind,
        "track" | "album" | "artist" | "playlist" | "episode" | "show" | "audiobook"
    ) || !valid(id)
    {
        return None;
    }
    Some((kind, id))
}
impl Link {
    fn uri(self, p: &Player) -> Option<&str> {
        Some(match self {
            Self::Track(id) | Self::Page(Page::Episode(id)) => &p.tracks.get(id)?.uri,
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
        if kind == "user" {
            return Some(crate::account::profile_url(id)?.into());
        }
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

impl crate::Spot {
    pub(crate) fn copy_link(
        &mut self,
        url: String,
        message: &'static str,
        cx: &mut gpui::Context<Self>,
    ) {
        if url.is_empty() {
            self.message(tr::empty_link());
            return;
        }
        // GPUI 0.2.2 uses the last keyboard serial even for mouse clicks.
        // On Wayland a compositor can silently reject that selection.
        if !cfg!(test) && std::env::var_os("WAYLAND_DISPLAY").is_some() {
            let job = cx.background_executor().spawn(async move {
                use std::{
                    io::Write,
                    process::{Command, Stdio},
                };
                let result = (|| -> std::io::Result<bool> {
                    let mut child = Command::new("wl-copy")
                        .args(["--type", "text/plain;charset=utf-8"])
                        .stdin(Stdio::piped())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()?;
                    let written = child.stdin.take().unwrap().write_all(url.as_bytes());
                    let status = child.wait()?;
                    Ok(written.is_ok() && status.success())
                })();
                (url, result)
            });
            cx.spawn(async move |weak, cx| {
                let (url, result) = job.await;
                let _ = weak.update(cx, |s, cx| {
                    match result {
                        Ok(true) => s.message(message),
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(url));
                            s.message(tr::install_clipboard());
                        }
                        _ => s.message(tr::copy_failed()),
                    }
                    cx.notify();
                });
            })
            .detach();
        } else {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(url));
            self.message(message);
        }
    }
}
