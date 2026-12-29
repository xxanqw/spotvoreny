mod cache;
mod memory;
use futures_util::FutureExt;
use gpui::{AssetSource, SharedString};
pub(crate) use memory::{art, begin_frame, retire, thumbnail};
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
            "Spotvoreny-Mark.svg",
            "Spotvoreny-Mark-White.svg",
            "vinyl-light.svg",
            "vinyl-grooves.svg",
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

// AssetSource::load is synchronous. Keep remote images off that path so
// slow downloads never occupy GPUI's layout and image decoding threads.
async fn download(url: reqwest::Url) -> anyhow::Result<Vec<u8>> {
    use std::{sync::OnceLock, time::Duration};
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    static LIMIT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(12);
    anyhow::ensure!(spotify_art(&url), "unknown artwork host");
    let _slot = LIMIT.acquire().await?;
    let client = CLIENT.get_or_init(|| {
        reqwest::Client::builder()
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
    let mut response = client.get(url).send().await?.error_for_status()?;
    let mut data = Vec::new();
    while let Some(bytes) = response.chunk().await? {
        anyhow::ensure!(
            data.len() + bytes.len() <= cache::MAX_BYTES,
            "oversized artwork"
        );
        data.extend_from_slice(&bytes);
    }
    Ok(data)
}

pub struct OriginalArt;
impl gpui::Asset for OriginalArt {
    type Source = gpui::Resource;
    type Output = Result<std::sync::Arc<gpui::RenderImage>, gpui::ImageCacheError>;

    fn load(
        source: Self::Source,
        cx: &mut gpui::App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let observe = memory::observe(&source, cx);
        // GPUI tests use the in-memory asset source and never contact the CDN.
        let local = cfg!(test).then(|| gpui::ImageAssetLoader::load(source.clone(), cx));
        async move {
            if let Some(local) = local {
                return local.await;
            }
            static NETWORK: std::sync::OnceLock<tokio::runtime::Runtime> =
                std::sync::OnceLock::new();
            let gpui::Resource::Embedded(path) = source else {
                return Err(gpui::ImageCacheError::Asset("invalid artwork".into()));
            };
            let url = path
                .strip_prefix("art/")
                .and_then(|u| reqwest::Url::parse(u).ok())
                .ok_or_else(|| gpui::ImageCacheError::Asset("invalid artwork URL".into()))?;
            let file = cache::path(&url);
            if let Some(photo) = file.as_deref().and_then(cache::read) {
                return Ok(photo);
            }
            let network = NETWORK.get_or_init(|| {
                tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(1)
                    .enable_all()
                    .build()
                    .expect("artwork runtime")
            });
            let bytes = network
                .spawn(download(url))
                .await
                .map_err(anyhow::Error::from)??;
            let photo = decode(&bytes)?;
            if let Some(path) = file {
                // Don't delay a frame for writes or cache maintenance.
                network.spawn_blocking(move || {
                    let _ = cache::save(&path, &bytes);
                });
            }
            Ok(photo)
        }
        .inspect(observe)
    }
}

fn decode(bytes: &[u8]) -> Result<std::sync::Arc<gpui::RenderImage>, gpui::ImageCacheError> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    let mut pixels = reader.decode()?.into_rgba8();
    for p in pixels.pixels_mut() {
        p.0.swap(0, 2);
    }
    Ok(std::sync::Arc::new(gpui::RenderImage::new([
        image::Frame::new(pixels),
    ])))
}

// GPUI rounds the scaled image bounds before clipping to the element. A
// landscape photo with ObjectFit::Cover therefore produces a clipped pill.
// Crop the decoded BGRA pixels once on the asset executor, at source resolution.
pub struct CroppedArt<const W: u32, const H: u32>;
pub type SquareArt = CroppedArt<1, 1>;

impl<const W: u32, const H: u32> gpui::Asset for CroppedArt<W, H> {
    type Source = gpui::Resource;
    type Output = Result<std::sync::Arc<gpui::RenderImage>, gpui::ImageCacheError>;

    fn load(
        source: Self::Source,
        cx: &mut gpui::App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let observe = memory::observe(&source, cx);
        let photo = cx.fetch_asset::<OriginalArt>(&source).0;
        async move { Ok(crop::<W, H>(photo.await?)) }.inspect(observe)
    }
}
fn crop<const W: u32, const H: u32>(
    photo: std::sync::Arc<gpui::RenderImage>,
) -> std::sync::Arc<gpui::RenderImage> {
    let size = photo.size(0);
    let (w, h) = (u32::from(size.width), u32::from(size.height));
    let width = w.min(h * W / H).max(1);
    let height = h.min(w * H / W).max(1);
    if (w, h) == (width, height) {
        return photo;
    }
    let pixels = photo.as_bytes(0).expect("decoded frame");
    let left = (w - width) / 2;
    let top = (h - height) / 2;
    let mut cropped = image::RgbaImage::new(width, height);
    for (row, dst) in cropped
        .as_flat_samples_mut()
        .samples
        .chunks_exact_mut(width as usize * 4)
        .enumerate()
    {
        let offset = ((top as usize + row) * w as usize + left as usize) * 4;
        dst.copy_from_slice(&pixels[offset..offset + width as usize * 4]);
    }
    std::sync::Arc::new(gpui::RenderImage::new([image::Frame::new(cropped)]))
}

// Use the same decoded square for the full cover, thumbnails and swatch.
fn square(
    source: gpui::Resource,
    cx: &mut gpui::App,
) -> impl Future<Output = <SquareArt as gpui::Asset>::Output> + Send + 'static {
    match &source {
        gpui::Resource::Embedded(path) if path.starts_with("art/") => {
            cx.fetch_asset::<SquareArt>(&source).0
        }
        _ => cx.fetch_asset::<gpui::ImgResourceLoader>(&source).0,
    }
}

