<p align="center"><img src="assets/logo.png" width="110" alt="Vaporust"></p>

<h1 align="center">Vaporust</h1>

<p align="center">
  A light Steam client for weak Windows PCs, written in Rust. No built-in browser.<br>
  Library, store, community, friends and chat in one window. Games still run through the real Steam.
</p>

<p align="center">
  <a href="../../releases/tag/v0.13.1-alpha"><b>Download for Windows</b></a> ·
  <a href="#features">Features</a> ·
  <a href="#password-and-security">Security</a> ·
  <a href="#faq">FAQ</a> ·
  <a href="CHANGELOG.md">What's new</a> ·
  <a href="ROADMAP.md">Roadmap</a> ·
  <a href="README.ru.md">Русский</a> ·
  <a href="README.es.md">Español</a>
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg" alt="GPL-3.0-or-later"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%2B-0078d6.svg" alt="Windows 10+">
  <img src="https://img.shields.io/badge/built%20with-Rust-orange.svg" alt="Rust">
  <img src="https://img.shields.io/badge/status-alpha-red.svg" alt="alpha">
</p>

<p align="center"><img src="assets/screenshots/en/library.jpg" width="860" alt="Library"></p>

<table>
  <tr>
    <td width="50%"><img src="assets/screenshots/en/game.jpg" alt="Game page"></td>
    <td width="50%"><img src="assets/screenshots/en/store.jpg" alt="Store"></td>
  </tr>
  <tr>
    <td align="center">Game page</td>
    <td align="center">Store</td>
  </tr>
  <tr>
    <td><img src="assets/screenshots/en/downloads.jpg" alt="Downloads"></td>
    <td><img src="assets/screenshots/en/market.jpg" alt="Community Market"></td>
  </tr>
  <tr>
    <td align="center">Downloads</td>
    <td align="center">Community Market</td>
  </tr>
</table>

