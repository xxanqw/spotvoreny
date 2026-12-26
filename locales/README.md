# Translating Spotvoreny

The available languages and regions follow [Spotify’s language list](https://newsroom.spotify.com/2023-05-15/spotify-new-languages-arabic-chinese-spanish/). The translations are maintained here. Many started as machine translations, so corrections are welcome.

Edit the JSON file for your language. Use the keys in `en.json` and keep each `{}` in the same order. For `listeners` and `followers`, keep the ending ` • {}` so saved artist cards can be displayed in another language.

`languages.json` maps each saved language code to its display names and Spotify request locale. When an entry specifies a `base`, its file only needs the strings that differ from that language. `formats.json` contains date patterns and number grouping from Unicode CLDR.

Run `cargo test --locked` to check the catalogs and language picker. Use `cargo run --locked -- --demo` to check your translation offline.