// A single GPU texture sample per pixel loses thin details on small covers.
// Pre-filter on GPUI's asset executor, caching by resource and physical size.
pub struct Thumbnail;
impl gpui::Asset for Thumbnail {
    type Source = (gpui::Resource, u32);
    type Output = <SquareArt as gpui::Asset>::Output;

    fn load(
        (source, edge): Self::Source,
        cx: &mut gpui::App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let observe = memory::observe(&source, cx);
        let photo = square(source, cx);
        async move { Ok(resample(photo.await?, edge)) }.inspect(observe)
    }
}

fn resample(
    photo: std::sync::Arc<gpui::RenderImage>,
    edge: u32,
) -> std::sync::Arc<gpui::RenderImage> {
    use image::imageops::{FilterType, resize};
    let size = photo.size(0);
    let w = u32::from(size.width);
    if w == edge || size.width != size.height {
        return photo;
    }
    let pixels = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(
        w,
        w,
        photo.as_bytes(0).expect("decoded frame"),
    )
    .expect("BGRA buffer");
    let filter = if w > edge * 3 {
        FilterType::Triangle
    } else {
        FilterType::CatmullRom
    };
    let scaled = resize(&pixels, edge, edge, filter);
    std::sync::Arc::new(gpui::RenderImage::new([image::Frame::new(scaled)]))
}

// Browse tiles use the same artwork at every window size. Rotate it once on
// the asset executor so resizing and scrolling only move the cached texture.
pub struct BrowseArt;
impl gpui::Asset for BrowseArt {
    type Source = gpui::Resource;
    type Output = <Thumbnail as gpui::Asset>::Output;

    fn load(
        source: Self::Source,
        cx: &mut gpui::App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let observe = memory::observe(&source, cx);
        let photo = square(source, cx);
        async move { Ok(browse_art(photo.await?)) }.inspect(observe)
    }
}

