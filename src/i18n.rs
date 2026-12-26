//! Spotvoreny has a single UI language. Each metadata request carries a snapshot
//! so concurrent calls in the separate librespot process keep their own locale.
use serde::{Deserialize, Serialize};
#[cfg(not(test))]
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[repr(u8)]
pub enum Language {
    En,
    #[default]
    #[serde(other)]
    Uk,
}
impl Language {
    pub fn locale(self) -> &'static str {
        match self {
            Self::Uk => "uk-UA",
            Self::En => "en-US",
        }
    }
}

tokio::task_local! {pub static REQUEST_LANGUAGE: Language;}
#[cfg(not(test))]
static LANGUAGE: AtomicU8 = AtomicU8::new(Language::Uk as u8);
// Each GPUI test runs its own app on a separate thread.
#[cfg(test)]
thread_local! { static LANGUAGE: std::cell::Cell<Language> = const {std::cell::Cell::new(Language::Uk)}; }

pub fn set(language: Language) {
    #[cfg(not(test))]
    LANGUAGE.store(language as u8, Ordering::Relaxed);
    #[cfg(test)]
    LANGUAGE.set(language);
}
pub fn current() -> Language {
    REQUEST_LANGUAGE.try_with(|lang| *lang).unwrap_or_else(|_| {
        #[cfg(not(test))]
        if LANGUAGE.load(Ordering::Relaxed) == Language::En as u8 {
            Language::En
        } else {
            Language::Uk
        }
        #[cfg(test)]
        LANGUAGE.get()
    })
}

// Both locales share a key and the same compile-time checked arguments.
// Plain labels borrow static strings, including in the track list hot path.
macro_rules! messages {
    ($($name:ident $(($($arg:ident),+))? : $uk:literal, $en:literal;)*) => {
        $(messages!(@entry $name $(($($arg),+))? : $uk, $en);)*
    };
    (@entry $name:ident : $uk:literal, $en:literal) => {
        pub fn $name() -> &'static str {
            match current() {Language::Uk => $uk, Language::En => $en}
        }
    };
    (@entry $name:ident ($($arg:ident),+) : $uk:literal, $en:literal) => {
        pub fn $name($($arg:impl std::fmt::Display),+) -> String {
            match current() {
                Language::Uk => format!($uk, $($arg),+),
                Language::En => format!($en, $($arg),+),
            }
        }
    };
}

// Roles stored on older artist cards are localized strings. Translate only
// the known role field, leaving the names and bio supplied by Spotify intact.
macro_rules! roles {
    ($($name:ident: $uk:literal, $en:literal;)*) => {
        messages! { $($name: $uk, $en;)* }
        pub fn credit(role: &str) -> &str {
            match role {
                $($uk | $en => $name(),)*
                other => other,
            }
        }
    };
}
roles! {
    artist: "Виконавець", "Artist";
    featuring: "За участі", "Featuring";
    remix: "Ремікс", "Remix";
    actor: "Актор", "Actor";
    composer: "Композитор", "Composer";
    conductor: "Диригент", "Conductor";
    orchestra: "Оркестр", "Orchestra";
    contributor: "Учасник", "Contributor";
}

