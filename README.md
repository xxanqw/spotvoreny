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

Browse your library, watch podcasts, explore mixes, make DJ requests, and follow synced lyrics. Soloist handles local playback. Spotvoreny requires librespot for Spotify metadata, profile search, lyrics, episode transcripts, chapters, video, Canvas, radio, DJ, and Jam.

In a Spotify Blend, hover over a participant’s avatar to see whether Spotify linked them to the song or to the artist. In regular playlists, **Added by** appears only when at least two people have added tracks. Use the column menu to enable **Plays** and select its heading to sort. A dash means the play count is unavailable.

## Install on Arch Linux

```sh
paru -S spotvoreny-bin
```

You can also download the x86_64 Arch package from [GitHub Releases](https://github.com/xxanqw/spotvoreny/releases/latest). For the audio visualizer, install `pipewire` and `pipewire-audio`. Spotvoreny uses GStreamer to decode video in process and draws it in the GPUI window.

## Connect Spotify

1. Create an app in the [Spotify Developer Dashboard](https://developer.spotify.com/dashboard) and register `http://127.0.0.1:8888/callback` as its redirect URI.
2. Launch Spotvoreny, enter your Client ID and Client Secret, then sign in through your browser. Keep your secret private.
3. For local playback, connect [Soloist](https://developer.spotify.com/dashboard/soloist) with a Premium account and select **Spotvoreny** in Spotify Connect.
4. Connect librespot with the same Spotify account to finish setup. If you previously skipped this step, Spotvoreny will ask you to complete it on your next launch.

## Spotify Jam (experimental)

1. With [Spotify Premium](https://support.spotify.com/article/jam/), start playback on **Spotvoreny**. Open the **Connect** panel from the device icon next to the volume slider. Check the active device and choose **Start a Jam**.
2. On a phone using a different Spotify account, scan the QR code or open the copied invitation in the official Spotify app. Choose **Join**. Remote listening requires Premium on the guest account too.
3. Keep **Connect** open to see the participant list refresh every eight seconds. Ask the guest to add a track and check the queue. To close the session for everyone, select **End Jam** and confirm. Closing the panel leaves the Jam running.

Jam uses Spotify’s undocumented Social Connect service through your existing librespot sign-in. Spotify can restrict access or change the service. Spotvoreny checks the session after starting or ending it. If the result is uncertain, refresh **Connect** before trying again. Only the host sees the invitation and end controls. The QR code is generated locally. Treat the invitation as private.

## Playback and navigation

Tracks that Spotify marks as unavailable stay in their original positions with a **Track unavailable** label. In narrow lists, hover over the crossed circle to see the label. Spotvoreny skips these tracks when building a queue.

Search by display name and choose **Profiles** to see matching listeners. You can also paste a Spotify profile link or `spotify:user:` URI. Open a profile to browse its public playlists.

The **Music video** label in **Now Playing** and the expanded player indicates that Spotify lists a video for the current song.

Spotvoreny registers the MPRIS player `spotvoreny` on your session bus when the app opens. It stays registered through pauses and Soloist reconnects until you close the app. If you use Hyprland with `playerctl`, you can target this player directly in your key bindings.

```ini
bind = , XF86AudioPlay, exec, playerctl --player=spotvoreny play-pause
bind = , XF86AudioNext, exec, playerctl --player=spotvoreny next
bind = , XF86AudioPrev, exec, playerctl --player=spotvoreny previous
```

Wayland follows the compositor’s display scale, including fractional values such as 125%. On X11, restart Spotvoreny after changing `Xft.dpi`.

Enable **Settings → General → Interface → Three-column navigation** to keep the previous page on the left, the current page in the middle and a preview on the right. Select a card to preview it, then click it again or press Enter to open it.

## Podcasts

Open **Podcasts** in your library to find followed shows and **Saved Episodes**. On a show page, search episodes, change their order or filter by listening progress. Click an episode to read its description without interrupting playback. Use the play button to resume it, or open the menu to queue, save or share it. You may need to reconnect Spotify to grant access to listening progress on other devices.

When Spotify provides a timed **Transcript** or **Chapters**, select a sentence or chapter to jump to its start. The transcript follows playback until you scroll manually. The player also has 15-second skip buttons and a sleep timer. The video, transcript and MPRIS position follow the playback speed reported by Spotify Connect. Speed changes are unavailable in Spotvoreny.

With local playback and librespot connected, compatible Spotify episode video plays in **Now Playing**. Expand the video or switch to audio while keeping your place. GStreamer decodes the video inside Spotvoreny and GPUI draws it alongside the transcript. The player supports unencrypted H.264 streams. For an unsupported video, select **Watch video · Spotify** to open the episode in Spotify.

## Canvas and the visualizer

Canvas clips play in **Now Playing**. Spotvoreny decodes each visible clip once, keeps a bounded loop in memory, and releases it when you leave the panel or change tracks. The visualizer follows local Soloist audio. Its frame limit also controls how often it reads audio from PipeWire.

## Build from source

On Arch Linux with a working Vulkan driver and a current Rust toolchain, run

```sh
sudo pacman -S --needed base-devel cmake fontconfig libxcb libxkbcommon-x11 wayland vulkan-icd-loader xdg-utils wl-clipboard librsvg desktop-file-utils gst-plugins-base-libs gst-plugins-base gst-plugins-good gst-libav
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
