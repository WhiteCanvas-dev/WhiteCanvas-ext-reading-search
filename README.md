**English** | [日本語](README.ja.md)

# Search by Reading (Kana / Romaji)

Lets you search names, folder names and tags by their Japanese reading, in hiragana, katakana or romaji. Typing `ねこ` or `neko` finds "猫の一日".

## What it does

- Adds the reading of names (without the extension), folder names inside the source and tag names that contain kanji or kana to full-text search
- Each reading is added in four forms (example: "猫の一日")

  | Form | Example |
  |------|---------|
  | Hiragana | ねこのいちにち |
  | Katakana | ネコノイチニチ |
  | Hepburn | nekonoichinichi (shi, chi, tsu, fu, ji) |
  | Kunrei | nekonoitiniti (si, ti, tu, hu, zi) |

- A long vowel mark "ー" matches both the doubled form (`raamen`) and the short form (`ramen`)
- Readings are updated when items are imported, renamed or moved, when tags are added or removed, and when a tag or a folder is renamed

## How to use

1. After installing, open Settings → Extensions → "Search by Reading (Kana / Romaji)".
2. Press "Download dictionary" in the "Reading dictionary" field. The dictionary (about 10 MB, about 47 MB extracted) is downloaded and readings are made for all items.
3. When it finishes, type a reading in the search box.

Press "Make readings again" to rebuild all readings.

Media imported while the extension is off get no readings. "Make missing readings only" makes readings only for media that have none (media with readings are skipped, so it finishes sooner than rebuilding all).

Removing the extension removes its readings. When you install it again, it notices at startup that the readings are gone and rebuilds them all.

## Good to know

- This extension contains an executable (`plugin.exe`) that runs in a separate process. Windows only.
- The dictionary is not bundled. It is downloaded from the [lindera releases](https://github.com/lindera/lindera/releases/tag/v7.4.2) on GitHub when you press the button, and checked with SHA-256 before use. It is kept in `ext-data/reading-search/` in your profile and is not removed when you uninstall the extension.
- Readings come from a dictionary, so names of people and new words may get a different reading.
- Mixing Hepburn and Kunrei in one word (such as `shitu`) does not match. "を" is `o` in Hepburn and `wo` in Kunrei.
- Making all readings takes a few minutes for 280,000 items. You can keep using the app meanwhile.
- The library database grows by the size of the readings (more with many Japanese names and folders). Uninstalling the extension removes the readings.
- Your files are never changed.

## License

This extension is under the MIT License (`LICENSE`). Notices for the crates in the executable are in `THIRD-PARTY-NOTICES.txt`.

The downloaded dictionary is IPADIC ([lindera-ipadic](https://github.com/lindera/lindera)), copyrighted by Nara Institute of Science and Technology and ICOT. Its full license is in `NOTICE.txt` in the downloaded dictionary folder. The dictionary is provided as is, with NO WARRANTY.

## Source

Entry points are `manifest.json`, `plugins/main.js` and `native/src/main.rs`. Readings are made in `native/src/reading.rs`, and kana/romaji conversion is in `native/src/kana.rs`.
