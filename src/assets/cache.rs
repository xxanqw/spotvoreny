// Only immutable Spotify image IDs qualify. Never persist URLs, signatures or
// authentication data. Reads run on the asset executor before any CDN work.
use std::{
    fs,
    io::{Read, Write},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    sync::Mutex,
};

const BUDGET: u64 = 128 * 1024 * 1024;
pub(super) const MAX_BYTES: usize = 5_000_000;

fn valid(id: &str) -> bool {
    id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(super) fn path(url: &reqwest::Url) -> Option<PathBuf> {
    let id = url.as_str().strip_prefix("https://i.scdn.co/image/")?;
    valid(id).then_some(())?;
    Some(crate::cache::root()?.join("spotvoreny/art-v1").join(id))
}

pub(super) fn read(path: &Path) -> Option<std::sync::Arc<gpui::RenderImage>> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_BYTES {
        return None;
    }
    super::decode(&bytes).ok()
}

pub(super) fn save(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    // Scan on the first write and when the budget is used up. Between scans
    // count replacements as new writes, so the estimate stays conservative.
    static USED: Mutex<u64> = Mutex::new(BUDGET);
    let dir = path.parent().expect("artwork directory");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    let mut used = USED.lock().unwrap_or_else(|e| e.into_inner());
    tmp.persist(path)?;
    *used += bytes.len() as u64;
    if *used > BUDGET {
        *used = trim(dir, BUDGET)?;
    }
    Ok(())
}

fn trim(dir: &Path, budget: u64) -> std::io::Result<u64> {
    let mut files = Vec::new();
    let mut total = 0;
    for entry in fs::read_dir(dir)?.flatten() {
        if !entry.file_name().to_str().is_some_and(valid) {
            continue;
        }
        let info = entry.metadata()?;
        if info.is_file() {
            total += info.len();
            files.push((info.modified()?, info.len(), entry.path()));
        }
    }
    if total > budget {
        files.sort_unstable_by_key(|file| file.0);
        for (_, size, path) in files {
            if fs::remove_file(path).is_ok() {
                total -= size;
            }
            if total <= budget * 7 / 8 {
                break;
            }
        }
    }
    Ok(total)
}

#[test]
fn artwork_round_trip_corruption_and_eviction() {
    let dir = tempfile::tempdir().unwrap();
    let id = "a".repeat(40);
    let url = format!("https://i.scdn.co/image/{id}");
    for other in [
        format!("{url}?token=private"),
        format!("{url}/extra"),
        url.replace("i.scdn", "other.scdn"),
    ] {
        assert!(path(&reqwest::Url::parse(&other).unwrap()).is_none());
    }
    let file = dir.path().join(id);
    fs::write(&file, b"broken").unwrap();
    assert!(read(&file).is_none());
    let bytes = include_bytes!("../../assets/c1.webp");
    save(&file, bytes).unwrap();
    assert!(read(&file).is_some());
    let unrelated = dir.path().join("unrelated");
    fs::write(&unrelated, b"keep").unwrap();
    assert_eq!(trim(dir.path(), 1).unwrap(), 0);
    assert!(!file.exists() && unrelated.exists());
}