pub fn grouped(n: u64) -> String {
    let mut digits = n.to_string();
    for i in (1..digits.len()).rev().skip(2).step_by(3) {
        digits.insert(
            i,
            if current() == Language::En {
                ','
            } else {
                ' '
            },
        );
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
    let number = match current() {
        Language::Uk => n.replace(',', " "),
        Language::En => n.replace(' ', ","),
    };
    match label {
        "Слухачі за місяць" | "Monthly listeners" => listeners(number),
        "Підписники" | "Followers" => followers(number),
        _ => text.to_owned(),
    }
}

messages! {
    language: "Мова", "Language";

    no_available_tracks: "У плейлісті немає доступних треків", "No playable tracks in this playlist";
    empty_playlist: "Плейліст порожній", "This playlist is empty";
    select_soloist: "Вибери Soloist у Spotify Connect і спробуй знову", "Select Soloist in Spotify Connect and try again";
    duplicate_devices: "Кілька пристроїв мають однакову назву Soloist", "Several devices are named Soloist";
    rejected_session: "Spotify відхилив сеанс. Увійди знову.", "Spotify rejected the session. Sign in again.";
    check_dashboard: "Перевір доступ акаунта до застосунку в Dashboard.", "Check that your account has access to the app in the Dashboard.";
    session_failed: "Spotify не підключив librespot. Спробуй ще раз.", "Spotify couldn’t connect librespot. Try again.";
    library_account: "Вибери той самий акаунт Spotify, що й для медіатеки.", "Choose the Spotify account you use for your library.";
    sign_in_first: "Спершу увійди в Spotify", "Sign in to Spotify first";
    lrclib_failed: "Не вдалося підключитися до LRCLIB", "Couldn’t connect to LRCLIB";
    connect_librespot: "Підключи librespot у налаштуваннях", "Connect librespot in Settings";
    lyrics_offline: "Немає з’єднання зі Spotify для текстів пісень", "Can’t reach Spotify for lyrics";
    restricted: "Spotify обмежив доступ до цих даних", "Spotify restricted access to this content";
    rate_limited: "Ліміт запитів Spotify. Повтори пізніше", "Spotify request limit reached. Try again later";
    sign_in_again: "Увійди в Spotify знову", "Sign in to Spotify again";
    request_failed: "Не вдалося виконати запит Spotify", "Spotify request failed";
    control_denied: "Немає доступу до керування. Онови доступ у налаштуваннях", "Playback control unavailable. Renew access in Settings";
    dj_requires_session: "Підключи librespot для DJ", "Connect librespot to use DJ";
    dj_failed: "Не вдалося підключити DJ до Spotify", "Couldn’t connect DJ to Spotify";
    devices_failed: "Не вдалося отримати пристрої Spotify", "Couldn’t load Spotify devices";
    dj_timeout: "Немає відповіді від DJ", "DJ didn’t respond";
    dj_start_failed: "Spotify не запустив DJ на цьому пристрої", "Spotify couldn’t start DJ on this device";
    cancelled: "Вхід скасовано.", "Sign-in cancelled.";

    bad_uri: "Вкажи http://127.0.0.1:порт/шлях або http://[::1]:порт/шлях", "Enter http://127.0.0.1:port/path or http://[::1]:port/path";
    exchange_failed: "Spotify відхилив запит. Перевір Client ID, Client Secret і Redirect URI.", "Spotify rejected the request. Check the Client ID, Client Secret and Redirect URI.";
    reconnecting: "Немає зв’язку зі Spotify. Повторюємо підключення автоматично.", "Can’t reach Spotify. Reconnecting automatically.";
    check_id: "Перевір Client ID у Spotify Dashboard.", "Check the Client ID in your Spotify Dashboard.";
    enter_secret: "Введи Client Secret із налаштувань застосунку.", "Enter the Client Secret from your app settings.";
    session_expired: "Spotify відкликав або завершив сеанс. Увійди знову.", "Your Spotify session expired or was revoked. Sign in again.";
    check_credentials: "Перевір Client ID і Client Secret у Spotify Dashboard.", "Check the Client ID and Client Secret in your Spotify Dashboard.";
    port_busy: "Порт Redirect URI недоступний. Зміни порт тут і в Dashboard.", "Redirect URI port unavailable. Change the port here and in the Dashboard.";
    browser_failed: "Не вдалося відкрити браузер.", "Couldn’t open the browser.";
    redirect_timeout: "Час входу минув. Звір Redirect URI із Dashboard.", "Sign-in timed out. Check the Redirect URI in your Dashboard.";
    port_in_use: "Порт 8898 зайнятий", "Port 8898 is in use";
    sign_in_timeout: "Час входу минув.", "Sign-in timed out.";
    session_denied: "Spotify відхилив запит librespot.", "Spotify rejected the librespot request.";
    local_error: "Помилка локального з’єднання.", "Local connection error.";
    spotify_cancelled: "Вхід у Spotify скасовано.", "Spotify sign-in cancelled.";

    made_for: "Зроблено для", "Made for";
    public_playlist: "Публічний плейліст", "Public Playlist";
    saves: "збережень", "saves";
    playlist_preview: "Переглянути треки плейліста", "Browse playlist tracks";
    hide_in_playlist: "Приховати в цьому плейлісті на цьому пристрої", "Hide in this playlist on this device";
    track_hidden: "Трек приховано на цьому пристрої. Повернути можна в меню плейліста.", "Track hidden on this device. Restore it from the playlist menu.";
    restore_hidden: "Показати приховані треки", "Restore hidden tracks";
    tune_failed: "Не вдалося оновити рекомендації", "Could not update recommendations";
    reset_mix: "Скинути фільтр", "Reset filter";
    updating_mix: "Оновлення добірки…", "Updating recommendations…";
    made_for_you: "Зроблено для тебе", "Made For You";
    top_mixes: "Твої найкращі мікси", "Your top mixes";
    new_releases: "Нові релізи", "New releases";
    recently_played: "Нещодавно прослухане", "Recently played";
    top_artists: "Твої топвиконавці", "Your top artists";
    track_radio: "Радіо треку", "Song Radio";
    playlist: "Плейліст", "Playlist";
    album: "Альбом", "Album";
    podcast: "Подкаст", "Podcast";
    audiobook: "Аудіокнига", "Audiobook";
    library: "Медіатека", "Your Library";
    playlists: "Плейлісти", "Playlists";
    albums: "Альбоми", "Albums";
    singles: "Сингли й EP", "Singles & EPs";
    artists: "Виконавці", "Artists";
    demo_bio(artist,album): "{} • {}. 🎧 У деморежимі доступні тільки треки з локальної колекції.", "{} • {}. 🎧 Only tracks from the local collection are available in demo mode.";
    demo_playlist: "Демоплейліст", "Demo playlist";
    mix(value): "Мікс {}", "Mix {}";
    for_you: "Для тебе", "For you";

    connect_offline: "Немає зв’язку зі Spotify Connect", "Can’t reach Spotify Connect";
    bad_response: "Не вдалося прочитати відповідь Spotify", "Couldn’t read Spotify’s response";
    renew_spotify: "Онови доступ до Spotify у налаштуваннях", "Renew Spotify access in Settings";
    premium_required: "Spotify заборонив керування. Перевір доступ і Premium", "Spotify denied playback control. Check your permissions and Premium subscription";
    device_unavailable: "Пристрій недоступний. Онови список", "Device unavailable. Refresh the list";
    connect_failed: "Не вдалося виконати команду Spotify Connect", "Spotify Connect command failed";
    check_connection: "Перевір з’єднання та доступ до Spotify", "Check your connection and Spotify access";
    liked_songs: "Вподобані треки", "Liked Songs";
    listeners(value): "Слухачі за місяць • {}", "Monthly listeners • {}";
    followers(value): "Підписники • {}", "Followers • {}";

    soloist_failed: "Не вдалося запустити Soloist", "Couldn’t start Soloist";
    check_key: "Перевір API-ключ Soloist", "Check your Soloist API key";
    outdated: "Версія Soloist застаріла. Потрібне оновлення.", "Soloist is out of date. Update required.";
    rollback: "Відновлено попередню версію Soloist", "Previous version of Soloist restored";
    soloist_stopped: "Soloist зупинено. Перевір ключ або перезапусти рушій.", "Soloist stopped. Check the key or restart the player.";
    installed(version,suffix): "Soloist {} встановлено{}", "Soloist {} installed{}";
    restart_on_pause: " · перезапуск після паузи", " · restarting after pause";
    up_to_date: "Soloist актуальний", "Soloist is up to date";
    update_failed: "Не вдалося перевірити оновлення Soloist", "Couldn’t check for Soloist updates";
    download_failed: "Не вдалося завантажити Soloist. Перевір з’єднання.", "Couldn’t download Soloist. Check your connection.";
    invalid_key: "Soloist не прийняв ключ. Перевір його та спробуй ще раз.", "Soloist rejected the key. Check it and try again.";

    device_changed: "Активний пристрій змінився", "Active device changed";
    adding_busy: "Попереднє додавання ще триває", "Still adding the previous selection";
    no_playlist_access: "Немає доступу до плейліста", "Can’t access this playlist";
    spotify_offline: "Немає з’єднання зі Spotify", "Can’t reach Spotify";
    adding: "Додаємо до плейліста…", "Adding to playlist…";
    dj_starting: "Запускаємо DJ…", "Starting DJ…";
    dj_waiting: "Очікуємо на відтворення DJ…", "Waiting for DJ playback…";
    soloist_command_failed: "Soloist не виконав команду", "Soloist command failed";
    key_saved: "Ключ збережено. Обери Spotvoreny в Spotify Connect.", "Key saved. Choose Spotvoreny in Spotify Connect.";
    disconnected: "Зв’язок із Soloist втрачено", "Lost connection to Soloist";
    follow_failed: "Не вдалося змінити підписку. Перевір доступ Spotify", "Couldn’t update your follow status. Check Spotify access";
    saved: "Додано до медіатеки", "Added to Your Library";
    removed: "Вилучено з медіатеки", "Removed from Your Library";
    library_failed: "Не вдалося змінити медіатеку. Перевір доступ Spotify", "Couldn’t update Your Library. Check Spotify access";
    temporary_session: "Сеанс діятиме до виходу з програми", "You’ll stay signed in until you quit";
    reconnected: "З’єднання зі Spotify відновлено", "Reconnected to Spotify";
    session_ready: "Librespot підключено", "Librespot connected";
    removal_failed: "Не вдалося видалити дані входу із системного сховища", "Couldn’t remove sign-in details from the system keyring";
    partial_update(added,total): "Spotify підтвердив лише {} з {}. Перевір плейліст", "Spotify confirmed only {} of {}. Check the playlist";
    created_empty: "Створено порожній плейліст", "Empty playlist created";
    added_count(value): "Додано до плейліста · {}", "Added to playlist · {}";
    skipped(value): " · Пропущено {} недоступних", " · Skipped {} unavailable";
    updated: "Плейліст оновлено", "Playlist updated";
    track_failed: "Не вдалося завантажити дані треку", "Couldn’t load track details";
    theme_failed: "Не вдалося змінити тему DJ на цьому пристрої", "Couldn’t change the DJ theme on this device";
    switching_device: "Перемикаємо пристрій…", "Switching devices…";
    key_pending: "Натисни «Підключити» або очисть поле ключа.", "Click “Connect” or clear the key field.";
    key_error: "Перевір API-ключ Soloist.", "Check your Soloist API key.";
    soloist_unavailable: "Soloist недоступний. Перезапусти Spotvoreny.", "Soloist unavailable. Restart Spotvoreny.";
    redirect_copied: "Redirect URI скопійовано", "Redirect URI copied";
    configuring: "Налаштування Soloist…", "Setting up Soloist…";
    copy_key: "Скопіюй свій ключ Soloist", "Copy your Soloist key";
    checking: "Перевірка оновлень Soloist…", "Checking for Soloist updates…";
    dj_theme_device: "Для зміни теми DJ вибери Soloist", "Select Soloist to change the DJ theme";
    dj_no_queue: "Черга недоступна під час DJ", "The queue is unavailable during DJ playback";
    dj_device: "Для запуску DJ вибери Soloist", "Select Soloist to start DJ";
    loading_likes: "Завантажую решту вподобаних треків…", "Loading the rest of your Liked Songs…";
    no_tracks: "У списку немає треків", "No tracks in this list";
    add_failed: "Не вдалося додати трек", "Couldn’t add track";
    unsupported: "Soloist не підтримує цю дію", "Soloist doesn’t support this action";

    client_id: "Введи Client ID", "Enter Client ID";
    client_secret: "Введи Client Secret", "Enter Client Secret";
    soloist_key: "API-ключ Soloist", "Soloist API key";
    search_prompt: "Що хочеш послухати?", "What do you want to play?";
    find_track: "Знайти трек", "Find a track";
    playlist_name: "Назва плейліста", "Playlist name";
    dj_unconfirmed: "Soloist не підтвердив запуск DJ. Спробуй ще раз.", "Soloist didn’t confirm DJ playback. Try again.";
    save_failed: "Не вдалося зберегти зміни", "Couldn’t save changes";
    recent: "Нещодавні", "Recents";
    home: "Головна", "Home";
    profile: "Профіль", "Profile";
    settings: "Налаштування", "Settings";
    results: "Результати пошуку", "Search results";
    refreshing: "Оновлюю список зі Spotify…", "Refreshing from Spotify…";
    radio_requires_session: "Підключи librespot для радіо треку", "Connect librespot for Song Radio";
    sign_in: "Увійди в Spotify", "Sign in to Spotify";
    missing_track: "Немає даних про трек", "No track information";
    copied: "Посилання скопійовано", "Link copied";
    renew_access: "Онови доступ Spotify в налаштуваннях", "Renew Spotify access in Settings";
    repeat_off: "Без повтору", "Repeat off";
    repeat_all: "Повторювати список", "Repeat all";
    repeat_one: "Повторювати трек", "Repeat track";
    queued: "Додано до черги", "Added to queue";
    connected_soloist: "Підключено · Soloist", "Connected · Soloist";
    connected_phone: "Підключено · iPhone", "Connected · iPhone";
    copy_of(value): "Копія · {}", "Copy · {}";
    already_added: "Уже є в плейлісті", "Already in playlist";
    added: "Додано до плейліста", "Added to playlist";


    custom_order: "Власний порядок", "Custom order";
    title: "Назва", "Title";
    duration: "Тривалість", "Duration";
    columns: "Стовпці", "Columns";
    waveform: "Форма хвилі", "Waveform";
    musical_key: "Тональність", "Key";
    date_added: "Дата додавання", "Date added";
    added_column: "Додано", "Added";
    idle: "Нічого не грає", "Nothing playing";
    single: "Сингл", "Single";
    compilation: "Збірка", "Compilation";

    all: "Усе", "All";
    tracks: "Треки", "Songs";
    podcasts: "Подкасти", "Podcasts";
    episodes: "Епізоди", "Episodes";
    audiobooks: "Аудіокниги", "Audiobooks";
    episode: "Епізод", "Episode";
    query_too_long: "Скороти запит до 250 символів", "Shorten your search to 250 characters";

    empty_link: "Посилання порожнє", "The link is empty";
    install_clipboard: "Для надійного копіювання у Wayland встанови wl-clipboard", "Install wl-clipboard for reliable copying on Wayland";
    copy_failed: "Не вдалося скопіювати посилання", "Couldn’t copy link";

    verified_artist: "Підтверджено Spotify", "Verified by Spotify";
    artist_details: "Відомості про виконавця", "Artist details";
    beta: "Бета-версія", "Beta";
    world_rank(value): "№ {} у світі", "#{} in the world";
    photo_unavailable: "Фото недоступне", "Photo unavailable";
    about_app: "Про застосунок", "About Spotvoreny";
    about_app_hint: "Неофіційний клієнт Spotify для Linux", "Unofficial Spotify client for Linux";
    app_version(value): "Версія {}", "Version {}";
    app_license: "Ліцензія", "License";
    artist_followers: "Підписники", "Followers";
    artist_monthly(value): "Слухачі за місяць · {}", "{} monthly listeners";
    artist_listeners: "Слухачі за місяць", "Monthly listeners";
    listener_cities: "Де слухають найбільше", "Top cities";
    city_count(value): "Слухачі · {}", "{} listeners";
    about_artist: "Про виконавця", "About the artist";
    view_artist: "До виконавця", "View artist";

    more_access: "Spotify потребує додаткового доступу", "Spotify needs additional permissions";
    request_limit: "Ліміт запитів Spotify", "Spotify request limit reached";
    retry: "Повторити", "Try again";
    load_failed: "Не вдалося завантажити зі Spotify", "Couldn’t load from Spotify";
    show_more: "Показати ще", "Show more";
    hours_minutes(hours,minutes): "{} год {} хв", "{} hr {} min";
    minutes_seconds(minutes,seconds): "{} хв {} с", "{} min {} sec";
    discography: "Дискографія", "Discography";
    related: "Схожі виконавці", "Fans also like";
    explore_artist: "Більше про виконавця", "Explore more";
    appears_on: "За участі", "Appears On";
    discovered_on: "У плейлістах", "Discovered On";
    plays: "Прослуховування", "Plays";
    below_thousand: "Менше тисячі", "Less than 1,000";
    show_all: "Показати все", "Show all";
    collapse: "Згорнути", "Show less";
    more: "Ще", "More";
    all_releases: "Усі", "All";
    no_releases: "У цій категорії немає релізів", "No releases in this category";
    empty_history: "Історія прослуховувань порожня", "No listening history yet";
    no_collections: "Spotify поки не повернув добірок", "Spotify hasn’t returned any collections yet";
    spotify_link(value): "Відкрити в Spotify • {}", "Open in Spotify • {}";
    saving: "Збереження…", "Saving…";
    renew: "Оновити доступ", "Renew access";
    following: "Підписано", "Following";
    follow: "Підписатися", "Follow";
    popular: "Популярні треки", "Popular";
    see_more: "Показати більше", "See more";
    see_less: "Згорнути", "See less";
    artist_requires_session: "Підключи librespot для треків і біографії", "Connect librespot for tracks and artist bio";
    no_spotify_tracks: "Spotify не повернув треків", "Spotify returned no tracks";
    photos: "Переглянути фотографії", "View photos";

    music: "Музика", "Music";
    home_requires_session: "Підключи librespot для персональних добірок Spotify.", "Connect librespot for personalized Spotify recommendations.";
    setup: "Налаштувати", "Set up";
    no_podcasts: "Spotify поки не повернув подкастів", "Spotify hasn’t returned any podcasts yet";
    no_books: "Spotify поки не повернув аудіокниг", "Spotify hasn’t returned any audiobooks yet";
    no_shelves: "Немає доступних добірок", "No collections available";
    go_search: "Перейти до пошуку", "Go to Search";

    lyrics: "Текст пісні", "Lyrics";
    expand_lyrics: "Розкрити на всю панель", "Expand to full panel";
    current_line: "До поточного рядка", "Jump to current line";

    view_profile: "Переглянути профіль", "View profile";
    open_spotify: "Відкрити у Spotify", "Open in Spotify";
    sign_out: "Вийти з акаунта", "Log out";
    refresh: "Оновити список", "Refresh list";
    no_devices: "Немає доступних пристроїв. Відкрий Spotify на іншому пристрої та онови список.", "No devices available. Open Spotify on another device and refresh.";
    switching: "Перемикання…", "Switching…";
    no_control: "Керування недоступне", "Control unavailable";
    active_device: "Активний пристрій", "Active device";
    computer: "Комп’ютер", "Computer";
    phone: "Телефон", "Phone";
    speaker: "Колонка", "Speaker";
    tv: "Телевізор", "TV";
    tablet: "Планшет", "Tablet";

    unlike: "Прибрати з уподобаних", "Remove from Liked Songs";
    like: "Вподобати", "Add to Liked Songs";
    credits: "Учасники запису", "Credits";
    now_playing: "Зараз грає", "Now Playing";
    actions: "Інші дії", "More options";
    expand: "Розгорнути", "Expand";

    nothing_found(value): "Нічого не знайдено за запитом «{}»", "No results for “{}”";
    check_spelling: "Перевір написання або спробуй інший запит.", "Check your spelling or try another search.";
    recent_searches: "Нещодавні пошуки", "Recent searches";
    clear_searches: "Очистити історію пошуку", "Clear recent searches";
    clear_searches_title: "Очистити історію пошуку?", "Clear recent searches?";
    clear_searches_note: "Усі нещодавні пошуки цього акаунта на цьому пристрої буде видалено.", "This will remove all recent searches for this account on this device.";
    clear_searches_confirm: "Очистити", "Clear";
    forget_search: "Видалити з історії пошуку", "Remove from recent searches";
    search_help: "Знайди трек, виконавця, альбом або подкаст.", "Search for a song, artist, album or podcast.";
    top_result: "Найкращий результат", "Top result";
    track_by(value): "Трек • {}", "Song • {}";
    audiobook_spotify: "Аудіокнига • Відкрити в Spotify", "Audiobook • Open in Spotify";

    general: "Загальні", "General";
    visualizer: "Візуалізатор", "Visualizer";
    connections: "Підключення", "Connections";
    keyboard: "Клавіші", "Shortcuts";
    window_layout: "Інтерфейс", "Interface";
    player_panel: "Показувати праву панель", "Show the right sidebar";
    close_settings: "Закрити налаштування", "Close settings";
    demo_mode: "Деморежим", "Demo mode";
    spotify_account: "Обліковий запис Spotify", "Spotify account";
    local_library: "Локальна медіатека", "Local library";
    cancel: "Скасувати", "Cancel";
    logout: "Вийти", "Log out";
    connected: "Підключено", "Connected";
    not_connected: "Не підключено", "Not connected";
    demo_player: "Демонстраційний плеєр", "Demo player";
    devices: "Пристрої", "Devices";
    reconnect: "Перепідключити", "Reconnect";
    connect: "Підключити", "Connect";
    connect_hint: "Для міксів, DJ і текстів пісень увійди в той самий акаунт Spotify.", "Sign in to the same Spotify account for mixes, DJ and lyrics.";
    personal_key: "Персональний API-ключ", "Personal API key";
    get_key_link: "Отримати ключ ↗", "Get key ↗";
    paste_key: "Вставити ключ із буфера", "Paste key from clipboard";
    controls: "Керування плеєром", "Player controls";
    check_updates: "Перевірити оновлення", "Check for updates";
    restart: "Перезапустити", "Restart";
    compact_list: "Компактний список треків", "Compact track list";
    collapse_library: "Згорнути медіатеку", "Collapse library";
    panel_hint: "Обкладинка, текст пісні та виконавець праворуч.", "Show artwork, lyrics and artist on the right.";
    smooth_scrolling: "Плавне прокручування коліщатком", "Smooth mouse wheel scrolling";
    canvas_hint: "Показувати відео в панелі «Зараз грає».", "Show video in the Now Playing panel.";
    lyrics_settings: "Тексти пісень", "Lyrics";
    follow_line: "Стежити за поточним рядком", "Follow the current line";
    lrclib: "Шукати тексти на LRCLIB", "Search LRCLIB for lyrics";
    lrclib_hint: "Якщо Spotify не надав текст, LRCLIB отримає назву треку, виконавця, альбом і тривалість.", "If Spotify has no lyrics, LRCLIB will receive the track title, artist, album and duration.";
    playback: "Відтворення", "Playback";
    play_pause: "Пауза або відтворення", "Play or pause";
    space: "Пробіл", "Space";
    seek: "Перемотати на 5 секунд", "Seek 5 seconds";
    skip: "Попередній або наступний трек", "Previous or next track";
    change_volume: "Змінити гучність", "Adjust volume";
    navigation: "Навігація", "Navigation";
    search: "Пошук", "Search";
    queue: "Черга", "Queue";
    refresh_tracks: "Оновити список треків", "Refresh track list";
    close_panel: "Закрити панель або меню", "Close panel or menu";

    copy: "Копіювати", "Copy";
    account: "Акаунт Spotify", "Spotify account";
    audio_lyrics: "Звук і тексти", "Audio and lyrics";
    session: "Сеанс Spotify", "Spotify session";
    connecting: "Підключаємося…", "Connecting…";
    try_now: "Спробувати зараз", "Try now";
    relogin: "Увійти знову", "Sign in again";
    edit_details: "Змінити дані", "Edit details";
    restoring: "Відновлюємо сеанс", "Restoring session";
    checking_login: "Перевіряємо збережений вхід у Spotify.", "Checking saved Spotify sign-in.";
    confirm: "Підтвердь вхід", "Sign in to continue";
    confirm_hint: "Дозволь доступ у браузері й повернись сюди. Налаштування продовжиться автоматично.", "Allow access in your browser and come back here. Setup will continue automatically.";
    spotify_login: "Вхід у Spotify", "Sign in to Spotify";
    create_app: "Створи застосунок і скопіюй його дані з панелі розробника.", "Create an app and copy its details from the developer dashboard.";
    redirect_hint: "Додай цю адресу до Redirect URIs у налаштуваннях застосунку.", "Add this address to Redirect URIs in your app settings.";
    login_with_spotify: "Увійти через Spotify", "Log in with Spotify";
    switch_account: "Змінити акаунт", "Switch account";
    get_key: "Отримати ключ", "Get key";
    soloist_setup: "Налаштовуємо Soloist…", "Setting up Soloist…";
    playable: "Можна відтворювати музику на цьому комп’ютері.", "You can play music on this computer.";
    select_device: "Відкрий Spotify та вибери Spotvoreny у списку пристроїв Spotify Connect.", "Open Spotify and choose Spotvoreny in Spotify Connect.";
    external_soloist: "Очікуємо з’єднання із зовнішнім Soloist.", "Waiting for the external Soloist player.";
    key_hint: "Введи ключ Soloist для відтворення музики.", "Enter a Soloist key to play music.";
    api_key: "API-ключ", "API key";
    grant_hint: "Підтвердь доступ до того самого акаунта в браузері.", "Authorize the same account in your browser.";
    access_enabled: "Доступ до персональних міксів і текстів пісень увімкнено.", "Personalized mixes and lyrics are enabled.";
    session_hint: "Увійди в той самий акаунт для персональних міксів і текстів пісень.", "Sign in to the same account for personalized mixes and lyrics.";
    open_app: "Відкрити Spotvoreny", "Open Spotvoreny";

    invalid_hex: "Введи колір у форматі #RRGGBB", "Enter a color in #RRGGBB format";
    gradient_full: "У градієнті може бути до 8 кольорів", "A gradient can have up to 8 colors";
    off: "Вимк.", "Off";
    spectrum: "Спектр", "Spectrum";
    wave: "Хвиля", "Wave";
    mirror: "Дзеркало", "Mirror";
    contour: "Контур", "Contour";
    glow: "Сяйво", "Glow";
    bar_count: "Кількість стовпчиків", "Bar count";
    mode: "Режим", "Mode";
    brightness: "Яскравість", "Brightness";
    soft: "М’яко", "Soft";
    normal: "Звичайно", "Normal";
    bright: "Яскраво", "Bright";
    visualizer_hint: "У плеєрі візуалізатор реагує на локальний звук Soloist через PipeWire.", "The player visualizer responds to local Soloist audio via PipeWire.";
    frame_rate: "Частота кадрів", "Frame rate";
    cover_colors: "З обкладинки", "From artwork";
    custom_colors: "Власні кольори", "Custom colors";
    colors: "Кольори", "Colors";
    presets: "Готові градієнти", "Gradient presets";
    palette(count,limit): "Палітра · {} з {}", "Palette · {} of {}";
    reverse: "Розвернути", "Reverse";
    add_color: "+ Додати", "+ Add";
    one_color: "Один колір", "Single color";
    hex_hint: "Введи HEX-код. «Один колір» замінить ним усю палітру.", "Enter a HEX code. “Single color” replaces the whole palette with it.";

    dj_talking: "DJ говорить", "DJ speaking";
    changing_theme: "Змінюємо тему…", "Changing theme…";
    dj_theme: "Змінити тему DJ", "Change DJ theme";
    dj_ask: "Запит до DJ", "Ask DJ";
    dj_change: "Змінити тему", "Change theme";
    dj_prompt: "Введи запит англійською", "Type your request in English";
    dj_pick: "На вибір DJ", "Let DJ pick";
    dj_send: "Надіслати запит", "Send request";
    dj_sending: "Надсилаємо запит…", "Sending request…";
    dj_sent: "Запит надіслано. Чекаємо на відповідь DJ…", "Request sent. Waiting for DJ…";
    dj_applied: "DJ отримав твій запит", "DJ received your request";
    dj_no_confirmation: "DJ не підтвердив запит. Перевір відтворення.", "DJ didn’t confirm the request. Check playback.";
    dj_request_failed: "Не вдалося передати запит DJ. Перевір відтворення.", "Couldn’t send the DJ request. Check playback.";
    dj_length: "Скороти запит до 500 символів", "Shorten your request to 500 characters";
    dj_start_hint: "Надсилання запустить DJ на Soloist", "Sending will start DJ on Soloist";
    copy_link: "Скопіювати посилання", "Copy link";
    remove_library: "Вилучити з медіатеки", "Remove from Your Library";
    add_library: "Додати до медіатеки", "Add to Your Library";
    playlist_info(value): "Плейліст • {}", "Playlist • {}";
    playlist_owner(value): "Плейліст • {}", "Playlist • {}";
    demo: "Демо", "Demo";
    category_empty: "У цій категорії поки порожньо", "This category is empty";
    minutes(value): "{} хв", "{} min";
    follower_count(value): "Підписники {}", "Followers {}";
    following_count(value): "Підписки {}", "Following {}";
    open_in_spotify: "Відкрити в Spotify", "Open in Spotify";
    public_playlists: "Публічні плейлісти", "Public playlists";
    playlists_require_session: "Підключи librespot для перегляду плейлістів", "Connect librespot to view playlists";
    no_public_playlists: "Ще немає публічних плейлістів", "No public playlists yet";
    release_date: "Дата виходу", "Release date";
    tracks_not_found: "Треків не знайдено", "No tracks found";
    pause_buffering: "Буферизація · натисни для паузи", "Buffering · click to pause";
    offline: "Офлайн", "Offline";
    next_up: "Далі в черзі", "Next in queue";
    fullscreen: "На весь екран", "Full screen";
    play_first: "Спершу увімкни трек", "Play a track first";
    no_lyrics: "Для цього треку тексту не знайдено", "No lyrics found for this track";
    try_again: "Спробувати ще", "Try again";
    add_to_playlist: "Додати до плейліста", "Add to playlist";
    description: "Опис плейліста", "Playlist description";
    this_computer: "Цей комп’ютер · Soloist", "This computer · Soloist";
    disconnect: "Від’єднати Soloist", "Disconnect Soloist";
    reconnect_soloist: "Підключити Soloist знову", "Reconnect Soloist";
    queue_saved: "Зв’язок втрачено. Чергу й позицію збережено.", "Connection lost. Queue and position saved.";
    simulated: "Демо · пристрої змодельовано", "Demo · simulated devices";
    playback_device: "Пристрій відтворення", "Playback device";
    remove_from_playlist: "Прибрати з плейліста", "Remove from playlist";
    add_to_queue: "Додати до черги", "Add to queue";
    go_radio: "Перейти до радіо треку", "Go to Song Radio";
    go_artist: "Перейти до виконавця", "Go to artist";
    go_album: "Перейти до альбому", "Go to album";
    rename: "Перейменувати", "Rename";
    queue_list: "Додати список до черги", "Add list to queue";
    compact: "Компактний список", "Compact list";
    sort: "Сортування", "Sort by";
    new_playlist_hint: "Створити приватний плейліст і додати до нього вибране.", "Create a private playlist and add your selection.";
    new_playlist: "Новий плейліст", "New playlist";
    add_new: "До нового", "To a new playlist";
    create: "Створити", "Create";
    save: "Зберегти", "Save";
    login_title: "Вхід · Spotvoreny", "Sign in · Spotvoreny";
    setup_title: "Налаштування · Spotvoreny", "Setup · Spotvoreny";
    buffering(value): "Буферизація Soloist · {}", "Soloist buffering · {}";
    retry_position: "Повторити з цієї позиції", "Retry from this position";
}

pub fn track_count(n: usize) -> String {
    let noun = match current() {
        Language::Uk => match (n % 100, n % 10) {
            (11..=14, _) => "треків",
            (_, 1) => "трек",
            (_, 2..=4) => "треки",
            _ => "треків",
        },
        Language::En if n == 1 => "track",
        Language::En => "tracks",
    };
    format!("{n} {noun}")
}

pub fn short_date(date: &str) -> String {
    let mut parts = date.split('-');
    let year = parts.next().unwrap_or_default();
    let Some(i) = parts
        .next()
        .and_then(|m| m.parse::<usize>().ok())
        .filter(|i| (1..=12).contains(i))
    else {
        return year.into();
    };
    let day = parts
        .next()
        .and_then(|d| d.parse::<u8>().ok())
        .filter(|d| (1..=31).contains(d));
    match current() {
        Language::En => {
            let m = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ][i - 1];
            day.map_or_else(|| format!("{m} {year}"), |d| format!("{m} {d}, {year}"))
        }
        Language::Uk => {
            let m = [
                "січ", "лют", "бер", "квіт", "трав", "черв", "лип", "серп", "вер", "жовт", "лист",
                "груд",
            ][i - 1];
            day.map_or_else(|| format!("{m}. {year}"), |d| format!("{d} {m}. {year}"))
        }
    }
}

