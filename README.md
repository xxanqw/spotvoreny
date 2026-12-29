<h1>
  <img src="assets/Spotvoreny.svg" align="left" width="72" alt="Spotvoreny logo">
  Spotvoreny<br>
  <sub><sup><sub><sup>(pronounced spoh-TVOH-reh-nihy, Ukrainian: «спотворений», meaning “distorted”)</sup></sub></sup></sub>
</h1>

> [!NOTE]
> This app is still in active development. Some features may not work as intended, while others may be outright broken. Expect bugs and rough edges until version `1.0.0`.  
>
> Most of the app was `vibe-coded`. I built it because other Spotify clients don't give me everything I need, including an interface that feels like Spotify itself.  
>
> Support for other operating systems is planned, but not anytime soon.

An unofficial Spotify desktop client for Linux, built with Rust and GPUI. Choose from 74 languages and regional variants during setup or in Settings. New translations are machine-assisted and may need corrections.

Browse your library, explore mixes, make DJ requests, and follow synced lyrics. Soloist handles playback. An optional librespot connection adds Spotify metadata, lyrics, radio, and DJ.

In a Spotify Blend, hover over a participant’s avatar to see whether Spotify linked them to the song or to the artist. In regular playlists, **Added by** appears only when at least two people have added tracks. Select the column heading to sort, or use the column menu to hide it.

## Install on Arch Linux

```sh
paru -S spotvoreny-bin
```

You can also download the x86_64 Arch package from [GitHub Releases](https://github.com/xxanqw/spotvoreny/releases/latest). For the audio visualizer, install `pipewire` and `pipewire-audio`. Canvas videos require `ffmpeg`.

## Connect Spotify

1. Create an app in the [Spotify Developer Dashboard](https://developer.spotify.com/dashboard) and register `http://127.0.0.1:8888/callback` as its redirect URI.
2. Launch Spotvoreny, enter your Client ID and Client Secret, then sign in through your browser. Keep your secret private.
3. For local playback, connect [Soloist](https://developer.spotify.com/dashboard/soloist) with a Premium account and select **Spotvoreny** in Spotify Connect.
4. To enable the extra features, connect librespot with the same account.

## Build from source

On Arch Linux with a working Vulkan driver and a current Rust toolchain, run

```sh
sudo pacman -S --needed base-devel cmake fontconfig libxcb libxkbcommon-x11 wayland vulkan-icd-loader xdg-utils wl-clipboard librsvg desktop-file-utils
cargo build --release --locked
./install-desktop.sh
```

Try the interface offline with `cargo run --locked -- --demo`. Run tests with `cargo test --locked`.

For additional scripts, install suitable system fonts such as `noto-fonts` and `noto-fonts-cjk`.

## License and credits

Spotvoreny is licensed under the [GNU GPL version 3 only](LICENSE) (GPL-3.0-only). The adapted GPUI text input retains its [Apache-2.0 notice](LICENSE-input). Inter is distributed under the [SIL Open Font License](assets/OFL.txt).

Date and number formats use [Unicode CLDR data](locales/LICENSE-UNICODE).

The project uses [Spotifast](https://github.com/crmne/spotifast) and [DJX](https://github.com/Shinsha1337/djx-spicetify) as protocol references.

Spotvoreny is independent of Spotify. Spotify and Soloist are not included in this repository.