> [!WARNING]
> **An unofficial project**, not affiliated with Valve or Steam. Vaporust changes Steam files and talks to the
> Steam network without the official client. It is an alpha, provided "as is", without any warranty. Use it at
> your own risk: see the [Disclaimer](#disclaimer).

## Why

The official client draws its interface in an embedded browser. That browser alone takes hundreds of megabytes, and
an old laptop slows down before the game even starts. Vaporust draws the same familiar pages itself and starts
Steam unnoticed, only for the time you play.

|   | Regular Steam | **Vaporust** |
|---|---|---|
| Interface | embedded browser | its own, no browser |
| Memory when idle | hundreds of MB | **about 30 MB** on an old laptop with Intel graphics ([more below](#faq)) |
| While you play | the client and its browser | Steam in the background, its browser frozen and moved out of RAM |
| Installing and updating games | through the client | **without starting Steam** |
| Launching games | Steam | through a hidden Steam, DRM-free games also without it |
| Source code | closed | open, GPL-3.0 |

## Features

**Library and games**
- Own, installed and family-shared games as covers or a table, with shelves, collections, genres and filters.
- "PLAY" starts Steam hidden and closes it after the game. Achievements, playtime and cloud saves work as usual.
- Properties as in Steam: launch options, language, betas, version rollback and pinning, file check, moving, DLC,
  cloud, Workshop. Plus non-Steam games, desktop shortcuts, scripts before and after a launch.

**Downloads**
- A queue with pause, a speed limit, a schedule, a choice of region, and resuming after a lost connection.

**Store and community**
- Home page, search, charts, discounts, wishlist, cart, reviews, curators. Trailers play on the game page.
- News with comments, discussions, guides, Workshop, screenshots, profiles, groups, badges, Points Shop, Steam Family.
- Inventory and Community Market with price charts. Selling and trading are experimental and off by default.

**Friends and chat**
- Statuses, games, requests and nicknames. Chat with tabs, history, search, emoticons, animated stickers, pictures and
  reactions, group chats. Its own light notifications.

**For weak PCs**
- Light mode, no animations or covers if you want, giving memory back to Windows in the tray and while you play.

**Your own look**
- Color themes, 75-200% scale, custom covers, Big Picture for a gamepad, plugins in the Rhai language.
- **English, Russian, Ukrainian and Spanish.** Another language is one file: [`lang/template.tsv`](lang/template.tsv).

## Installation

1. You need **Windows 10 or 11** and **Steam**, where you have logged in at least once with "Remember password".
2. Download `Vaporust-0.13.1-alpha-windows-x64.zip` from the [release page](../../releases/tag/v0.13.1-alpha)
   (`windows-x86` for 32-bit Windows).
3. Unpack it into any folder and run `vaporust.exe`.
4. Log in with a QR code from the Steam app or with a password. Or press "Without login": installed games are shown and
   launch through Steam as usual.

Vaporust offers its new versions itself, at the top of the window.

## Password and security

- **The password is not stored** and goes only to Steam. With a QR code or "Without login" you do not enter it at all.
- **The saved login** (a session key) is encrypted before it is written to the disk; the key is in the Windows
  Credential Manager. If Windows cannot keep the key, the login is not saved.
- **No telemetry.** Vaporust talks to Steam and to GitHub (update check, can be turned off). Other sites are
  contacted only by the features that need them, and your login is never sent there: pictures from other sites in the
  chat (after "Show"), IsThereAnyDeal prices (with your own key), exchange rates for the gift check, game servers,
  and sites you allow a plugin.
- **Archives** are built by GitHub Actions from this code, with a `.sha256` checksum and a provenance attestation.
  How to check them and how to report a vulnerability: [SECURITY.md](SECURITY.md).
- **To remove it:** "Settings -> About -> Remove Vaporust changes in Steam", then delete the folder.

## How ready it is

This is an **alpha**. The main things are checked by hand on two Windows 10 PCs, one of them an old laptop, and over 400
automated tests run on every build ([TESTING.md](TESTING.md)).

- **Little tested:** buying, selling and trading, version rollback, sending saves to the cloud, public actions in the
  community. Most of it is off until you turn on "Settings -> Experimental".
- **Not there:** private betas with a password, voice chat, Steam Input setup, Remote Play, broadcasts. These stay
  in Steam itself; the plans are in the [roadmap](ROADMAP.md).
- **Found a bug?** "Settings -> About -> Copy diagnostics" and open an [issue](../../issues). There is no login or key in it.

## FAQ

<details>
<summary><b>Is the official Steam needed?</b></summary>

For most games, yes. Vaporust deliberately launches games through the real Steam, so achievements, cloud saves, copy
protection and playtime work. Games without protection can be started directly ("Launch without Steam" in the
properties), then without achievements and cloud saves.
</details>

<details>
<summary><b>How much memory does it really use?</b></summary>

By the "Memory" column of the Task Manager:

- ThinkPad E330 with Intel graphics: about 30 MB with the window open, about 5 MB in the tray.
- A new PC with an NVIDIA RTX 50 card: 110-150 MB, of which about 90 MB is taken by the graphics driver even for an
  empty window.

While you play, Steam runs too. Vaporust suspends its browser (steamwebhelper) and Windows moves it to the page file: it shows
0 MB and comes back when the game closes. The other Steam processes take about 10-20 MB. These are the author's
measurements; other counters give other numbers.
</details>

<details>
<summary><b>Can my account get banned?</b></summary>

Any third-party program that works with Steam carries such a risk, and Vaporust is unofficial. Games are launched by
the real Steam, and Vaporust does not inject anything into them. One exception is off by default: with the experimental
"own steamclient" a game started without Steam loads our library in place of Steam's, never for games with an anti-cheat.
The decision is yours.
</details>

<details>
<summary><b>Does freezing Steam's browser break anything?</b></summary>

While it is frozen, the Steam overlay (Shift+Tab), gamepad setup through Steam Input and purchase windows inside games
may not open. If a game needs them, turn off "Settings -> Launching games -> Freeze steamwebhelper". Achievements and
cloud saves do not depend on it.
</details>

<details>
<summary><b>How is it different from Steam's Small Mode or Playnite?</b></summary>

They change how the game list looks, while Steam with its browser keeps running. Vaporust installs and updates games
by itself, has its own store, friends and chat, and starts Steam only while you play. Playnite is better if you want
games from many stores in one list.
</details>

<details>
<summary><b>32-bit Windows, Windows 7, Linux, macOS?</b></summary>

32-bit Windows 10 has its own archive, but Steam itself stopped supporting it on January 1, 2026, so launching through
Steam there depends on an old client. Windows 7 is not supported yet. Linux and macOS are not planned; on Linux
look at [Aurelia](https://github.com/Drackrath/Aurelia).
</details>

## How it works

- **Interface:** [egui](https://github.com/emilk/egui), drawn by the graphics card.
- **Our own libraries** in [`crates/`](crates): `steam` (login, downloads, friends, chat, cloud, the website), `video`
  (trailers through Windows itself), `plugins`, `steamclient` (experimental).
- **Launching:** the real Steam starts hidden. 20 seconds after the game starts its browser is suspended; after the
  game it is resumed and Steam closes.
- **Updates, language, betas:** Vaporust downloads the files and writes the new versions where Steam expects them, so Steam
  considers the game up to date.
- **The code** is written with AI assistance (Claude by Anthropic), to the author's design and with checks by hand and
  by tests.

## Building from source

You need [Rust](https://rustup.rs/) (the version is picked by `rust-toolchain.toml`) and the Microsoft C++ Build Tools.

```bash
git clone https://github.com/felixsmtnk/Vaporust.git
cd Vaporust
cargo build --release
```

The program appears in `target\release\vaporust.exe`. How the 32-bit version and the archives are built:
[`build.yml`](.github/workflows/build.yml).

## Thanks

Vaporust is an independent project with its own code. It would not exist without the people who opened the way:

- **[Aurelia](https://github.com/Drackrath/Aurelia)** by Drackrath - the inspiration and the starting point of our Steam
  library.
- **[SteamInRust](https://github.com/madonchik123/SteamInRust)** by madonchik123 and contributors - many ideas, the
  trailer player, plugins and the steamclient DLL among them.
- **[steam-vent](https://codeberg.org/steam-vent/steam-vent)** and [steam-cdn](https://github.com/OccamyLab/steam-cdn) - the
  Steam protocol and game downloads; Vaporust uses them through Aurelia's versions.
- [SteamFlow](https://github.com/weter11/SteamFlow), [OpenSteamClient](https://github.com/OpenSteamClient/OpenSteamClient),
  [SteamKit2](https://github.com/SteamRE/SteamKit), [SteamDatabase](https://github.com/SteamDatabase/Protobufs),
  [node-steam-user](https://github.com/DoctorMcKay/node-steam-user) and
  [node-steamcommunity](https://github.com/DoctorMcKay/node-steamcommunity) - knowledge of how Steam works.
- [Steam Shadow Launcher](https://github.com/Shightrox/steam-shadow-launcher) and
  [TcNo Account Switcher](https://github.com/TCNOco/TcNo-Acc-Switcher) - switching Steam accounts.

License notices of the code we built upon are in [THIRD_PARTY.md](THIRD_PARTY.md); all libraries are listed in
[`Cargo.toml`](Cargo.toml).

## Disclaimer

- Vaporust is **not affiliated with Valve Corporation or Steam** and is not endorsed, sponsored or supported by them.
  "Steam", "Valve", the logos and game names belong to their owners.
- The program **changes Steam files** and talks to the Steam network without the official client. This may damage the
  Steam or game installation, and Valve may restrict an account for using unofficial programs.
- It is provided **"as is", without any warranty**. The authors are **not liable** for lost data, damaged
  installations, account restrictions or other consequences.

## License

[GPL-3.0-or-later](LICENSE).
