<p align="center">
  <img src="assets/icon.svg" width="128" alt="">
</p>

<h1 align="center">Rusted Ring Map</h1>

<p align="center">
  <sub>an offline elden ring map that reads your save and marks what you already found</sub>
</p>

<p align="center">
  <a href="https://github.com/z3nghoul/rusted-ring-map/releases"><img alt="release" src="https://img.shields.io/github/v/release/z3nghoul/rusted-ring-map?style=for-the-badge&labelColor=1e1e2e&color=cba6f7&label=release"></a>
  <img alt="windows 10 and 11" src="https://img.shields.io/badge/windows-10_·_11-89b4fa?style=for-the-badge&labelColor=1e1e2e">
  <img alt="macOS on Apple silicon" src="https://img.shields.io/badge/macos-apple_silicon-f5c2e7?style=for-the-badge&labelColor=1e1e2e">
  <img alt="works offline" src="https://img.shields.io/badge/works-offline-a6e3a1?style=for-the-badge&labelColor=1e1e2e">
  <a href="LICENSE"><img alt="PolyForm Noncommercial" src="https://img.shields.io/badge/license-noncommercial-fab387?style=for-the-badge&labelColor=1e1e2e"></a>
</p>

<p align="center">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-1e1e2e?style=flat-square&logo=rust&logoColor=fab387">
  <img alt="gpui" src="https://img.shields.io/badge/gpui-1e1e2e?style=flat-square&logo=zedindustries&logoColor=89b4fa">
  <img alt="SQLite" src="https://img.shields.io/badge/SQLite-1e1e2e?style=flat-square&logo=sqlite&logoColor=74c7ec">
  <img alt="Shadow of the Erdtree" src="https://img.shields.io/badge/dlc-shadow_of_the_erdtree-1e1e2e?style=flat-square&labelColor=1e1e2e">
  <img alt="14 languages" src="https://img.shields.io/badge/ui-14_languages-1e1e2e?style=flat-square&labelColor=1e1e2e">
</p>

---

link your character once and keep playing. every time the game saves, the map checks off the bosses, graces, items and
quest steps you are done with. the map is built on your pc from your own copy of the game.

<p align="center">
  <img src="assets/screenshots/map.webp" alt="the map of Limgrave with found and missing markers" width="100%">
</p>

<table>
  <tr>
    <td width="50%"><img src="assets/screenshots/quest.webp" alt="a quest with its steps"></td>
    <td width="50%"><img src="assets/screenshots/merchant.webp" alt="a merchant with prices and what is already bought"></td>
  </tr>
  <tr>
    <td align="center"><sub>quests, step by step</sub></td>
    <td align="center"><sub>merchants: prices, stock, what you bought</sub></td>
  </tr>
</table>

## ✦ console players

