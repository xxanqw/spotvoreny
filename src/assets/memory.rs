//! GPUI keeps completed Asset tasks until explicitly removed. Limit the
//! decoded copies as well as the separate compressed artwork cache on disk.
use super::{BrowseArt, CoverTone, CroppedArt, OriginalArt, SquareArt, Thumbnail};
use gpui::{App, Asset, Global, RenderImage, Resource, Window};
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicBool, Ordering},
};

const MAX_SOURCES: usize = 192;
const MAX_BYTES: usize = 128 * 1024 * 1024;

#[derive(Default)]
struct Entry {
    seen: u64,
    edges: Vec<u32>,
    // A square can be the original and a thumbnail can be the square.
    // Count each allocation only once, without extending its lifetime.
    images: Arc<Mutex<Vec<Weak<RenderImage>>>>,
}

impl Entry {
    fn bytes(&self) -> usize {
        self.images
            .lock()
            .unwrap()
            .iter()
            .filter_map(Weak::upgrade)
            .map(|image| image.as_bytes(0).map_or(0, <[u8]>::len))
            .sum()
    }
}

#[derive(Default)]
struct Cache {
    entries: HashMap<Resource, Entry>,
    frame: u64,
    changed: Arc<AtomicBool>,
}
impl Global for Cache {}

impl Cache {
    fn touch(&mut self, source: &Resource) -> &mut Entry {
        let entry = self.entries.entry(source.clone()).or_default();
        entry.seen = self.frame;
        entry
    }

    fn advance(&mut self, count: usize, budget: usize) -> Vec<(Resource, Entry)> {
        let visible = self.frame;
        self.frame += 1;
        if !self.changed.swap(false, Ordering::Relaxed) && self.entries.len() <= count {
            return vec![];
        }
        let mut bytes = self.entries.values().map(Entry::bytes).sum::<usize>();
        if bytes <= budget && self.entries.len() <= count {
            return vec![];
        }
        // Never evict the last layout. It can still be on screen while the
        // visualizer or video updates independently of the library.
        let mut candidates: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.seen < visible)
            .map(|(key, entry)| (entry.seen, key.clone()))
            .collect();
        candidates.sort_unstable_by_key(|(seen, _)| *seen);
        let mut expired = vec![];
        for (_, key) in candidates {
            if bytes <= budget && self.entries.len() <= count {
                break;
            }
            let entry = self.entries.remove(&key).unwrap();
            bytes = bytes.saturating_sub(entry.bytes());
            expired.push((key, entry));
        }
        if bytes > budget {
            self.changed.store(true, Ordering::Relaxed);
        }
        expired
    }
}

pub(super) fn observe(
    source: &Resource,
    cx: &mut App,
) -> impl FnOnce(&<OriginalArt as Asset>::Output) + Send + 'static + use<> {
    let cache = cx.default_global::<Cache>();
    let images = cache.touch(source).images.clone();
    let changed = cache.changed.clone();
    move |result| {
        if let Ok(image) = result {
            let weak = Arc::downgrade(image);
            let mut list = images.lock().unwrap();
            if !list.iter().any(|other| other.ptr_eq(&weak)) {
                list.push(weak);
                changed.store(true, Ordering::Relaxed);
            }
        }
    }
}

pub(crate) fn art<A: Asset<Source = Resource>>(
    window: &mut Window,
    source: &Resource,
    cx: &mut App,
) -> Option<A::Output> {
    cx.default_global::<Cache>().touch(source);
    window.use_asset::<A>(source, cx)
}

pub(crate) fn thumbnail(
    window: &mut Window,
    key: &(Resource, u32),
    cx: &mut App,
) -> Option<<Thumbnail as Asset>::Output> {
    let entry = cx.default_global::<Cache>().touch(&key.0);
    if !entry.edges.contains(&key.1) {
        entry.edges.push(key.1);
    }
    window.use_asset::<Thumbnail>(key, cx)
}

