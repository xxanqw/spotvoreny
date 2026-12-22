# Spotvoreny

An unofficial Ukrainian-language Spotify client for Linux, written in Rust and GPUI 0.2.2. Soloist owns audio playback. The account connection uses your own Spotify Web API application. Optional metadata comes from librespot. Live mode is the default.

## Arch Linux / KDE

Use a current stable Rust toolchain, a working Vulkan driver and a running audio session. On a Plasma desktop with Rust and drivers installed, the usual build dependencies are

```sh
sudo pacman -S --needed base-devel pkgconf fontconfig libxcb libxkbcommon libxkbcommon-x11 wayland vulkan-icd-loader xdg-utils
cargo run --locked
```

For a standalone executable, run `cargo build --release --locked`. The app embeds Inter, icons and demo artwork. Spotify Soloist is downloaded separately from Spotify.

## First run

1. Create a Web API application in the [Spotify Developer Dashboard](https://developer.spotify.com/dashboard). Under **Redirect URIs**, register `http://127.0.0.1:8888/callback` and save. If that port is in use, choose another port in both places. The app accepts HTTP loopback callbacks on an explicit IP and port, including IPv6. Spotify rejects `localhost`.
2. Click **Увійти в Spotify** in Spotvoreny. Enter that application's **Client ID**, **Client Secret** and the exact **Redirect URI**. The **Копіювати** button copies the URI. You can optionally prefill the ID with `SPOTVORENY_CLIENT_ID`. There is no built-in Spotify Desktop ID or fallback account.
3. Click **Увійти через Spotify**. Approve access in the browser and return to Spotvoreny. The app listens only on the configured loopback address while you sign in. Escape cancels the attempt.
4. Open **Налаштувати Soloist** or the devices button at bottom right. Generate your own [Soloist API key](https://developer.spotify.com/dashboard/soloist) with a Premium account. Copy it, click **Вставити ключ із буфера**, then clear it from your clipboard history. The app reads the clipboard only for this action and sends the key to the local Soloist setup command over stdin. Never put a key in source code or a bug report.
5. When Soloist starts, open Spotify on the same local network and choose **Spotvoreny** in Spotify Connect. Use the same account for both connections. Spotify Connect restores pairing from the Soloist data directory on subsequent launches. Signing out of the media library clears its OAuth login independently of Soloist pairing.

### How sign-in works

Spotvoreny uses the [Authorization Code flow](https://developer.spotify.com/personal/documentation/web-api/concepts/authorization-code-flow) for a personally configured app. The local client sends your app credentials to Spotify's token endpoint with HTTP Basic authentication for both code exchange and refresh. The browser receives the public Client ID and a random state value. A successful `GET /v1/me` identifies the signed-in user. Spotify controls access. Spotvoreny does not check the subscription tier.

Keep the Client Secret private. Each person should configure their own app. Never bundle a shared secret in a distributed binary. For a general-purpose public desktop client Spotify recommends [PKCE](https://developer.spotify.com/personal/documentation/web-api/concepts/authorization-code-pkce-flow). Here, the secret and refresh token are saved together through the system Secret Service only after successful sign-in. If the keyring is unavailable, the session is memory-only. Sign out via the profile menu to remove saved credentials and switch applications. Old login entries from the previous client are ignored.

The library does not wait for librespot. Artist details and lyrics can start a separate metadata process on demand. It receives only the public client ID and short-lived access token through a private pipe. Failure of this optional session leaves Web API login and Soloist independent.

## Playback and updates

- Managed Linux installs live in `$XDG_DATA_HOME/spotvoreny/soloist`, falling back to `~/.local/share/spotvoreny/soloist`. Keep this directory private. Soloist owns the saved key, device session and audio cache.
- Spotvoreny checks the [official archive](https://developer.spotify.com/personal/documentation/soloist/reference/downloads-and-updates) at startup and every six hours after setup, using HTTP validators. Downloads use HTTPS. The updater extracts only the executable into a temporary file, checks its version and atomically replaces the installed file. A previous build is retained for rollback. Automatic restarts wait until playback pauses. A manually requested key replacement or restart interrupts playback.
- The existing key survives updates. If you rotate it in the [dashboard](https://developer.spotify.com/dashboard/soloist), use the same clipboard action to save the replacement. See [Soloist authentication](https://developer.spotify.com/personal/documentation/soloist/concepts/authentication).
- An existing standalone Soloist process can be used via `SPOTVORENY_SOLOIST_ADDR=127.0.0.1:9090 cargo run --locked` with its local WebSocket enabled. This setting disables managed startup and installation controls. Without a managed install the app also looks for Soloist's standard WebSocket files, then checks port 9090. External processes are never upgraded or stopped.
- Only loopback addresses are accepted. [Soloist WebSocket](https://developer.spotify.com/personal/documentation/soloist/reference/websocket-api) events supply track, queue, volume, options and timing. Selecting a playlist's play button starts its Spotify context. Clicking a single track sends its URI. Custom local sort order does not replace the Connect queue.

## Controls

| Input | Action |
| --- | --- |
| Ctrl+K | Search loaded tracks locally. Press Enter to search Spotify or open a Spotify track URI or URL |
| Space / Left / Right | Play or pause / seek five seconds |
| Q / Escape | Toggle queue / dismiss overlay |
| Home / End / Page Up / Page Down | Navigate a long list |
| Right-click or … | Track actions, including playlist and library changes |
| Current track / microphone | Artist details / lyrics |
| Click a timed line | Seek to that line |
| Profile / devices | Account and density settings / Soloist setup |

The library includes saved songs, recent plays and playlists. Changes to likes, creation and renaming of playlists, and adding or removing tracks are applied after Spotify confirms the write. Spotify may deny access to some playlists. The first page of online search shows up to ten tracks.

The artist panel uses the [artist endpoint](https://developer.spotify.com/personal/documentation/web-api/reference/get-an-artist) and optional metadata from librespot. Biography, contributor roles and line-synced or plain lyrics depend on what the session returns. Lyrics stay in memory. The public Web API does not expose SongDNA or lyrics. The credits panel cannot provide SongDNA's sample and cover relationships.

## Development

```sh
cargo run --locked -- --demo
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --locked official_archive -- --ignored
cargo build --locked
```

Demo mode opens a local Night Drive catalog and uses simulated playback without account or network access. Only the demo stores playlists in `$XDG_STATE_HOME/spotvoreny/demo-v1.json` or `~/.local/state/spotvoreny/demo-v1.json`.

GPUI tests exercise layout, transport commands, stale metadata and virtualization of 100,000 rows. The WebSocket and callback tests use local test servers. OAuth tests check the authorization URL, code exchange and token refresh with mock credentials. The opt-in archive test downloads the official Linux build to a temporary directory and runs its version check. These tests do not require a Spotify account or play audio.

The text input adapts the GPUI Apache-2.0 example. See [LICENSE-input](LICENSE-input). Inter subsets are distributed under the [SIL Open Font License](assets/OFL.txt). Spotify names and marks belong to their respective owners.
