# Spotvoreny

An unofficial Spotify client for Linux with Ukrainian and English interfaces, written in Rust and GPUI 0.2.2. Soloist handles local audio playback. The account connection uses your own Spotify Web API application. Optional metadata comes from librespot. Live mode is the default.

## Arch Linux / KDE

Use a current stable Rust toolchain, a working Vulkan driver and a running audio session. On a Plasma desktop with Rust and drivers installed, the usual build dependencies are

```sh
sudo pacman -S --needed base-devel pkgconf fontconfig libxcb libxkbcommon libxkbcommon-x11 wayland vulkan-icd-loader xdg-utils wl-clipboard noto-fonts noto-fonts-emoji
cargo run --locked
```

For a standalone executable, run `cargo build --release --locked`. Run `./install-desktop.sh` after building to install the executable, launcher and app icon for your user. The installer requires `desktop-file-utils` and `librsvg` for the PNG icon sizes. Run it once even when using `cargo run` so Wayland can match the window to its launcher. The player window title follows the selected song, including while paused. For a development build, use `./install-desktop.sh target/debug/spotvoreny`. Rerun the installer after rebuilding to update the menu copy. The app embeds Inter, icons and demo artwork. Spotify Soloist is downloaded separately from Spotify.

Wayland link buttons use `wl-copy` from `wl-clipboard`. For the optional live visualizer on Arch, install `pipewire` and `pipewire-audio`.

## First run

Choose **Українська** or **English** on the sign-in screen or under **Settings → General → Appearance → Language**. Ukrainian is the default. The selection takes effect immediately and is saved locally. Spotify supplies its own titles, descriptions and lyrics.

The startup animation uses GPUI’s Vulkan renderer while the app connects in the background. Click or press Escape to skip it.