fn browse_art(photo: std::sync::Arc<gpui::RenderImage>) -> std::sync::Arc<gpui::RenderImage> {
    const SIZE: u32 = 192;
    const RADIUS: f32 = 4.;
    let (sin, cos) = 25f32.to_radians().sin_cos();
    let edge = (SIZE as f32 / (sin + cos)).floor() as u32;
    let photo = resample(crop::<1, 1>(photo), edge);
    let pixels = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(
        edge,
        edge,
        photo.as_bytes(0).expect("decoded frame"),
    )
    .expect("BGRA buffer");
    let half = edge as f32 * 0.5;
    let tile = image::RgbaImage::from_fn(SIZE, SIZE, |x, y| {
        let center = (SIZE - 1) as f32 * 0.5;
        let (x, y) = (x as f32 - center, y as f32 - center);
        // Inverse mapping keeps the grid of destination samples gap-free.
        let (u, v) = (x * cos + y * sin, y * cos - x * sin);
        let dx = (u.abs() - half + RADIUS).max(0.);
        let dy = (v.abs() - half + RADIUS).max(0.);
        let coverage = (RADIUS + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0., 1.);
        if coverage == 0. {
            return image::Rgba([0; 4]);
        }
        let coord = |value: f32| (value / edge as f32 + 0.5).clamp(0., 1.);
        let mut sample = image::imageops::sample_bilinear(&pixels, coord(u), coord(v))
            .expect("normalized coordinates");
        sample[3] = (f32::from(sample[3]) * coverage).round() as u8;
        sample
    });
    std::sync::Arc::new(gpui::RenderImage::new([image::Frame::new(tile)]))
}

pub struct CoverTone;
impl gpui::Asset for CoverTone {
    type Source = gpui::Resource;
    type Output = Option<u32>;

    fn load(
        source: Self::Source,
        cx: &mut gpui::App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let photo = square(source, cx);
        async move { dominant(photo.await.ok()?.as_ref()) }
    }
}

fn dominant(photo: &gpui::RenderImage) -> Option<u32> {
    let size = photo.size(0);
    let (w, h) = (usize::from(size.width), usize::from(size.height));
    let bytes = photo.as_bytes(0)?;
    // Sample a bounded BGRA grid. A small colorful subject near the center
    // should survive a large neutral backdrop or border.
    let mut bins = [[0u32; 5]; 512];
    for y in (0..h).step_by(h.div_ceil(48).max(1)) {
        for x in (0..w).step_by(w.div_ceil(48).max(1)) {
            let i = (y * w + x) * 4;
            if bytes[i + 3] < 128 {
                continue;
            }
            let [b, g, r] = [bytes[i], bytes[i + 1], bytes[i + 2]].map(u32::from);
            let peak = r.max(g).max(b);
            let chroma = peak - r.min(g).min(b);
            let bin = &mut bins[((r >> 5) * 64 + (g >> 5) * 8 + (b >> 5)) as usize];
            let center = x.abs_diff(w / 2) < w / 4 && y.abs_diff(h / 2) < h / 4;
            bin[0] += (chroma + 20).pow(2) * if center { 2 } else { 1 };
            bin[1] += 1;
            bin[2] += r;
            bin[3] += g;
            bin[4] += b;
        }
    }
    let &[_, n, r, g, b] = bins.iter().max_by_key(|v| v[0]).filter(|v| v[1] > 0)?;
    let [r, g, b] = [r, g, b].map(|v| v as f32 / n as f32);
    let luma = 0.213 * r + 0.715 * g + 0.072 * b;
    // Limit bright covers without lifting dark colors or tinting pure hues.
    let peak = r.max(g).max(b);
    let chroma = peak - r.min(g).min(b);
    let scale = ((138. + chroma * 0.2) / luma.max(1.))
        .min(1.)
        .min(222. / peak.max(1.));
    let [r, g, b] = [r, g, b].map(|v| (v * scale).round() as u32);
    Some((r << 24) | (g << 16) | (b << 8) | 255)
}

