//! GPUI's Linux font loader rejects primary faces without a Latin 'm' and
//! only recognises one specific color font. Shape whole emoji clusters using
//! the user's Fontconfig choice and let GPUI lay out the rest of the text.
use super::*;
use std::sync::{Arc, OnceLock};
use swash::{
    FontRef,
    scale::{Render as GlyphRender, ScaleContext, Source, StrikeWith, image::Content},
    shape::ShapeContext,
};
use unicode_properties::emoji::UnicodeEmoji;
use unicode_segmentation::UnicodeSegmentation;

struct EmojiFont {
    data: Vec<u8>,
    face: usize,
}

impl EmojiFont {
    fn system() -> Option<Self> {
        let out = std::process::Command::new("fc-match")
            .args(["--format=%{file}\\n%{index}", "emoji:charset=1f600"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let result = std::str::from_utf8(&out.stdout).ok()?;
        let (file, index) = result.rsplit_once('\n')?;
        Some(Self {
            data: std::fs::read(file).ok()?,
            face: index.parse::<usize>().ok()? & 0xffff,
        })
    }

    fn raster(&self, cluster: &str) -> Option<RenderImage> {
        let face = FontRef::from_index(&self.data, self.face)?;
        let mut ctx = ShapeContext::new();
        let mut shaper = ctx
            .builder(face)
            .script(swash::text::Script::Common)
            .build();
        // Swash passes VS16 through as .notdef between a digit and U+20E3.
        // Emoji presentation is already selected by the font for this cluster.
        if cluster.ends_with('\u{20e3}') {
            shaper.add_str(&cluster.replace('\u{fe0f}', ""));
        } else {
            shaper.add_str(cluster);
        }
        let mut glyphs = Vec::new();
        shaper.shape_with(|c| glyphs.extend(c.glyphs.iter().map(|g| g.id)));
        // If this font lacks the ligature keep the original string for fallback.
        let [id] = glyphs.as_slice() else { return None };
        if *id == 0 {
            return None;
        }
        let mut scale = ScaleContext::new();
        let mut scaler = scale.builder(face).size(48.).build();
        let bitmap = GlyphRender::new(&[
            Source::ColorOutline(0),
            Source::ColorBitmap(StrikeWith::BestFit),
            Source::Outline,
        ])
        .render(&mut scaler, *id)?;
        let (w, h) = (bitmap.placement.width, bitmap.placement.height);
        if w == 0 || h == 0 {
            return None;
        }
        let data = match bitmap.content {
            Content::Color => {
                let mut data = bitmap.data;
                for pixel in data.as_chunks_mut::<4>().0 {
                    pixel.swap(0, 2)
                }
                data
            }
            Content::Mask => bitmap
                .data
                .into_iter()
                .flat_map(|a| [255, 255, 255, a])
                .collect(),
            _ => return None,
        };
        let pixels = image::RgbaImage::from_raw(w, h, data)?;
        Some(RenderImage::new([image::Frame::new(pixels)]))
    }
}

struct Emoji;
impl Asset for Emoji {
    type Source = String;
    type Output = Option<Arc<RenderImage>>;
    fn load(cluster: String, _cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        static FONT: OnceLock<Option<EmojiFont>> = OnceLock::new();
        async move {
            FONT.get_or_init(EmojiFont::system)
                .as_ref()?
                .raster(&cluster)
                .map(Arc::new)
        }
    }
}

fn is_emoji(cluster: &str) -> bool {
    let first = cluster.chars().next().unwrap();
    first.is_emoji_char()
        && !cluster.contains('\u{fe0e}')
        && (cluster.contains(['\u{fe0f}', '\u{20e3}'])
            || (!first.is_ascii() && !matches!(first, '©' | '®' | '™')))
}

#[derive(IntoElement)]
pub(super) struct Biography {
    text: String,
    size: f32,
    color: u32,
}

pub(super) fn biography(text: &str, size: f32, color: u32) -> Biography {
    Biography {
        text: text.into(),
        size,
        color,
    }
}

impl RenderOnce for Biography {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut text = String::with_capacity(self.text.len());
        let mut icons = vec![];
        for cluster in self.text.graphemes(true) {
            if is_emoji(cluster)
                && let Some(Some(image)) = window.use_asset::<Emoji>(&cluster.to_owned(), cx)
            {
                icons.push((text.len(), image));
                text.push('\u{2003}');
            } else {
                text.push_str(cluster);
            }
        }
        let text = StyledText::new(text);
        let layout = text.layout().clone();
        let em = px(self.size);
        div()
            .relative()
            .w_full()
            .text_color(rgb(self.color))
            .child(text)
            .when(!icons.is_empty(), |el| {
                el.child(
                    canvas(
                        |_, _, _| (),
                        move |_, _, window, _| {
                            let visible = layout.text();
                            for (idx, image) in icons {
                                // A clamped biography may have replaced this position with an ellipsis.
                                if !visible
                                    .get(idx..)
                                    .is_some_and(|s| s.starts_with('\u{2003}'))
                                {
                                    continue;
                                }
                                let Some(mut origin) = layout.position_for_index(idx) else {
                                    continue;
                                };
                                origin.y += (layout.line_height() - em) * 0.5;
                                let bounds = Bounds::new(origin, size(em, em));
                                if bounds.intersects(&window.content_mask().bounds) {
                                    let _ = window.paint_image(
                                        bounds,
                                        Default::default(),
                                        image,
                                        0,
                                        false,
                                    );
                                }
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{EmojiFont, UnicodeSegmentation, is_emoji};
    #[test]
    fn emoji_runs_keep_clusters_and_do_not_style_numbers() {
        let clusters: Vec<_> = "Топ 10 🇺🇦👩🏽‍🎤🔥 2026 © ™ ❤︎ ❤️ 2️⃣"
            .graphemes(true)
            .filter(|s| is_emoji(s))
            .collect();
        assert_eq!(clusters, ["🇺🇦", "👩🏽‍🎤", "🔥", "❤️", "2️⃣"]);
    }
    #[test]
    #[ignore = "requires an installed emoji font with flag and ZWJ support"]
    fn renders_system_emoji() {
        let font = EmojiFont::system().unwrap();
        for cluster in ["🇺🇦", "👩🏽‍🎤", "🔥", "🎧", "❤️", "2️⃣"] {
            assert!(font.raster(cluster).is_some(), "{cluster}");
        }
    }
}
