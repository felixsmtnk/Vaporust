# Third-party code

Vaporust is licensed under GPL-3.0-or-later (see [LICENSE](LICENSE)). Parts of it follow or adapt code
from other open-source projects. Their notices are kept here.

## Aurelia

The modified copy in [vendor/aurelia](vendor/aurelia) keeps its own license (GPL-3.0-or-later) and the
list of changes ([VAPORUST_CHANGES.md](vendor/aurelia/VAPORUST_CHANGES.md)).

## SteamInRust

https://github.com/madonchik123/SteamInRust (followed up to version 0.24.1)

Copied with small changes (each folder keeps the MIT license text below as `LICENSE`):
- [vendor/steamclient](vendor/steamclient) - the steamclient DLL for games started without Steam
  (`crates/steamclient`; environment variables renamed to `VAPORUST_*`, the in-game overlay left out).
- [vendor/video](vendor/video) - the trailer player (`crates/video` without the macOS decoder and the widget).
- [vendor/plugins](vendor/plugins) - the plugin host and the example plugins (`crates/plugins`; its
  `model` crate replaced by a small local module, the trade-helper example left out).
- [vendor/sirvdf](vendor/sirvdf) - the KeyValues parser (`crates/vdf`).

Adapted in: `src/market.rs` (requests of Steam's new market page), `src/storeextra.rs` (search suggestions, gift region check, IsThereAnyDeal price history,
bundles and packages, curators), `src/economy.rs` (market buying, buy orders, gems, booster packs,
pending gifts, new trade offers), `src/support.rs` (Steam Support requests), `src/steamdll.rs` (the app
side of the steamclient pipe), `src/friendinvite.rs` (Quick Invite links, people search),
`src/joingame.rs` (join game, A2S server info), `src/dynfilter.rs` (Steam dynamic collection filters),
`src/editmenu.rs`, `src/taskbar.rs`, `src/bigpicture.rs`, `src/install.rs`, `src/demo.rs`, themes in
`src/theme.rs`, chat commands in `src/chatfmt.rs`.

```
MIT License

Copyright (c) 2026 SteamInRust contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