#[cfg(test)]
mod tests {
    #[test]
    fn cover_color_keeps_dark_hues_and_finds_a_vivid_subject() {
        let tone = |edge, center| {
            let photo = image::RgbaImage::from_fn(96, 96, |x, y| {
                image::Rgba(if (36..60).contains(&x) && (36..60).contains(&y) {
                    center
                } else {
                    edge
                })
            });
            super::dominant(&gpui::RenderImage::new([image::Frame::new(photo)])).unwrap()
        };
        assert_eq!(tone([104, 24, 0, 255], [104, 24, 0, 255]), 0x001868ff);
        let [r, g, b, _] = tone([88, 112, 92, 255], [240, 207, 82, 255]).to_be_bytes();
        assert!(r < 90 && g > 155 && b > g);
    }

    #[test]
    fn browse_cover_is_rotated_clockwise_with_soft_edges_and_no_clipping() {
        let source = image::RgbaImage::from_fn(160, 144, |x, _| {
            image::Rgba([if x < 80 { 0 } else { 255 }, 80, 100, 255])
        });
        let tile = super::browse_art(std::sync::Arc::new(gpui::RenderImage::new([
            image::Frame::new(source),
        ])));
        let pixels = tile.as_bytes(0).unwrap().as_chunks::<4>().0;
        assert_eq!(pixels.len(), 192 * 192);
        assert_eq!(pixels[48 * 192 + 96], [0, 80, 100, 255]);
        assert_eq!(pixels[144 * 192 + 96], [255, 80, 100, 255]);
        assert!(pixels.iter().any(|p| (1..255).contains(&p[3])));
        for i in 0..192 {
            for index in [i, 191 * 192 + i, i * 192, i * 192 + 191] {
                assert_eq!(pixels[index][3], 0);
            }
        }
    }

    #[test]
    fn cover_color_uses_bgra_and_ignores_transparent_margins() {
        let photo = image::RgbaImage::from_fn(160, 80, |x, _| {
            image::Rgba(match x {
                0..50 => [255, 0, 0, 0],
                50..110 => [0, 0, 0, 255],
                _ => [20, 30, 220, 255],
            })
        });
        let swatch = super::dominant(&gpui::RenderImage::new([image::Frame::new(photo)])).unwrap();
        let [red, green, blue, alpha] = swatch.to_be_bytes();
        assert!(red > 150 && green < 60 && blue < 60);
        assert_eq!(alpha, 255);
        let empty = image::RgbaImage::new(1, 1);
        assert_eq!(
            super::dominant(&gpui::RenderImage::new([image::Frame::new(empty)])),
            None
        );
    }

    #[test]
    fn small_artwork_filters_fine_detail_without_changing_original() {
        let stripes = image::RgbaImage::from_fn(160, 160, |x, _| {
            image::Rgba([if x % 2 == 0 { 255 } else { 0 }, 0, 10, 255])
        });
        let original = std::sync::Arc::new(gpui::RenderImage::new([image::Frame::new(stripes)]));
        let small = super::resample(original.clone(), 32);
        assert_eq!(u32::from(small.size(0).width), 32);
        for p in small.as_bytes(0).unwrap().as_chunks::<4>().0 {
            assert!((110..=145).contains(&p[0]));
            assert_eq!(p[1..], [0, 10, 255]);
        }
        assert!(std::sync::Arc::ptr_eq(
            &original,
            &super::resample(original.clone(), 160)
        ));
        assert_eq!(u32::from(super::resample(small, 56).size(0).width), 56);
    }

    #[test]
    fn artwork_center_crop() {
        for (w, h) in [(6, 2), (2, 6), (2, 2)] {
            let frame =
                image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
            let cropped = super::crop::<1, 1>(std::sync::Arc::new(gpui::RenderImage::new([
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
