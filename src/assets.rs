use gpui::{AssetSource, SharedString};
use std::borrow::Cow;
use std::collections::BTreeMap;

pub struct Assets(BTreeMap<&'static str, &'static [u8]>);
impl Assets {
    pub fn new() -> Self {
        let icons: BTreeMap<&'static str, &'static str> =
            serde_json::from_str(include_str!("../assets/icons.json")).expect("packaged icons");
        let mut assets: BTreeMap<_, _> =
            icons.into_iter().map(|(k, v)| (k, v.as_bytes())).collect();
        macro_rules! embed {($($file:literal),*)=>{$(assets.insert($file,include_bytes!(concat!("../assets/", $file)));)*}}
        embed!(
            "drive.webp",
            "c0.webp",
            "c1.webp",
            "c2.webp",
            "c3.webp",
            "c4.webp",
            "c5.webp",
            "c6.webp",
            "c7.webp",
            "c8.webp",
            "c9.webp",
            "c10.webp",
            "c11.webp",
            "c12.webp",
            "c13.webp",
            "c14.webp",
            "c15.webp",
            "c16.webp"
        );
        Self(assets)
    }
}
impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        // GPUI resolves image assets on its background executor. Only allow Spotify artwork.
        if let Some(url) = path.strip_prefix("art/") {
            use std::{io::Read, sync::OnceLock, time::Duration};
            anyhow::ensure!(
                url.starts_with("https://i.scdn.co/")
                    || url.starts_with("https://image-cdn-ak.spotifycdn.com/"),
                "unknown artwork host"
            );
            static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
            let client = CLIENT.get_or_init(|| {
                reqwest::blocking::Client::builder()
                    .https_only(true)
                    .redirect(reqwest::redirect::Policy::none())
                    .timeout(Duration::from_secs(8))
                    .build()
                    .expect("artwork HTTP client")
            });
            let mut data = vec![];
            client
                .get(url)
                .send()?
                .error_for_status()?
                .take(5_000_001)
                .read_to_end(&mut data)?;
            anyhow::ensure!(data.len() <= 5_000_000, "oversized artwork");
            return Ok(Some(Cow::Owned(data)));
        }
        Ok(self.0.get(path).copied().map(Cow::Borrowed))
    }
    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(self
            .0
            .keys()
            .filter(|k| k.starts_with(path))
            .map(|k| (*k).into())
            .collect())
    }
}