1. Create a Web API application in the [Spotify Developer Dashboard](https://developer.spotify.com/dashboard). Under **Redirect URIs**, register `http://127.0.0.1:8888/callback` and save. If that port is in use, choose another port in both places. The app accepts HTTP loopback callbacks on an explicit IP and port, including IPv6. Spotify rejects `localhost`.
2. The **Вхід у Spotify** window opens automatically when there is no saved session. Enter your **Client ID**, **Client Secret** and the exact **Redirect URI**. **Копіювати** copies the URI for the Dashboard. You can prefill the ID with `SPOTVORENY_CLIENT_ID`.
3. Click **Увійти через Spotify**. Approve access in the browser and return to Spotvoreny. The app listens only on the configured loopback address while you sign in. Escape cancels the attempt.
4. On **Звук і тексти**, check Soloist. If already paired, it appears as **Підключено**. Otherwise, click **Отримати ключ** to generate your own [Soloist API key](https://developer.spotify.com/dashboard/soloist) with a Premium account. Paste it into the masked field and click **Підключити**. The app passes the key to Soloist over stdin. Clear the key from your clipboard history.
5. When Soloist starts, open Spotify on the same local network and choose **Spotvoreny** in Spotify Connect. Use the same account for both connections. Soloist retains this pairing independently of your library login.
6. Next to **librespot**, click **Підключити** and approve the separate streaming grant with the same account for radio, mixes, DJ, pins, new releases, artist metadata and Spotify lyrics. The browser returns to `http://127.0.0.1:8898/login` for this grant. Only the personal app callback from step 1 belongs in your Developer Dashboard.
7. Click **Відкрити Spotvoreny** to open the player. You can finish setting up Soloist and librespot later in the player. A valid saved sign-in takes you directly to the player on subsequent launches.

### How sign-in works

Spotvoreny uses the [Authorization Code flow](https://developer.spotify.com/personal/documentation/web-api/concepts/authorization-code-flow) for a personally configured app. The local client sends your app credentials to Spotify's token endpoint with HTTP Basic authentication for both code exchange and refresh. The browser receives the public Client ID and a random state value. A successful `GET /v1/me` identifies the signed-in user. Spotify controls access. Spotvoreny does not check the subscription tier.

Keep the Client Secret private. Each person should configure their own app. Never bundle a shared secret in a distributed binary. For a general-purpose public desktop client Spotify recommends [PKCE](https://developer.spotify.com/personal/documentation/web-api/concepts/authorization-code-pkce-flow). Spotvoreny saves the app settings and refresh token together through the system Secret Service as soon as Spotify issues the token. If the keyring is unavailable, the session is memory-only. Sign out via the profile menu to remove saved credentials and switch applications. Old login entries from the previous client are ignored.

If Spotify is unreachable during session restore or token renewal, Spotvoreny keeps the saved login and retries after 2, 4, 8, 16 and 32 seconds, then once a minute. Choose **Спробувати зараз** to retry immediately or **Увійти знову** to authorize in a browser. If Spotify rejects the credentials, automatic retries stop.

The optional metadata session uses librespot’s public client and a separate PKCE flow with the `streaming` scope. Spotvoreny checks the session username against the library account before saving the reusable librespot credential in the same Secret Service entry. Signing out clears both grants. The isolated metadata process receives the session credential through a private pipe. Home requests also use the personal access token for Spotify’s account context. The app secret and refresh token stay in the main process. Soloist continues to handle local playback.

### Home and artists

Home uses Spotify’s personalized Home feed for quick links, rows and individual recommendations. The feed requires the librespot connection. Its rows follow Spotify’s order and the client requests the selected language. Only `--demo` uses sample cards.

Swipe horizontally over a row of cards, use Shift with the mouse wheel, or click the row’s arrows. Each row moves independently. Home, artist pages and mixed search results load the next page near the end of a row when Spotify provides a continuation. Ordinary vertical scrolling still moves the page. Home displays individual Spotify recommendations in a two-column grid below the rows.

The library combines playlists, mixes, saved albums, singles, EPs and followed artists from Spotify’s `libraryV3` query. Pinned items stay at the top. Without librespot, the client uses the Web API for [saved releases](https://developer.spotify.com/personal/documentation/web-api/reference/get-users-saved-albums) and [followed artists](https://developer.spotify.com/personal/documentation/web-api/reference/get-followed). Click a category in the sidebar to filter both library views. Click it again to show everything. Hover over a card to reveal the Play button. Open a mix and click **+** to [save it to your Spotify library](https://developer.spotify.com/personal/documentation/web-api/reference/save-library-items). The green check removes it from your library. The displayed state changes after Spotify confirms the request.

Spotify playlists use the banner or cover supplied by Spotify. Scroll down to keep Play and the playlist title above the column headers. Click the small cover beside Play to browse tracks. Playback starts only when you press Play. Some mixes offer a horizontal row of recommendation filters. Selecting one requests an updated mix from Spotify.

On personalized mixes, hover over a track and click **×** to hide it locally for this account and playlist. Use the playlist’s **…** menu to restore hidden tracks. This setting does not change your recommendations on Spotify.

Hover over the playlist header and click the arrow at its right edge to choose columns. The menu stays open for multiple changes. Click outside it or press Escape to close it. Choices persist across playlists. Narrow windows prioritize recently enabled columns. Click **Title** repeatedly to cycle through title and artist sorting in both directions and return to the original order.

With librespot connected, Spotify supplies BPM, Camelot key colors and three-band waveform previews. A dash indicates missing data. Release dates come from album metadata. Spotvoreny requests extra details for visible rows and caches them per account for seven days. Sorting by BPM, key or release date also loads missing values for the rest of the filtered list.

Click your avatar and choose **Профіль** to see your Spotify profile. The avatar comes from the sign-in response. The app shows your initial if no photo is available. Public playlists and visible follower counts load through librespot when you open the profile and are cached per account for ten minutes. You can also copy the public profile link or open it in Spotify.

Right-click a track, album, artist, playlist, podcast or episode and choose **Скопіювати посилання**. The share button on a detail page or in Now Playing also copies an `open.spotify.com` link to the clipboard.

**Зараз грає** opens by default. Change it under **Налаштування → Загальні → Вигляд → Панель «Зараз грає»**. Click the current cover to return to the panel from the queue or lyrics. With librespot connected and FFmpeg installed, Spotify Canvas loops silently in the panel and pauses with the song. Disable it under **Налаштування → Загальні → Вигляд → Spotify Canvas**. The app only asks Spotify for the visible track. It keeps up to eight recent Canvas results in memory for five minutes, with a 24 MiB limit on compressed clips. Decoding stops when the panel closes. Until the first frame arrives, or if there is no video, a square cover appears above the title. The artist preview shows up to three lines of the biography.

Click DJ in Home or the library to start a Spotify DJ session on Soloist through Connect. The current page stays open. While DJ is starting or active, the queue closes and the queue button and shortcut are unavailable. DJ requires a supported Spotify account and a paired Soloist device.

A status message stays visible while Spotify starts DJ and Soloist confirms playback. Shuffle is hidden during DJ playback. Click the blue waveform button in place of Repeat to open the DJ menu above it. Choose **Change theme** to send a Connect `jump` signal to the active Soloist device and [change the mood](https://support.spotify.com/co-en/article/dj/). Next still skips one song. While Soloist reports a DJ announcement, Previous, Pause, Next and the DJ button are disabled. The same restriction applies to Space and Ctrl+Left/Right.

To make a request, use the same menu or right-click a DJ card and choose **Ask DJ**. Type an English request for DJ X or click a suggestion to edit it. Press Enter or click the arrow to send. **Let DJ pick** immediately requests a set without sending your draft. Press Escape, click the waveform again or click outside to dismiss the menu. Starting from a card activates DJ on Soloist before sending the request.

Opening the menu requests ideas from Spotify using the current track URI. If Spotify returns none, three built-in examples remain available. Requests use the Spotify prompt format described in [DJX](https://github.com/Shinsha1337/djx-spicetify/blob/main/src/01-core.js). No Spicetify installation is required. Spotvoreny keeps drafts in memory and waits up to 30 seconds for a new DJ request ID from Soloist. A missing confirmation does not necessarily mean Spotify rejected the request.

Click the description beneath a playlist title to read the full text. Click an album name in the track list to open that album. Long album names end in an ellipsis. In the player bar, long track titles and artist names scroll back and forth.

Click an artist name in a track row or the player to open the artist’s page. **Popular** shows the first five tracks. **See more** expands the list to the full top ten. **See less** collapses it without changing the playback queue. Spotify supplies popular songs, releases, similar artists, photos, audience figures and biography when available. The worldwide rank appears only when Spotify returns `worldRank`. Click **Про виконавця** to jump to the three-line preview at the bottom of the artist page. Click the card to read the full biography, then click a gallery photo to enlarge it. Use the arrow keys to browse photos. Biography emoji use the system emoji font chosen by Fontconfig. Restart the client after changing the default emoji font.

Below the discography, switch between **Appears On**, **Fans also like** and **Discovered On** to browse guest releases, artists and playlists supplied by Spotify. Empty categories are hidden. The artist’s top ten and album track lists show Spotify play counts with the streaming grant connected. Counts below 1,000 are shown as **Less than 1,000**. A dash means Spotify did not provide a count.

Discography loads independently of the popular tracks. The discography tabs show all releases, albums, or singles and EPs together. Album pages include the release date at Spotify’s available precision, artist links, label and ℗/© notices when provided. The client treats a Web API single with four to six tracks as an EP unless more specific metadata is available. Album pages are cached for 24 hours.

The personal API serves albums and podcast episodes. Spotify can change the private Pathfinder queries for personalized feeds and artist metadata independently of the Web API. See the protocol examples in [Spotifast](https://github.com/crmne/spotifast/tree/main/src), particularly `made_for_you.rs`, `new_releases.rs`, `session_reads.rs` and `player.rs`.

### Library cache

After Spotify confirms the account, Spotvoreny reads metadata from `$XDG_CACHE_HOME/spotvoreny/library-v1` or `~/.cache/spotvoreny/library-v1`. Each account has a separate directory. Signing out clears that account’s cache. The files contain library, Home and artist metadata. Artist profiles, recording credits and discography pages are cached for thirty minutes. Follow status is checked separately. Credentials stay in Secret Service and Soloist manages audio separately.

On startup, playlists, pins and Liked Songs reuse data for ten minutes. Recent plays reuse data for two minutes. Home is cached for thirty minutes per language. When a playlist’s Spotify `snapshot_id` is unchanged, its tracks can be reused across launches. Confirmed edits update or invalidate the affected cache.

Spotvoreny can display a cached first page up to a day old while refreshing Home, mixes, podcasts, artists and the public profile. Album tracks appear before supplementary rights and release metadata arrive. Independent catalog requests share a librespot session, with up to four requests in flight. Mixes, radio and popular tracks request metadata in batches of up to 30 unique tracks.

Public Spotify artwork with a stable image ID is cached separately in `$XDG_CACHE_HOME/spotvoreny/art-v1` (default `~/.cache/spotvoreny/art-v1`). This cache is shared across sign-ins and evicts older files at 128 MiB. Signed URLs are excluded.

For an older Liked Songs cache, Spotvoreny compares Spotify’s total and first page with the saved list. If the overlap matches, it reuses the rest and includes any new tracks at the start. Deletions or a mismatch can require full pagination. Changes deeper in the list that preserve both the total and the first page are reconciled on the next sync after seven days. Press **Ctrl+R** in a library playlist, Liked Songs or Recent to refresh that entire list immediately.

## Playback and updates

Click the device in the player bar to load [available Spotify Connect devices](https://developer.spotify.com/personal/documentation/web-api/reference/get-a-users-available-devices). Select a device to [transfer playback](https://developer.spotify.com/personal/documentation/web-api/reference/transfer-a-users-playback) while preserving the playing or paused state. The transfer requires Premium. Restricted devices and devices without an ID cannot be selected. Use the refresh button to discover devices that have just come online. Remote controls use the selected device ID. DJ and the audio visualizer require local Soloist playback.

While Soloist buffers, the player shows a loading indicator. After five seconds you can retry from the current position. This sends a seek only when clicked.

Open **Налаштування → Загальні → Soloist** for key management, updates and restart.

- Managed Linux installs live in `$XDG_DATA_HOME/spotvoreny/soloist`, falling back to `~/.local/share/spotvoreny/soloist`. Keep this directory private. Soloist owns the saved key, device session and audio cache.
- Spotvoreny checks the [official archive](https://developer.spotify.com/personal/documentation/soloist/reference/downloads-and-updates) at startup and every six hours after setup, using HTTP validators. Downloads use HTTPS. The updater extracts only the executable into a temporary file, checks its version and atomically replaces the installed file. A previous build is retained for rollback. Automatic restarts wait until playback pauses. A manually requested key replacement or restart interrupts playback.
- The existing key survives updates. If you rotate it in the [dashboard](https://developer.spotify.com/dashboard/soloist), use the same clipboard action to save the replacement. See [Soloist authentication](https://developer.spotify.com/personal/documentation/soloist/concepts/authentication).
- An existing standalone Soloist process can be used via `SPOTVORENY_SOLOIST_ADDR=127.0.0.1:9090 cargo run --locked` with its local WebSocket enabled. This setting disables managed startup and installation controls. Without a managed install the app also looks for Soloist's standard WebSocket files, then checks port 9090. External processes are never upgraded or stopped.
- Only loopback addresses are accepted. [Soloist WebSocket](https://developer.spotify.com/personal/documentation/soloist/reference/websocket-api) events supply track, queue, volume, options and timing. The playlist Play button starts its Spotify context. Starting at a particular track uses the [Spotify playback endpoint](https://developer.spotify.com/personal/documentation/web-api/reference/start-a-users-playback) with the playlist URI and a track offset. Liked songs, recent history and custom orders send the ordered track URIs from the selection onward. Local playback targets Soloist by its unique Connect name.
- **Existing logins** need **Profile → Налаштування → Загальні → Оновити доступ** once to grant playback control, `user-follow-read` and `user-follow-modify`. Approve the new permissions in the browser. Soloist keeps its existing API key and playback session.

## Controls

| Input | Action |
| --- | --- |
| Ctrl+R | Reload all tracks in the current library playlist, Liked Songs or Recent from Spotify |
| Ctrl+K | Search Spotify as you type. Press Enter to search immediately or paste a Spotify URI or URL |
| Space / Left / Right | Play or pause / seek five seconds |
| Click a track row | Select the track |
| Play icon over the number / double-click / Enter | Play the selected row |
| Ctrl+Left / Ctrl+Right | Previous / next track |
| Ctrl+Up / Ctrl+Down | Raise / lower the volume |
| Ctrl+, | Open settings |
| Q / Escape | Toggle queue / dismiss overlay |
| Mouse 4 / Mouse 5 | Go back / forward |
| Two-finger horizontal swipe on the touchpad | Scroll a card row or library filters under the pointer. Elsewhere, go back or forward |
| Shift + mouse wheel over a card row | Scroll the row horizontally |
| Home / End / Page Up / Page Down | Navigate a long list |
| Right-click or … | Track actions, including playlist and library changes |
| Current track title / artist name | Open the album / open that artist |
| Current cover / microphone | Return to Now Playing / toggle full lyrics |
| Click a timed line | Seek to that line |
| Profile / devices | Public profile and settings / Spotify Connect device selection |

Right-click a song and choose **Перейти до радіо треку** to open its Spotify station. This requires the librespot connection. Press Play to start the displayed sequence. Opening a station leaves the current queue intact. Scrollbars slide in over the list during scrolling, brighten on hover or drag and hide when idle. Elapsed time and duration have fixed widths so the seek bar stays in place.

The library includes saved songs, recent plays and playlists. Changes to likes, creation and renaming of playlists, and adding or removing tracks are applied after Spotify confirms the write. Spotify may deny access to some playlists. Search combines tracks, artists, albums, playlists, podcasts, episodes and audiobooks. It requests up to ten results per type after a 300 ms pause in typing. Select a category to load more. Audiobooks open in Spotify. Recent searches stay in memory for the current session.

The Now Playing preview and the lyrics view share one lookup per track. The client first requests Spotify’s `color-lyrics` transcription using the track ID and album image ID. If this fails or no text is available, the optional [LRCLIB](https://lrclib.net/docs) fallback sends the title, primary artist, album and duration. It tries an exact lookup and then searches for a close recording match. Disable **Шукати тексти на LRCLIB** under **Налаштування → Загальні → Тексти пісень** to use librespot alone. Synced lyrics follow playback unless you disable **Стежити за поточним рядком**. Live preferences are stored in `$XDG_STATE_HOME/spotvoreny/settings.json` or `~/.local/state/spotvoreny/settings.json`.

Click the expand icon on the lyrics preview to follow the song in the right panel. Click the preview text or the microphone for the larger view. Lyrics use the Spotify palette or a color sampled from the track artwork. Scrolling pauses automatic following. Click **До поточного рядка** to return to the singer, or click a timed line to seek.

Open **Налаштування** with `Ctrl+,`. The **Загальні** tab groups connections, appearance and lyrics. **Клавіатура** lists the playback and navigation shortcuts.

**Налаштування → Візуалізатор** controls the player bar animation, brightness, colors and frame rate. **Спектр** draws bars with falling peak markers. **Дзеркало** reflects rounded bars around the center line. **Контур** traces the spectrum as a smooth curve, **Хвиля** shows the waveform and **Сяйво** shows just the bass glow. A silent animated preview stays above the controls as you scroll. It uses simulated levels, so you can adjust the effect without playing a song. Its pause button affects only the preview.

For **Спектр** and **Дзеркало**, use **Кількість стовпчиків** to choose 24–240 bars (default 75). Fewer bars group neighboring bands by peak level. Extra bars interpolate between bands for a smoother outline.

Set the limit from 15 to 240 FPS using the slider, preset buttons or single-frame steps. The default is 60 FPS. The display refresh rate and available rendering time limit the actual frame rate. Choose the cover palette, select a preset or enter a six-digit HEX code and click **Один колір**. Add up to seven more stops with **+ Додати**. Click a swatch to remove it or **Розвернути** to reverse the gradient.

The visualizer uses `pw-dump`, `pw-cat`, `stdbuf` (GNU coreutils) and `pw-link` to connect only to local Soloist playback ports. It compensates for [Soloist’s native PipeWire volume curve](https://github.com/crmne/spotifast/blob/main/src/soloist/audio.rs#L1579-L1580) on an in-memory copy. Changing the slider from 1% to 100% keeps the same visual scale while quiet passages in the music still fade naturally. The spectrum uses 75 bands with a linear amplitude scale inspired by [Spotifast’s analyser](https://github.com/crmne/spotifast/blob/main/src/vis.rs#L637-L678). Muting Soloist silences the display. When the PipeWire utilities or matching playback stream are unavailable, the player bar stays plain. **Вимк.** stops the visualizer and releases its audio links.

Strong bass hits light up the bottom edge in **Спектр** and **Контур**. In **Хвиля**, the glow follows the waveform. In **Дзеркало**, it spreads out from the center of the bars. In **Сяйво**, a soft pulse expands from the center of the player. All modes use the selected palette. The detector tracks low and upper bass separately so higher kicks can stand out over a sustained low note. The glow fades on sustained notes and follows the visualizer brightness setting.

The artist panel uses the [artist endpoint](https://developer.spotify.com/personal/documentation/web-api/reference/get-an-artist) and optional metadata from librespot. Biography and contributor roles depend on what the session returns. Lyrics stay in memory. The public Web API does not expose SongDNA or lyrics. The credits panel cannot provide SongDNA's sample and cover relationships.

## Development

```sh
cargo run --locked -- --demo
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --locked official_archive -- --ignored
cargo test --locked lookup_public_track -- --ignored
cargo test --locked page_timing -- --ignored --nocapture
cargo test --locked scroll_timing -- --ignored --nocapture
cargo build --locked
```

Demo mode opens a local Night Drive catalog and uses simulated playback without account or network access. Only the demo stores playlists in `$XDG_STATE_HOME/spotvoreny/demo-v1.json` or `~/.local/state/spotvoreny/demo-v1.json`.

GPUI tests exercise layout, transport commands, stale metadata and virtualization of 100,000 rows. The WebSocket and callback tests use local test servers. OAuth tests check the authorization URL, code exchange and token refresh with mock credentials. The opt-in scrolling benchmark measures GPUI update time without screen presentation. The opt-in lyrics test looks up a public track on LRCLIB. The opt-in archive test downloads the official Linux build to a temporary directory and runs its version check. These tests do not require a Spotify account or play audio.

The text input adapts the GPUI Apache-2.0 example. See [LICENSE-input](LICENSE-input). Inter subsets are distributed under the [SIL Open Font License](assets/OFL.txt). Spotify names and marks belong to their respective owners.

## Arch Linux releases

Install the prebuilt x86_64 package with `paru -S spotvoreny-bin` or download the
`.pkg.tar.zst` file from [GitHub Releases](https://github.com/xxanqw/spotvoreny/releases)
and run `sudo pacman -U ./spotvoreny-bin-<version>-1-x86_64.pkg.tar.zst` with its exact filename.
Launch `spotvoreny` from the menu or terminal. The package includes the client, desktop entry,
icons and third-party license notices. Soloist is downloaded separately on first use.

For maintainers, update the version in Cargo.toml and Cargo.lock, commit to main, then
push the matching stable `vMAJOR.MINOR.PATCH` tag. Woodpecker builds the locked release on
Arch Linux, creates a GitHub Release with the binary archive, Arch package and SHA256SUMS,
then publishes the PKGBUILD and .SRCINFO for `spotvoreny-bin` to AUR. A retry reuses
the published archive. Older versions cannot overwrite a newer AUR package.

The repository secrets `github_release_token` (GitHub Contents read/write) and
`aur_ssh_key` (an SSH key registered with AUR) are restricted to tag events.
Only push release tags from reviewed commits. Validate the workflow with
`woodpecker-cli lint --strict .woodpecker.yml`.