download the map data from [here](https://github.com/z3nghoul/rusted-ring-map-data) and import it on the first launch. you
still need a windows pc or a mac for the app, and you tick things off by hand.

## ✦ mac players

download the map data from [here](https://github.com/z3nghoul/rusted-ring-map-data) and import it on the first launch. you
need a mac with an apple processor (m1 or newer) and macos 12 or newer. tick things off by hand, or press **Choose a
character** and pick a copy of your pc save.

the app has no paid apple signature, so the first time macos will refuse to open it. press **Done**, open **System Settings**,
**Privacy & Security**, scroll down and press **Open Anyway**.

## ✦ features

- **Marks itself.** reads regular `.sl2` saves and seamless co-op `.co2`, and notices ng+. the game does not record everything, so you tick some puzzles and pickups yourself.
- **Base game and DLC.** 18,186 markers. about 7,300 of them are one-time finds, places and people, the rest are plants and materials that respawn. those are hidden until you turn them on.
- **39 quests, step by step.** the next step, where it is and what will lock you out of it.
- **Missables.** if something can disappear, its card says when.
- **Search.** type an item and see where it lies, who sells it or which enemy drops it.
- **Merchants** with stock, prices and what you already bought.
- **Puzzles, gestures** and the legendary items for the achievements.
- **You are here.** your character is on the map, also underground and in the dlc.
- **No spoilers.** regions you have not reached and land without its map fragment stay hidden. one switch shows everything.
- **Your own markers,** notes, favourites and a profile per character.
- **14 languages.** names of items, bosses and places are taken from the game.

## ✦ quick start

you need 64-bit windows 10 or 11, elden ring on the same pc and about 1.2 gb of free space. no game on it, or a mac? see
[console players](#-console-players) and [mac players](#-mac-players).

1. grab the windows zip from [releases](https://github.com/z3nghoul/rusted-ring-map/releases) and unpack it
2. run `rusted-ring-map.exe`. it finds the game through steam and prepares the map, usually in under a minute. if it can't find the game, show it `eldenring.exe`
3. press **Choose a character** at the top

the build is not signed, so windows may say it protected your pc. press **More info**, then **Run anyway**, or [build it yourself](#-build).

every release has its sha-256 next to the zip. to check that github built it from this code:

```sh
gh attestation verify rusted-ring-map-0.2.1-windows.zip --repo z3nghoul/rusted-ring-map
```

<details>
<summary>Can I get banned? Why is the map empty? Where are my files?</summary>

**Can I get banned?** the app reads files on disk and that's it. it does not attach to the game or change its files or your saves. i play with it open and the anti-cheat on, and marking from the save works fine. however, i haven't tested how the anti-cheat reacts if the app reads the game files while the game is running, so close the game before you prepare the map.

**Does it go online?** only if you say yes when it asks about new versions, or turn that on in settings. then at startup it asks github for the latest version number, and that's all. nothing about you or your saves is sent, and it never downloads or installs anything by itself.

**Why is the map dark at first?** like in the game, land stays covered until you pick up its map fragment, and only the fragments are marked. everything counts as a spoiler until you link a character. **Show everything without a save** opens it all.

**Where are my files?** in `%LOCALAPPDATA%\rusted-ring-map`, on a mac in `~/Library/Application Support/rusted-ring-map`: marks, settings, backups and the prepared map (about 575 mb). to uninstall, delete that folder and the program.

**Something is marked wrong.** [open an issue](https://github.com/z3nghoul/rusted-ring-map/issues) with the item and the region. don't attach your save, it has your steam id in it.

</details>

## ✦ why not just a website

i don't think anyone should have to pay for a map like this. it should be made by fans for fans, not to earn money on it.

the other reason is performance. an online map in a browser took up to 9% of my cpu and up to 1.5 gb of ram while i was
just looking at it. elden ring is already heavy on the cpu and not well optimized, so on a weak pc that matters a lot.

this map takes up to 10x less ram than an online one in a browser, and almost no cpu while you just look at it (0.1%
against 3-8%).

| | Rusted Ring Map | MapGenie | Fextralife |
|---|---|---|---|
| marking what you found | by itself, from the save | by hand | by hand |
| works offline | yes | no | no |
| ads | no | yes, unless you pay | yes |
| memory with the map open | 114 mb | 1136 mb | 837 mb |
| cpu while you just look at it | 0.1% | 2.9% | 7.5% |
| on your phone | no | yes | yes |

<sub>december 2026, windows task manager, all markers of the base game shown, one minute without touching the map. the websites
are measured together with the browser: a clean profile with no extensions and no ad blocker, which takes 178 mb with an empty
tab.</sub>

## ✦ translations

i checked english and russian myself. the other 12 languages were translated with ai. the names come from the game, but
quest hints and buttons may sound off. if you are a native speaker, please fix them, you don't have to build
anything for that: [how to fix a translation](CONTRIBUTING.md#translations).

<details>
<summary>Languages</summary>

English · Русский · Deutsch · Español (España) · Español (LatAm) · Français · Italiano · 日本語 · 한국어 · Polski · Português (Brasil) · ไทย · 简体中文 · 繁體中文

</details>

## ✦ project structure

```text
.
├── crates/
│   ├── app/                 # the window: map, panels, search (gpui)
│   ├── core/                # markers, rules, quests, profiles, the SQLite base
│   ├── extract/             # reads the game archives, prepares the map
│   └── save/                # reads saves, never writes them
├── locales/                 # one file per language
├── reference/               # quests, puzzles, categories
├── assets/                  # the icon and screenshots
└── portable/                # builds the release zips
```

## ✦ build

you need [rust](https://rustup.rs) with the msvc toolchain and
[visual studio build tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with the "desktop development with c++"
workload. the first build takes several minutes.

```sh
git clone https://github.com/z3nghoul/rusted-ring-map
cd rusted-ring-map
cargo run --release -p rusted-ring-map
```

on a mac you need rust and the xcode command line tools. there the app only imports a ready map, it can't build one.

`portable/pack.ps1` makes the windows zip and `portable/pack-mac.sh` the mac one, they also need python 3. releases are built by github from the tagged commit.

## ✦ ai disclosure

ai was used to write code and tests, to check stability, and to place the markers, which come from the game files. it
also made the 12 translations mentioned above.

i made the decisions about the project, the ui and the design, reviewed the code, tested the app and hunted the bugs by
hand.

## ✦ support

this project is free and always will be. if it saved you some time, you can buy me a coffee. any card works, cards from
outside ukraine pay a 2% fee.

<a href="https://send.monobank.ua/jar/tQvyorZ4U"><img alt="buy me a coffee" src="https://img.shields.io/badge/buy_me_a_coffee-click_me_:3-cba6f7?style=for-the-badge&labelColor=1e1e2e&logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCIgZmlsbD0iI2Y1YzJlNyI%2BPGVsbGlwc2UgY3g9IjQuNiIgY3k9IjEwLjQiIHJ4PSIyLjMiIHJ5PSIzIi8%2BPGVsbGlwc2UgY3g9IjkuMyIgY3k9IjUuNCIgcng9IjIuNCIgcnk9IjMuMyIvPjxlbGxpcHNlIGN4PSIxNC43IiBjeT0iNS40IiByeD0iMi40IiByeT0iMy4zIi8%2BPGVsbGlwc2UgY3g9IjE5LjQiIGN5PSIxMC40IiByeD0iMi4zIiByeT0iMyIvPjxwYXRoIGQ9Ik0xMiAxMWMtMy42IDAtNyA0LTcgNy4yQzUgMjAuNDAwIDYuNTAwIDIxLjUwMCA4LjQwMCAyMS41MDBjMS40MDAgMCAyLjMwMC0uNyAzLjYwMC0uN3MyLjIwMC43IDMuNjAwLjdjMS45MDAgMCAzLjQwMC0xLjEwMCAzLjQwMC0zLjMwMEMxOSAxNSAxNS42MDAgMTEgMTIgMTF6Ii8%2BPC9zdmc%2B"></a>

## ✦ license

[polyform noncommercial 1.0.0](LICENSE): you can use, change and share the code, but not sell it.

the gear in the icon is a modified [rust logo](https://rustfoundation.org/policy/rust-trademark-policy/) by the rust
foundation, used under cc by. i removed the letter and added the rings.

## ✦ rights and takedowns

this is an unofficial fan project, not affiliated with or endorsed by fromsoftware, bandai namco or the rust foundation.
elden ring, its names, art and everything else from the game belong to their owners, and i don't claim any of it.

by default marker positions, names and pictures are read from your own copy of the game, on your pc. there are no game
files in this repository or in the app's zip, only screenshots of the app in this readme. the app is free: no ads, no subscriptions, nothing
to unlock, and donations give nothing extra.

if you own the rights and something here bothers you, [open an issue](https://github.com/z3nghoul/rusted-ring-map/issues)
with the work it is about, a link to the exact place and a way to reach you. i will remove what has to be removed.
