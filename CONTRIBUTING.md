# Contributing

## Translations

Every language is one file: [`locales/`](locales)`<code>.json`. You do not need to build anything to fix it.

1. Copy the file, for example `de.json`, to `%LOCALAPPDATA%\rusted-ring-map\locales\`. Create the folder if it is not there.
2. Edit it in any text editor that saves UTF-8. You can keep only the lines you want to change.
3. Restart the app. Your text replaces the built-in one.
4. Open a pull request with the change. If you do not use Git, paste the corrected lines into an [issue](../../issues).

- Change only the text on the right. The keys on the left stay as they are.
- Keep `{name}` and other words in curly braces. The app puts numbers and names there.
- `[[Moonlight Altar]]` is replaced with the official name in your language. Leave the English name inside, and move the whole thing where your grammar needs it.
- `@game` means that the text comes from the game. Do not change it.
- Buttons and filters sit in a narrow panel, so keep them short.

Please do not paste text from the game files or from a wiki.

## Wrong or missing markers

Open an issue with the item, the region and what you expected. A screenshot of the spot on the in-game map helps. Do not attach saves or game files.

## Code

Before you open a pull request:

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The app stays offline, except for the update check the user turns on (`crates/app/src/updates.rs`), and never writes to the game folder or to saves. Do not commit saves, game files, prepared maps or `markers.json`.

By sending a change you agree that it is published under the [project license](LICENSE), and that the author may relicense it together with the project.