pub(crate) fn begin_frame(window: &Window, cx: &mut App) {
    let expired = cx.default_global::<Cache>().advance(MAX_SOURCES, MAX_BYTES);
    let mut images = vec![];
    for (source, entry) in expired {
        images.extend(
            entry
                .images
                .lock()
                .unwrap()
                .iter()
                .filter_map(Weak::upgrade),
        );
        for edge in entry.edges {
            cx.remove_asset::<Thumbnail>(&(source.clone(), edge));
        }
        cx.remove_asset::<CoverTone>(&source);
        cx.remove_asset::<BrowseArt>(&source);
        cx.remove_asset::<CroppedArt<3, 2>>(&source);
        cx.remove_asset::<SquareArt>(&source);
        cx.remove_asset::<OriginalArt>(&source);
    }
    if !images.is_empty() {
        retire(window, images);
    }
}

/// Blade waits for the preceding submission when presenting a replacement.
/// Don't free an atlas texture before the GPU has finished with the old scene.
pub(crate) fn retire(
    window: &Window,
    images: impl IntoIterator<Item = Arc<RenderImage>> + 'static,
) {
    window.on_next_frame(move |window, _| {
        window.on_next_frame(move |window, _| {
            for image in images {
                let _ = window.drop_image(image);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn source(i: usize) -> Resource {
        Resource::Embedded(format!("art/{i}").into())
    }

    #[test]
    fn large_library_evicts_old_covers_but_keeps_visible_and_revisited_ones() {
        let mut cache = Cache::default();
        for page in 0..200 {
            cache.touch(&source(0));
            for i in 1..=16 {
                cache.touch(&source(page * 16 + i));
            }
            cache.advance(32, MAX_BYTES);
            assert!(cache.entries.len() <= 32);
            assert!(cache.entries.contains_key(&source(0)));
            for i in 1..=16 {
                assert!(cache.entries.contains_key(&source(page * 16 + i)));
            }
        }
        assert!(!cache.entries.contains_key(&source(1)));
    }

    #[gpui::test]
    fn evicting_a_source_invalidates_all_its_gpui_assets(cx: &mut gpui::TestAppContext) {
        use futures_util::FutureExt;
        let cx = cx.add_empty_window();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/c0.webp");
        let key = Resource::from(path);
        let thumb = (key.clone(), 32);
        cx.update(|_, cx| {
            assert!(cx.fetch_asset::<OriginalArt>(&key).1);
            assert!(cx.fetch_asset::<SquareArt>(&key).1);
            assert!(cx.fetch_asset::<Thumbnail>(&thumb).1);
        });
        cx.run_until_parked();
        let weak = cx.update(|w, cx| {
            let image = cx
                .fetch_asset::<OriginalArt>(&key)
                .0
                .now_or_never()
                .unwrap()
                .unwrap();
            assert!(thumbnail(w, &thumb, cx).unwrap().is_ok());
            begin_frame(w, cx);
            for i in 0..MAX_SOURCES {
                cx.default_global::<Cache>().touch(&source(i));
            }
            begin_frame(w, cx);
            assert!(cx.fetch_asset::<OriginalArt>(&key).1);
            assert!(cx.fetch_asset::<SquareArt>(&key).1);
            assert!(cx.fetch_asset::<Thumbnail>(&thumb).1);
            Arc::downgrade(&image)
        });
        // Test windows never present. Their frame callbacks retain the old
        // GPU images until the window closes.
        assert!(weak.upgrade().is_some());
        cx.update(|w, _| w.remove_window());
        cx.run_until_parked();
        assert!(weak.upgrade().is_none());
    }

    #[gpui::test]
    fn decoded_budget_counts_shared_pixels_once_and_releases_old_allocations(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let frame = image::Frame::new(image::RgbaImage::new(8, 8));
            let original = Arc::new(RenderImage::new([frame]));
            let result = Ok(original.clone());
            observe(&source(1), cx)(&result);
            observe(&source(1), cx)(&result);
            let cache = cx.default_global::<Cache>();
            assert_eq!(cache.entries[&source(1)].bytes(), 256);
            assert!(cache.advance(MAX_SOURCES, 200).is_empty());
            let expired = cache.advance(MAX_SOURCES, 200);
            assert_eq!(expired.len(), 1);
            drop(result);
            assert_eq!(Arc::strong_count(&original), 1);
            drop(original);
            assert_eq!(expired[0].1.bytes(), 0);
        });
    }
}
