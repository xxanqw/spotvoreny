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
            "Spotvoreny.svg",
            "Spotvoreny-Mark-White.svg",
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
pub(crate) fn spotify_art(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.host_str().is_some_and(|host| {
            host.ends_with(".scdn.co")
                || host.ends_with(".spotifycdn.com")
                || host.ends_with(".spotifycdn.net")
        })
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        // GPUI resolves image assets on its background executor. Only allow Spotify artwork.
        if let Some(url) = path.strip_prefix("art/") {
            use std::{io::Read, sync::OnceLock, time::Duration};
            anyhow::ensure!(
                spotify_art(&reqwest::Url::parse(url)?),
                "unknown artwork host"
            );
            static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
            let client = CLIENT.get_or_init(|| {
                reqwest::blocking::Client::builder()
                    .https_only(true)
                    .redirect(reqwest::redirect::Policy::custom(|attempt| {
                        if attempt.previous().len() < 4 && spotify_art(attempt.url()) {
                            attempt.follow()
                        } else {
                            attempt.error("invalid artwork redirect")
                        }
                    }))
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

// GPUI rounds the scaled image bounds before clipping to the element. A
// landscape photo with ObjectFit::Cover therefore produces a clipped pill.
// Crop the decoded BGRA pixels once on the asset executor, at source resolution.
pub struct SquareArt;

impl gpui::Asset for SquareArt {
    type Source = gpui::Resource;
    type Output = Result<std::sync::Arc<gpui::RenderImage>, gpui::ImageCacheError>;

    fn load(
        source: Self::Source,
        cx: &mut gpui::App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let photo = gpui::ImageAssetLoader::load(source, cx);
        async move { Ok(crop_square(photo.await?)) }
    }
}
fn crop_square(photo: std::sync::Arc<gpui::RenderImage>) -> std::sync::Arc<gpui::RenderImage> {
    let size = photo.size(0);
    let (w, h) = (u32::from(size.width), u32::from(size.height));
    if w == h {
        return photo;
    }
    let pixels = photo.as_bytes(0).expect("decoded frame");
    let side = w.min(h);
    let left = (w - side) / 2;
    let top = (h - side) / 2;
    let mut square = image::RgbaImage::new(side, side);
    for (row, dst) in square
        .as_flat_samples_mut()
        .samples
        .chunks_exact_mut(side as usize * 4)
        .enumerate()
    {
        let offset = ((top as usize + row) * w as usize + left as usize) * 4;
        dst.copy_from_slice(&pixels[offset..offset + side as usize * 4]);
    }
    std::sync::Arc::new(gpui::RenderImage::new([image::Frame::new(square)]))
}

#[cfg(test)]
mod tests {
    #[test]
    fn artwork_center_crop() {
        for (w, h) in [(6, 2), (2, 6), (2, 2)] {
            let frame =
                image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
            let cropped = super::crop_square(std::sync::Arc::new(gpui::RenderImage::new([
                image::Frame::new(frame),
            ])));
            let bytes = cropped.as_bytes(0).unwrap();
            assert_eq!(bytes.len(), 16);
            assert_eq!(&bytes[..2], &[(w / 2 - 1) as u8, (h / 2 - 1) as u8]);
            assert_eq!(&bytes[12..14], &[(w / 2) as u8, (h / 2) as u8]);
        }
    }
    #[test]
    fn playlist_cdn_and_redirect_targets() {
        let ok = |url: &str| super::spotify_art(&reqwest::Url::parse(url).unwrap());
        for host in [
            "mosaic.scdn.co",
            "i.scdn.co",
            "pickasso.spotifycdn.com",
            "image-cdn-fa.spotifycdn.com",
        ] {
            assert!(ok(&format!("https://{host}/image")));
        }
        for url in [
            "http://i.scdn.co/image",
            "https://notscdn.co/",
            "https://i.scdn.co@localhost/",
            "https://i.scdn.co.example.org/",
        ] {
            assert!(!ok(url));
        }
    }
}
