//! Each metadata request carries a language snapshot so concurrent calls in
//! the separate librespot process keep their own locale.
use std::fmt::{Display, Write};
use std::sync::LazyLock;
#[cfg(not(test))]
use std::sync::atomic::{AtomicU8, Ordering};

include!(concat!(env!("OUT_DIR"), "/locales.rs"));

pub struct Locale {
    pub code: &'static str,
    locale: &'static str,
    pub name: &'static str,
    pub english: &'static str,
    pub rtl: bool,
    group: &'static str,
    secondary: usize,
    full: [&'static str; 12],
    short: [&'static str; 12],
    month: [&'static str; 12],
    short_month: [&'static str; 12],
}

impl Language {
    pub fn info(self) -> &'static Locale {
        &LOCALES[self as usize]
    }
    pub fn locale(self) -> &'static str {
        self.info().locale
    }
    fn message(self, key: usize) -> &'static str {
        MESSAGES[self as usize][key]
    }
    pub fn matches(self, query: &str) -> bool {
        let info = self.info();
        query.is_empty()
            || [info.code, info.locale, info.name, info.english]
                .iter()
                .any(|text| text.to_lowercase().contains(query))
    }
}

tokio::task_local! {pub static REQUEST_LANGUAGE: Language;}
#[cfg(not(test))]
static SELECTED: AtomicU8 = AtomicU8::new(Language::Uk as u8);
#[cfg(test)]
thread_local! { static SELECTED: std::cell::Cell<Language> = const {std::cell::Cell::new(Language::Uk)}; }

pub fn set(language: Language) {
    #[cfg(not(test))]
    SELECTED.store(language as u8, Ordering::Relaxed);
    #[cfg(test)]
    SELECTED.set(language);
}
pub fn current() -> Language {
    REQUEST_LANGUAGE.try_with(|lang| *lang).unwrap_or_else(|_| {
        #[cfg(not(test))]
        {
            LANGUAGES[SELECTED.load(Ordering::Relaxed) as usize]
        }
        #[cfg(test)]
        SELECTED.get()
    })
}

// The build checks the number of slots. Insert values exactly once, even
// when a song name or user-entered query contains literal braces.
fn render(template: &str, values: &[&dyn Display]) -> String {
    let mut parts = template.split("{}");
    let mut text = String::from(parts.next().unwrap());
    for (arg, tail) in values.iter().zip(parts) {
        write!(text, "{arg}{tail}").unwrap();
    }
    text
}

// Older cached cards contain the translated label rather than a role ID.
pub fn credit(role: &str) -> &str {
    static ROLES: LazyLock<std::collections::HashMap<&str, usize>> = LazyLock::new(|| {
        let mut roles = std::collections::HashMap::new();
        for key in [
            ARTIST,
            FEATURING,
            REMIX,
            ACTOR,
            COMPOSER,
            CONDUCTOR,
            ORCHESTRA,
            CONTRIBUTOR,
        ] {
            for lang in LANGUAGES {
                roles.entry(lang.message(key)).or_insert(key);
            }
        }
        roles
    });
    ROLES.get(role).map_or(role, |&key| current().message(key))
}

pub fn grouped(n: u64) -> String {
    let fmt = current().info();
    let mut digits = n.to_string();
    for i in (1..digits.len()).rev().skip(2).step_by(fmt.secondary) {
        digits.insert_str(i, fmt.group);
    }
    digits
}
pub fn play_count(n: Option<u64>) -> String {
    match n {
        None => "—".into(),
        Some(..1000) => below_thousand().into(),
        Some(n) => grouped(n),
    }
}
pub fn artist_stats(text: &str) -> String {
    let Some((label, n)) = text.split_once(" • ") else {
        return credit(text).to_owned();
    };
    static STATS: LazyLock<std::collections::HashMap<&str, usize>> = LazyLock::new(|| {
        let mut stats = std::collections::HashMap::new();
        for key in [LISTENERS, FOLLOWERS] {
            for lang in LANGUAGES {
                if let Some(name) = lang.message(key).strip_suffix(" • {}") {
                    stats.entry(name).or_insert(key);
                }
            }
        }
        stats
    });
    let Some(&key) = STATS.get(label) else {
        return text.to_owned();
    };
    let number = n
        .chars()
        .filter(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .map(grouped)
        .unwrap_or_else(|_| n.to_owned());
    render(current().message(key), &[&number])
}

pub fn track_count(n: usize) -> String {
    let noun = match current() {
        Language::Uk => match (n % 100, n % 10) {
            (11..=14, _) => "треків",
            (_, 1) => "трек",
            (_, 2..=4) => "треки",
            _ => "треків",
        },
        Language::En | Language::EnGB if n == 1 => "song",
        Language::En | Language::EnGB => "songs",
        _ => return format!("{} · {}", tracks(), grouped(n as u64)),
    };
    format!("{n} {noun}")
}

pub fn profile_followers(n: u64) -> String {
    if matches!(current(), Language::En | Language::EnGB) && n == 1 {
        "1 Follower".into()
    } else {
        follower_count(grouped(n))
    }
}

pub fn playlist_saves(n: u64) -> String {
    let noun = match current() {
        Language::En | Language::EnGB if n == 1 => "save",
        Language::Uk if !(11..=14).contains(&(n % 100)) && (1..=4).contains(&(n % 10)) => {
            "збереження"
        }
        _ => saves(),
    };
    format!("{} {noun}", grouped(n))
}

pub fn artist_audience(n: u64) -> String {
    // Keep the full count in the artist details. Only abbreviate the banner
    // for locales with known compact units and decimal separators.
    let short = match current() {
        Language::En | Language::EnGB => Some(('.', "M")),
        Language::Uk => Some((',', " млн")),
        _ => None,
    };
    let number = if let Some((separator, suffix)) = short
        && n >= 1_000_000
    {
        let tenths = n.saturating_add(50_000) / 100_000;
        if tenths.is_multiple_of(10) {
            format!("{}{suffix}", tenths / 10)
        } else {
            format!("{}{separator}{}{suffix}", tenths / 10, tenths % 10)
        }
    } else {
        grouped(n)
    };
    artist_monthly(number)
}

fn calendar_date(value: &str, short: bool) -> String {
    let mut parts = value.split('-');
    let year = parts.next().unwrap_or_default();
    let Some(month) = parts
        .next()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|v| (1..=12).contains(v))
    else {
        return year.to_owned();
    };
    let day = parts
        .next()
        .and_then(|v| v.parse::<u8>().ok())
        .filter(|v| (1..=31).contains(v));
    let fmt = current().info();
    let template = match (short, day.is_some()) {
        (true, true) => fmt.short[month - 1],
        (true, false) => fmt.short_month[month - 1],
        (false, true) => fmt.full[month - 1],
        (false, false) => fmt.month[month - 1],
    };
    let text = template.replace("{y}", year);
    if let Some(day) = day {
        text.replace("{d}", &day.to_string())
    } else {
        text
    }
}
pub fn short_date(value: &str) -> String {
    calendar_date(value, true)
}
pub fn date(value: &str) -> String {
    calendar_date(value, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cache::Store, catalog::Target, model::Settings};

    #[test]
    fn all_spotify_locales_have_distinct_caches_and_round_trip() {
        let mut keys = std::collections::HashSet::new();
        assert_eq!(LANGUAGES.len(), 74);
        for lang in LANGUAGES {
            set(lang);
            let code = lang.info().code;
            assert_eq!(serde_json::to_value(lang).unwrap(), code);
            assert_eq!(
                serde_json::from_value::<Language>(code.into()).unwrap(),
                lang
            );
            assert!(keys.insert(Store::catalog_key(Target::Home(lang), 0, None).unwrap().0));
            assert!(!lang.info().name.is_empty());
            assert!(lang.matches(&lang.info().name.to_lowercase()));
            assert!(lang.matches(&lang.info().english.to_lowercase()));
            for label in [listeners("123"), followers("123")] {
                assert!(label.ends_with(" • 123"), "{code}: {label}");
            }
            for m in 1..=12 {
                for date in [format!("2025-{m:02}"), format!("2025-{m:02}-19")] {
                    for label in [super::date(&date), short_date(&date)] {
                        assert!(
                            label.contains("2025") && !label.contains(['{', '}']),
                            "{code}: {label}"
                        );
                    }
                }
            }
            assert!(demo_bio("{}", "record").contains("{}"));
            assert!(partial_update(123, 456).contains("456"));
            assert!(nothing_found("hi{}").contains("hi{}"));
        }
        assert_eq!(
            serde_json::from_str::<Language>(r#""xx""#).unwrap(),
            Language::Uk
        );
        set(Language::De);
        assert_eq!(settings(), "Einstellungen");
        assert_eq!(grouped(1_234_567), "1.234.567");
        let text = listeners(grouped(1_234_567));
        set(Language::Hi);
        assert_eq!(grouped(1_234_567), "12,34,567");
        set(Language::Uk);
        assert_eq!(artist_stats(&text), listeners("1 234 567"));
    }
    #[test]
    fn plays_have_a_localized_privacy_threshold() {
        set(Language::Uk);
        assert_eq!(play_count(None), "—");
        assert_eq!(play_count(Some(0)), "Менше тисячі");
        assert_eq!(play_count(Some(999)), "Менше тисячі");
        assert_eq!(play_count(Some(1000)), "1 000");
        set(Language::En);
        assert_eq!(play_count(Some(999)), "Less than 1,000");
        assert_eq!(play_count(Some(5_000_123_456)), "5,000,123,456");
        set(Language::Uk);
    }

    #[test]
    fn artist_banner_and_playlist_saves_use_local_units() {
        set(Language::En);
        assert_eq!(artist_audience(28_563_110), "28.6M monthly listeners");
        assert_eq!(artist_audience(1_999_900), "2M monthly listeners");
        assert_eq!(artist_audience(999_999), "999,999 monthly listeners");
        assert_eq!(playlist_saves(1), "1 save");
        set(Language::Uk);
        assert_eq!(artist_audience(5_621_000), "Слухачі за місяць · 5,6 млн");
        assert_eq!(playlist_saves(22), "22 збереження");
        assert_eq!(playlist_saves(112), "112 збережень");
    }

    #[test]
    fn language_round_trip_and_cache_partition() {
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings.language, Language::Uk);
        settings.language = Language::En;
        let json = serde_json::to_string(&settings).unwrap();
        assert_eq!(
            serde_json::from_str::<Settings>(&json).unwrap().language,
            Language::En
        );
        let key = |lang| Store::catalog_key(Target::Home(lang), 0, None).unwrap().0;
        assert_ne!(key(Language::Uk), key(Language::En));
    }

    #[tokio::test]
    async fn concurrent_metadata_requests_use_their_own_locale() {
        let sample = |language| {
            REQUEST_LANGUAGE.scope(language, async {
                tokio::task::yield_now().await;
                (home(), track_count(1), track_count(21), date("2025-11-06"))
            })
        };
        let (uk, en) = tokio::join!(sample(Language::Uk), sample(Language::En));
        assert_eq!(
            uk,
            (
                "Головна",
                "1 трек".into(),
                "21 трек".into(),
                "6 листопада 2025 р.".into()
            )
        );
        assert_eq!(
            en,
            (
                "Home",
                "1 song".into(),
                "21 songs".into(),
                "November 6, 2025".into()
            )
        );
    }
}