pub fn date(date: &str) -> String {
    const MONTHS: [(&str, &str, &str); 12] = [
        ("січень", "січня", "January"),
        ("лютий", "лютого", "February"),
        ("березень", "березня", "March"),
        ("квітень", "квітня", "April"),
        ("травень", "травня", "May"),
        ("червень", "червня", "June"),
        ("липень", "липня", "July"),
        ("серпень", "серпня", "August"),
        ("вересень", "вересня", "September"),
        ("жовтень", "жовтня", "October"),
        ("листопад", "листопада", "November"),
        ("грудень", "грудня", "December"),
    ];
    let mut parts = date.split('-');
    let year = parts.next().unwrap_or_default();
    let Some(month) = parts
        .next()
        .and_then(|v| v.parse::<usize>().ok())
        .and_then(|v| v.checked_sub(1))
        .and_then(|i| MONTHS.get(i))
    else {
        return year.to_owned();
    };
    let day = parts
        .next()
        .and_then(|v| v.parse::<u8>().ok())
        .filter(|d| (1..=31).contains(d));
    match (current(), day) {
        (Language::En, Some(day)) => format!("{} {day}, {year}", month.2),
        (Language::En, None) => format!("{} {year}", month.2),
        (Language::Uk, Some(day)) => format!("{day} {} {year} р.", month.1),
        (Language::Uk, None) => format!("{} {year} р.", month.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cache::Store, catalog::Target, model::Settings};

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
                "1 track".into(),
                "21 tracks".into(),
                "November 6, 2025".into()
            )
        );
    }
}
