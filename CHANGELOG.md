# Vaporust changelog

**English** · [Русский](CHANGELOG.ru.md)

What went into each released version, newest first. Plans for the future are in
[ROADMAP.md](ROADMAP.md), archives and full release notes are on the [Releases](../../releases) page.

## ✅ 0.14.1-alpha: store calendar and charts, group events, Steam Family, comments on screenshots

**Store**
- A personal calendar: what has come out and what is coming that may interest you, filtered by tags.
- Sales and festivals going on now, and their pages with shelves.
- Charts: top sellers of a week, top releases of a month, the most played on Steam Deck.
- Own tags for games. The wishlist: filters by type, price, discount, platform and Steam Deck.

**Library**
- New sorting: by Metacritic score, by achievements, by date added, "friends playing".

**Community**
- Groups: a calendar of events and inviting friends. For administrators - announcements, events, members, requests,
  permissions, history and the profile of the group.
- Discussions: editing and deleting own topics and replies.
- Screenshots and artwork open together with their author, vote and comments, as in Steam. The grid of screenshots is
  even now.
- Steam Family: members, shared games, requests, playtime and history. For children the games, the parts of Steam and
  the time can be limited.
- Little tested so far: managing groups and a family, editing topics, own tags (all of these are "Experimental").

**Fixed**
- The community hub of a game you do not own showed its number instead of its name.
- Line breaks were lost in the descriptions of Workshop items, news and events.
- A reply, an announcement or an event Steam did not take is no longer lost: the text returns to its field.
- "Try again" after an error in the calendar, charts, sales and group management.

## ✅ 0.14.0-alpha: every page as in Steam, broadcasts, invites, private betas

**Every page as in Steam**
- All the remaining pages, menus and small windows are rebuilt after the Steam client: profile editing, friends and
  adding a friend, friend activity, screenshots, badges, inventory with trades and gifts, Workshop, guides, community
  hubs, discussions, broadcasts, market, downloads, help, groups, the bars about a lost connection and playing without
  an account.
- A news item on the game page opens on a click. "Screenshots" of a friend opens inside the program.
- Library: a "Friends Playing" shelf. Store: a shelf of games under a price in your currency. Community reviews: a choice
  of language. Workshop items: their discussions, with new topics and replies.

**New**
- **Live broadcasts**: watching with sound and the chat of the broadcast, in the community and by "Watch Game" in the
  menu of a friend.
- **Game invites in the chat**: a card with "Play" while the friend is in the game. "Invite to..." in the menu of a friend
  appears when the game you are in takes guests.
- **Private betas**: an access code in the properties of a game, as in Steam. The files of an unlocked branch are
  downloaded by Vaporust too.
- Little tested so far: sending an invite, writing in the chat of a broadcast, and downloading a whole private beta.

**Safer**
- The saved login has a new format that opens faster. After going back to 0.13.1 or older you will have to sign in again.
- Folder names from the files of Steam are checked before anything is measured, moved or deleted.
- Spoiled files and pages of Steam no longer stop the program; tests spoil them at random at every build.
- Libraries are updated and checked for known holes at every build. The list of what was found and closed is in
  [docs/security-log.md](docs/security-log.md).

## ✅ 0.13.1-alpha: installing games as in Steam, profiles, chats

**Profiles as in Steam**
- The profile page is rebuilt: themes and backgrounds, the level with its real frame, every kind of showcase, awards,
  groups, comments with formatting and links.
- Animated avatars, frames and backgrounds are shown in full quality.

**Library**
- "All games" with a choice of order, arrows on the shelves, "Back to top"; the game page has "Information", its links in
  one line and a block of screenshots. Empty collections without a name are gone.
- "Completed" in downloads: "Clear the list" stands by the title, not next to "Play".

**Installing games as in Steam**
- A new "Install" window: the size of the game, shortcuts on the desktop and in the Start menu, the list of drives with
  their names and free space. The star marks the default drive, the gear opens the storage.
- "Add a drive or folder": drives without Steam games yet, or any folder. Works with Steam open too: the folder gets into
  its list when you close Steam.
- If a game has a license agreement, it is shown before the install, in your language. Agreements already accepted in
  Steam are not asked again, and Steam knows about those accepted in Vaporust.
- "Install" in the store opens this window too (before, the game went to the default folder at once).
- When a game is uninstalled, its shortcuts made by Vaporust go with it.
- A shortcut of a game with a name in another language could not be created (for example a Russian name on an English
  Windows).

**Chat**
- Tabs with the avatar, status and number of new messages; a field of several lines (Shift+Enter - new line); "Recent"
  emoticons and stickers and a search in them; older messages load by themselves when you scroll up.
- The friend sees that you are typing. A message that was not sent comes back into the field.
- Group chats look the same: avatars, time, messages of one person in one block.
- Captions of room effects are back after the Steam update.

**Player**
- The picture is no longer stretched at the start, full screen opens on the same monitor, two slow clicks are not a
  double click.

**Safety**
- Encryption and network libraries with known vulnerabilities are updated (rustls, aws-lc, h2, quinn, url, serde_json).

## ✅ 0.13.0-alpha: our own Steam library, a safer program, the store as in Steam

**Our own Steam library instead of Aurelia**
- The code for login, downloads, friends, chat, the cloud and the website is rewritten as `crates/steam`: about
  10 thousand lines instead of 85, only what a Windows client needs.
- The trailer player, plugins and the experimental steamclient DLL, which came from SteamInRust, are rewritten too:
  about 9.5 thousand lines instead of 24.
- Your login, settings, library cache and unfinished downloads stay as they were.

**Safer**
- The login is encrypted before it is written to the disk for the first time. If Windows cannot keep the key, the
  login is not saved at all and Vaporust says so.
- The cloud, chat pictures and trailers go only over an encrypted connection.
- Cloud saves are replaced as a whole or not at all; a save changed on this PC is no longer silently replaced.
- A single game that shares its folder with others can no longer be moved away from them.
- Plugins have a time limit: a script that hangs is turned off and the program goes on.

**Store**
- The game page is laid out as in Steam: media and facts, the library band, purchase boxes, reviews.
- Trailers play right on the page, with autoplay, sound and quality remembered; full screen as before.
- "Add to Cart" opens the window from Steam; the cart looks as in Steam and can hold a gift.
- Reviews: the "Negative" filter works; a review opens on its own page with comments.
- Store preferences: kinds of products, hidden tags, sensitive content, platforms.

**Community and library**
- News open with likes, comments and replies.
- Forums: Steam's own forums, sub forums, search and pages.
- The Community Market has a home page, search with filters, a watchlist and pages of items.
- "Game Servers", "Small Mode", "System Information" and legal documents in the menus.
- More library filters: kind, players, controller, Steam Deck, release date, reviews.
- Several games can be moved or uninstalled at once; game files can be backed up to a folder and restored.
- The purchase history is a page with search; games can be marked as private.

**Look**
- Notifications are redrawn as in Steam and have their own sound.
- Animated avatars, frames, profile backgrounds and mini profiles move, as in Steam. They can be turned off in
  Settings; the light mode turns them off by itself.

**Fixed**
- A download of a game on a beta branch continued with the public version.
- An update reset the "automatic updates" choice of the game.
- Turning a DLC off did nothing for some games.
- The game a friend plays was missing on the "Friends" page and in the chat if it is not in your library.
- The price region of the store was one for all accounts; now each account has its own, by default that of its wallet.
- Nicknames given to friends were read only once, at login.
- "The disk is full" was not recognized in non-English Windows.
- A cancelled picture download could hold a place until the server answered.

## ✅ 0.12.0-alpha: every page as in Steam, community hub, profiles

**A new look: every page, menu and button as in Steam, but compact**
- Store: a front page with a carousel and shelves, the "Browse", "Recommendations" and "Categories" menus, a
  game page as in Steam, lists by tag, developer and franchise, curators, the cart and the wishlist.
- Community hub: content of all games and of each game - screenshots, artwork, videos, guides, reviews and
  discussions. Pictures open in our own viewer.
- Profiles: themes, backgrounds and all showcases, yours and your friends'. Every person has pages of badges,
  inventory, friends, groups, reviews, artwork, videos, Workshop items, guides and awards.
- The library, game page, properties, downloads, storage, soundtracks, screenshots, achievements, Points Shop,
  inventory, market, badges, family, activity, friends, group chats and notifications are redrawn in one style.
- Settings are grouped by meaning into 15 sections with a search; there is a "Security" section (Steam Guard,
  phone, where you are logged in).
- Steam links in the chat, notifications, news and profiles open inside Vaporust. Payment, password and email,
  family management and creating support requests stay on the website.

**New**
- Profile editing: background, mini profile, frame, animated avatar, theme and featured badge (experimental),
  the country from a list.
- Achievement statistics: what is close to 100%, what is in progress, the average completion.
- Friends and chat over a game by a hot key (Settings -> Friends & Chat). Works with windowed and borderless
  games; nothing is injected into the game.
- Paid games given away for free: a store shelf, a notification and an "Add to Account" button.
- An item page on the market: prices, a chart for a month and for all time.
- Favorite friends as large avatars at the top of the list; group chats at the bottom.
- Creating a Steam Family and a list of blocked people with unblocking (experimental).
- Group pages: overview, announcements, discussions, members and comments.
- Workshop: an item page has the author, ratings, tags, required items, comments and change notes; the list can
  be filtered by tags. Collections open on the same kind of page.
- Guides: a list with search, categories and order; a guide has its index, author and comments.
- One comment block for profiles, groups, Workshop items, guides and screenshots, as in Steam.
- Downloads, as in Steam: the game's picture and logo on top, a graph of the network and the disk, progress in the
  rows of the queue, "Download now", "Play" for the finished ones; in the bottom bar - the game's icon, the percent and
  a progress line.
- The section menus and the notifications panel are narrow, as in Steam.
- The window can be resized by any edge and corner, also next to the "Close" button and by the bottom bar.
- "The close button minimizes to the tray" is gone from the tray menu: it is in the settings.

- Version rollback and installing a DLC keep the language of the game: files in the language of the Steam client
  could be added to an English game.
- New logins are named "Vaporust on <PC name>" on the phone's approval prompt and in Steam's list of devices.
  Old ones keep their name until the next login.

**From SteamInRust 0.23, 0.24 and 0.24.1**
- Family library: it shows that a copy of a game is in use and who plays it. The game just did not start before:
  nobody saw the message of the hidden Steam.
- Trailers on the full screen: a button, F11 or a double click.
- "View -> Copy page URL" and "Copy game title" in the game menu.
- Community Market: own listings, buy orders, history and purchases use Steam's new addresses (the old ones
  stopped answering).
- Plugins (experimental): the new plugin API. Achievements, inventory and item prices, store pages and search,
  managing downloads, timers, cards, tabs, charts and other page elements, plugin pages in Big Picture (X / P).
  Trades are not given to plugins.
- Own steamclient (experimental): games see which friends play the same game, their lobby and status, also when
  it changes during the game; games started by a launcher work. Lobbies, joining through the game and tickets
  are still not supported.
- Before an install Vaporust checks that it can write to the library folder: such a game used to download
  completely and then not show as installed.
- The tray menu has the last five games.
- Vaporust can open straight in Big Picture (Settings -> Window).
- Starting without Steam: a choice of what to start when the game has several commands (Properties -> General).
- A second source of exchange rates when the first does not answer.

**Security**
- Login keys are sent only to Steam's own sites and only over a secure connection. A link to a group with an
  http:// address could send them unencrypted before.

**Fixed**
- Friends: the list gets its names and statuses right after the login. Everybody could stay "offline" before when
  an answer from Steam got lost.
- Menus are as wide as their text; the buttons at the bottom of the window are even; the library no longer breaks
  in a small window. The library view (covers or a table) is chosen in the View menu.
- In a narrow window the explanations of the settings are no longer squeezed into a column.
- Chat stickers and effects: some were drawn as a red sign, and Steam answered that the account does not have
  them. The list now comes from the Steam chat itself, and the names match.
- A picture that failed to load is no longer drawn as a red triangle.
- Plugins did not get achievement progress: Steam answered with an error.
- Big Picture no longer listens to the controller while another window or a game is in front: a button pressed in
  the game could close Big Picture or start something in it.
- "Trade accepted" is no longer shown when Steam answered with an error.
- A huge file dropped into the chat (a video) is refused at once: it used to be read into memory whole first.
- What a plugin saves in the moment it is turned off is no longer lost.
- Web requests also refuse local addresses written through NAT64 and reserved ones.
- About 4000 lines of never used code (another program's in-game overlay) are removed.

## ✅ 0.11.0-alpha: Aurelia 0.7.1, one look for the whole interface

**Aurelia 0.7.1** (was 0.5.7): login, downloads, cloud saves and the inventory use the new library version.

**One look for the whole interface**
- Every page has the same header: a "back" link, the title, actions on the right, tabs in their own row. A long
  title no longer pushes tabs and buttons off the edge.
- The same switches, search fields, links and section titles everywhere.
- Readable text on selected items (it was blue on blue) and on the open section of the store bar.
- Game page: last played, hours and achievements on one line; news are cut between words.
- Store: the Cart, News and Points Shop have the same bar as the other pages, with the search and "Curators";
  the buttons are under the game's screenshots, with no empty space.
- Settings: the "Library" section is no longer cut on the right; the accent color has its own row.
- Big Picture: covers take the full width, the hint at the bottom does not cover them.
- A plate with the name instead of a red error sign for games without a picture.
- Group chat: "joined the chat", "left the chat", "invited" instead of empty messages.

**Fixed**
- The inventory says when some items did not load (before, they were simply missing).
- Workshop: the tags of a mod no longer break into one letter per line.
- Properties: beta descriptions and the "Open" button no longer run past the edge of the window.
- Less load while the chat, friends and Properties windows are open: the window icon is no longer drawn on every frame.
- A chat opened right after login no longer stays without the friend's name.
- The "Screenshots" page could close the program while the folders were being read.
- The Vaporust updater and installer now replace `vaporust_steamclient64.dll` too.
- A SOCKS5 proxy works for pictures and updates; the proxy from the settings is not passed to games and Steam.
- Downloads: "Pause" and "Resume" right after it no longer lose a game downloaded to the temporary folder; a
  game does not start while it is downloading.
- A game installed in two libraries: the copy shown is the one uninstalled, with a warning.
- "Freeze and exit": closing Steam no longer races with the freeze, the program also closes from the tray.
- Shelves: "Family library" is not empty, smart collections respect genres.
- Store: a game opens from a bundle's page; answers for the previous region, language or account are not shown;
  no endless loading.
- Market: the hint about confirming on the phone appears, sums are checked against the balance and the tax.
- Plugins: pictures only from Steam's servers and allowed sites, data is there from the start, a changed plugin
  asks for permission again.
- Own steamclient (experimental): less memory, the registry is put back even after a crash.
- Ukrainian and Spanish: menus, links and Steam pages in their own language, a language change updates everything.
- The window does not freeze while folder sizes are counted, soundtracks searched or stickers unpacked.

## ✅ 0.10.2-alpha: Spanish interface, "Freeze and exit"

- **Spanish interface** (Español): the whole program is translated; on a Spanish Windows it is picked by
  itself, otherwise in "Settings -> Window -> Interface language". The GitHub page is in Spanish too:
  [README.es.md](README.es.md).
- **"Freeze and exit"** (experimental, [#6](../../issues/6)): once steamwebhelper is frozen in a game,
  Vaporust closes itself and takes no memory at all. Turn it on in "Settings -> Launching games" (the
  "Experimental features" switch must be on, freezing must be "Fully"). Know before turning it on:
  - After the game nobody unfreezes or closes Steam: it stays open with a frozen interface. Its window,
    the overlay (Shift+Tab) and its tray icon may not respond, and Steam does not close by itself.
  - To put everything back, start Vaporust again: it unfreezes Steam, then "Vaporust" -> "Close Steam".
  - Playtime, achievements and cloud saves are handled by steam.exe itself, not by the frozen browser,
    so they should keep working, but this mode is little tested: after the game check that the saves
    reached the cloud.
  - Vaporust closes about 40 s after the game starts (when the freeze has held for two checks in a row),
    and not while a download or a file operation runs. Friends, chat and notifications do not work until
    the next start. Webhelper processes Steam starts after Vaporust closed are not frozen.
  - Only the "Fully" mode: "Softly" needs Vaporust to keep trimming the memory.

## ✅ 0.10.1-alpha: editable library shelves, chat pictures, wallet

- Library home shelves as in Steam: add a shelf ("+ Add shelf"), change what it shows (click its title),
  move it up or down, remove it. Kinds: Recent Games, Play Next, Most Played, Installed, Update Available,
  Family Library and any collection (smart ones too).
- Chat: emoticons, stickers and room effects in the picker showed as empty tiles again - fixed.
- Steam wallet: the new Steam market page no longer has the wallet data, so the balance showed "no data"
  and selling had no price rules. The wallet is now read from the own inventory page.
- Workshop mod page: tags in a row instead of one word per line, the large picture keeps its proportions,
  the first thumbnail is no longer empty.
- Store: the game page and the store home keep a readable width in a wide or maximized window; the price
  region moved from the store bar to "Settings -> Store".
- Settings: the "Experimental features" and "Notifications" switches say "Off" when off.

## ✅ 0.10.0-alpha: Aurelia 0.5.7, more of the Steam client, Ukrainian

**Aurelia 0.5.7 and Steam changes**
- Aurelia updated from 0.3.1 to 0.5.7: QR login fixed (Steam began changing the code's id during the login, and
  the login never finished), more reliable DLC installs and game moves, Steam Deck only files are not
  downloaded, cloud saves find folders written in another letter case.
- Market search works again: Steam removed the old search address (404), Vaporust now uses the new market
  page's request (30 results at a time).
- The weekly Steam pages check no longer fails on a mod link followed by text.

**More of Steam, after [SteamInRust](https://github.com/madonchik123/SteamInRust) (MIT)**
- Store: search suggestions while typing (picture, name, price); an adult content warning with "View
  page" and "Don't ask again"; price history from IsThereAnyDeal with your own free key (Settings ->
  Store); "Gift to a friend" with a check whether Steam will deliver to the friend's region, and gift
  lines in the cart; editions and bundles on game pages and a bundle page (what's inside, what you
  own); curators: a "Curators" tab (followed and top), curator pages with their reviews, and
  "Recommended by curators you follow".
- Library: custom artwork for any game (cover, background, logo, icon; also the pictures set in Steam
  itself); Steam's dynamic collections show their games (worked out from their filters).
- Downloads: progress on the taskbar button; quitting during a download asks first.
- Text fields: a right-click menu (Cut, Copy, Paste, Select all).
- Friends: "Join game" and "View server info" in a friend's menu; Quick Invite links and searching
  people by name in "Add friend"; someone's games list with the ones you share; a "Friends & Chat"
  window (the chat beside the list, Settings -> Window).
- Chat: /random and /flip results, /pre, /store <game> sends the store link, store links show a game
  card, the latest screenshot is sent with a right click on the picture button.
- Community: popular screenshots and artwork of a game; group chats: invite links, leaving a group
  (experimental).
- Account: Steam Guard, authenticator, phone and password / email change dates (Settings -> Account).
- Screenshots: delete to the Recycle Bin; delete an uploaded one from Steam (experimental).
- Market: your market history (sold, bought, listed, removed).
- Themes: Steam, Black (OLED), Dark blue, and the accent color (Settings -> Window).
- Big Picture: full screen with large covers for a TV and a controller (Xbox-style pads or the keyboard;
  View -> Big Picture or `--bigpicture`).
- Install as a Windows program: Settings -> About -> Install (Start menu, removal in Windows "Apps").
- Demo mode for screenshots (`--demo`): made-up friend names, no avatars, no wallet.
- Trailers inside the program: a separate player window (Windows itself decodes the video; sound, seeking,
  volume, 360p-1080p quality). Can be turned off in "Settings -> Performance". The player comes from
  SteamInRust.
- Market (experimental): "Buy one more" and "Buy" in the market search (the cheapest listing, the price with
  fees, approval in the mobile app), buy orders, "Turn into gems", "Open booster pack", a "Gems and gifts"
  tab (pending gifts, booster pack creator), a new trade offer by trade URL or to a friend.
- "Help -> Steam Support": your support requests and their messages, buttons for common topics.
- Plugins (experimental): Rhai scripts in the SteamInRust format - pages, items in the game and friend
  menus, events (friend online, message, game started, download finished), only with the permissions
  their plugin.toml lists. "Settings -> Plugins", three examples.
- More languages: translations are `lang/<code>.tsv` files; Ukrainian added (the whole interface). Your own
  translation: a file in the `<data>\lang` folder (sample: `lang/template.tsv`).
- Own steamclient (experimental, "Settings -> Launching games"): games started without Steam get your
  account, owned DLC, achievements and stats (saved to Steam), friends see you playing, playtime is
  counted. Only 64-bit games without anti-cheat, while Steam is closed. The DLL comes from SteamInRust,
  Vaporust answers it.
- The caption of an uploaded screenshot can be edited (experimental); a choice of the program icon
  ("Settings -> Window").

**Fixes from a code review (Gemini, 0.9.3)**
- The proxy from the settings now works for everything: Vaporust's own requests (pictures, covers,
  updates) used to go around it.
- The language picked in the "Install game" window is kept only when you press "Install"; closing the
  window or switching accounts forgets it. The language list is asked once per game.
- Saving the profile no longer resets "Hide profile awards".
- Downloads that wait in the temporary folder (while Steam is open) are no longer moved back and forth
  by the paused-download guard; a paused download there is resumed correctly.
- Two quick changes to collections no longer overwrite each other, and a change from the previous
  account is dropped after switching accounts.
- The result of a cancelled install or file operation no longer replaces the result of a new one.
- Steam pages that redirect are followed only within steamcommunity.com and store.steampowered.com
  over https.
- The memory meter works for Steam processes started with more rights.
- Table view: a late double click no longer opens the game page; long names in the left list show the
  full name on hover only when they are really cut.
- The music player no longer redraws the window while paused.
- New social preview picture (current design, no personal data).

## ✅ 0.9.3-alpha: Aurelia 0.3.1 and the game language at install

*Released 2026-11-23.*

**Aurelia 0.3.1**
- The bundled Aurelia is updated to 0.3.1: about 40% less memory during installs, busy download servers
  are retried instead of failing the download, Steam no longer gets stuck re-updating games Vaporust
  installed, appmanifests keep Steam's own fields, Steam files are written atomically (a crash or a full
  disk no longer leaves a broken file), and all open security advisories of the dependencies are fixed.
- Vaporust is now built with Rust 1.100 (Aurelia 0.3 needs it).

**New**
- Choose the game language before installing: the "Install game" window lists the languages the game
  offers, with the one Steam would pick selected.

**Design**
- Game page: the band keeps the main pages (store, achievements, community, Workshop, screenshots);
  folder, desktop shortcut, notes, support, trailer and "Already downloaded" are in the "More..." menu.
- Esc closes question windows (as "Cancel").
- A game name cut off in the left list shows in full on hover.

## ✅ 0.9.2-alpha: Aurelia 0.2.6 and fixes from a code review

*Released 2026-11-20.*

**Aurelia 0.2.6**
- The bundled Aurelia is updated to 0.2.6: games whose depots come from another app install
  correctly, an install that got no base game files is reported as failed, safer storage of the
  login and of Steam Guard tokens, Steam Cloud downloads are size-capped, and the Steam libraries
  move off two dependencies with security advisories (protobuf, rsa).

**Fixes from a code review**
- Selling a game item: with several copies of one skin, the copy you clicked is the one sold (before,
  the first copy of that skin was always chosen).
- "Close game" for a non-Steam game closes only that game and the programs it started, not every
  program from its folder (dangerous for games on the Desktop or in a shared folder).
- Steam Cloud: a damaged download no longer overwrites a local save (the next sync could upload it over
  the cloud copy); big save sets are listed in full; "Make a copy" and "Restore" find saves where the
  sync looks for them (root overrides, SteamID folders, Documents moved to OneDrive or another disk).
- Changing a game language no longer deletes base game files when two depots write the same file with
  different letter case; file names from Steam that would leave the game folder are ignored.
- The saved login: it is encrypted before the very first save; a passing keyring error no longer
  replaces the encryption key (the login stayed unreadable); a damaged session file no longer crashes.
- Updates of Vaporust: the version on trial is no longer confirmed by the old process closing, and
  "Go back to the previous version" stays available until the next start.
- Unfinished downloads in the temporary folder (Steam was open) are visible again: they can be
  continued or deleted; a failed move keeps the record; "Restart Steam to play" appears again.
- After a logout, logging in again (even into the same account) loads the profile, wallet, badges,
  family and the rest again; the download of the old login stops; the friends watcher of the old
  login closes.
- Back / forward no longer show empty pages; LIBRARY leaves the collections page; Community keeps the
  last game for its drop-down.
- Table view: a double click plays or installs (the first click opened the game page at once).
- Smart collections with a genre rule fill after a restart; their name is shown as the list title, in
  the grid too; deleting one no longer resets another chosen collection.
- Endless loading: the store after a language change, a mod opened from a Workshop collection, a
  friend's achievements for another game; the cart count on the Points Shop and News pages; bundles
  in the cart get their name and picture.
- "Delete" while another game downloads now says to wait instead of doing nothing; results like
  "Shortcut created" or "force-closed" are shown while a game runs; the review window no longer shows
  the review loaded last time.
- Group chats from the friends page are not shown as friends; nicknames and "busy" there.
- Launch scripts that start with a quoted path work; non-Steam games with the same program and other
  arguments are no longer merged; desktop shortcuts of non-Steam games work without Steam games.
- Soundtracks: the next track starts in any section and in the tray; FLAC and other unplayable files
  are skipped; the volume works for WAV.
- Refund hint: names with ™ and ®, the latest purchase, dates of last December.
- Cloud screenshots: "Show more" no longer repeats the first page.
- The connection check no longer goes offline when only steamcommunity.com is blocked or a proxy is set.
- Security: picture links in messages are loaded only from the web (http/https), local network
  addresses are refused also on the first request.
- Smaller things: disabled switches look disabled, Steam texts of notifications, wallet history and
  mod pages follow the interface language, curator following is checked as an experimental function.

## ✅ 0.9.1-alpha: more of the Steam client

*Released 2026-11-18.*

**More of the Steam client**
- Properties of a game open in their own window, as in Steam, instead of taking the whole page.
- Smart collections: a name and rules (installed, played, owner, genre, update available); the games
  are picked by the rules every time, like Steam dynamic collections. Kept in Vaporust settings only,
  the Steam cloud collections are not touched.
- The library home has a "Play Next" shelf: owned games never launched, installed ones first.
- The store band (sections, Points Shop, News, Wishlist, Cart) is on the Cart, News and Points Shop
  pages too, so the store reads as one place.
- Cart as in Steam: game capsules, prices, "Remove", the estimated total and "Continue to payment"
  (payment stays on the Steam website).
- News as the Steam news hub: cards with the game capsule, the game, the date, the title and an excerpt.
- Points Shop as in Steam: categories on the left, items on dark tiles with the points price, the
  balance with the points coin on the right.
- Inventory as on the Steam site: games as tabs on top, item tiles with a border of the rarity color,
  a large item card on the right with the colored name and the item description.
- Friends page as in Steam: a menu on the left (friends, pending and sent invites, recently played
  with), friends grouped into in game, online and offline, names in the status colors.
- Badges as the rows of the Steam badges page: game capsule, hours, card drops left, collected cards.
- Steam Family: member cards with avatars and roles, family play time as rows with game capsules.
- Group chats in the look of the Steam chat: groups and channels on the left, names and times above
  the messages, the message field on a plate with the blue send button.
- Profile edit: sections in a menu on the left, as on the Steam site.
- Every page has the same Steam page title.
- Curators on a store page can be followed (experimental functions).

**Fixes**
- Section drop-downs no longer open when the mouse passes over the top bar after a click or while a
  menu is open; they open after the mouse rests on the section.
- The store bar showed "Cart (0)" while the cart had games: the cart is now loaded with the store.
- The STORE hint no longer covers its drop-down.
- The Steam folder is shown as Windows writes it (capital letters, backslashes).
- "Play Next" does not offer non-Steam games.

## ✅ 0.9.0-alpha: new design, as the Steam client

*Released 2026-11-17.*

**New design: the Steam client, compact**
- The whole window follows the Steam desktop client: the same palette (taken from the Steam
  client's own stylesheet), Segoe UI with a semibold font for titles, the same places for
  everything, but smaller paddings and buttons.
- Top of the window, as in Steam: a row of menus (Vaporust, View, Friends, Games, Help) with
  notifications, the account (avatar, name, wallet) and the window buttons on the right; below it
  back / forward arrows and STORE, LIBRARY, COMMUNITY, profile. The pages of a section open in a
  drop-down on hover, as in Steam, instead of a separate row.
- Library: the left column as in Steam ("Home" with the collections button, the list choice with
  "recent first" and "ready to play" buttons, the search with a filter button, "- ALL GAMES (n/m)",
  a dense list with 16 px icons). The home page has "What's New", "Recent Games" and "ALL GAMES"
  shelves. New collections page ("Your collections", create a collection).
- Game page as in Steam: the background with the game logo, the play bar (PLAY with an icon, last
  played, play time, achievements with a small bar, size, buttons for properties, store page and
  favorites), the band of links, then two columns: news and DLC on the left; friends who play,
  achievements, information, collections and notes on the right.
- Store: the blue Steam store bar with the sections, the search, Wishlist and Cart; the game page
  with large screenshots on the left and the game capsule on the right (description, reviews,
  dates, developer, tags) and a purchase box.
- Friends list colors and groups as in Steam (In-Game, Online Friends, Offline), the "FRIENDS" bar
  with the search.
- Settings and game properties as in Steam: a dark list of sections, rows with thin lines, switches
  instead of check boxes.
- Downloads: the graph with network, peak and free space is shown even when nothing downloads;
  "Up Next" and "Completed" titles as in Steam.
- Bottom bar: "Add a Game", "Manage Downloads", "Friends & Chat" without plates, as in Steam.
- The friends list can be a separate window, as in Steam (Settings -> Window); the chat window got
  Steam's strip of conversation tabs. Achievements page, the forum topic list and progress bars in
  the new style; the store bar moves its search to a second row in a narrow window.

**Code**
- main.rs (3300 lines) and net.rs (3800 lines) are split by meaning: launching, the download
  queue, the library rows, the friends panel, the library column, achievements; network files,
  chat, library and connection, smaller actions, live tests.

**Fixes**
- Without signing in, the library column showed no list choice; the game page news spun forever.
- A friend whose name was not loaded yet was shown by the account number in several places; now
  "loading...". The wallet next to the account name is loaded right after signing in.
- The friends activity feed showed page code ("$J( function() { InitializeCommentThread...") and
  "Rate up / View all comments" in event texts.

Also the rest of the Codex QA report on 0.8.5.

**Safety and reliability**
- Pictures, covers, screenshots and updates are downloaded in pieces and stop at a size limit,
  instead of being read whole into memory first. Slow servers time out; a redirect to this PC or
  the home network is refused.
- Restoring a save backup unpacks the files into a temporary folder on the disk instead of memory,
  and refuses a "zip bomb" (a tiny archive that unpacks into gigabytes).
- An update that fails to start twice in a row is rolled back by itself to the previous version,
  and that version is not offered again automatically. "Settings -> About" has "Go back to the
  previous version" while it is kept.
- Answers that arrive after a language switch (store pages, charts, achievements, download
  regions) are dropped instead of mixing the old language into the new one.
- steamwebhelper is frozen only when it lies in the Steam folder: a process of another program
  with the same name is never touched.

**Interface**
- An empty library says why: Steam not found, filters hide everything, the list is loading, no
  connection, or really no games; with buttons "Rescan", "Add a library folder", "Add a non-Steam
  game", "Reset filters".
- Explanations in the settings are larger and easier to read; warnings and errors have one look.
- The program icon is simplified for small sizes (taskbar, Explorer list).

**For weak PCs**
- "Games only" (Settings -> Performance): the store, community, profile and friends are hidden,
  only the library, launching, downloads and settings stay, and light mode turns on.
- "Together with Steam -> Measure" in Performance adds up the memory of Vaporust, steam.exe, the
  Steam browser and the overlay, as Task Manager counts it.
- After a game with freezing, Settings -> Launching games shows what the Steam browser took
  before freezing and while frozen on this PC.

**Tests and documents**
- New failure tests: a read-only file, an update rollback, an endless download, a redirect to a
  local address, a "zip bomb".
- README screenshots no longer show other people's names: the friends panel is hidden.
- TESTING.md says exactly what is checked and what is not measured yet; ROADMAP has the plan of
  measurements and launch checks on real games.

## ✅ 0.8.6-alpha: fixes from the QA report

*Released 2026-11-17.*

Fixes from the Codex QA report on 0.8.5.

**Files and saves**
- "Storage" no longer offers an installed game's folder as a leftover when its appmanifest is
  truncated (a game file without a whole record or a folder name stops the leftover search), and it
  checks the folder again right before deleting.
- Restoring a save backup never writes two files into one place and no longer matches a file by its
  name alone ("slotA\save.dat" does not land in "slotB\save.dat"); very large or strange archives
  are refused before anything is read.
- Files are written through a unique temporary file that is flushed to the disk.

**Chat and safety**
- A message with thousands of nested "/me", spoilers or quotes no longer crashes Vaporust.
- Addresses are checked by the standard URL parser: a backslash trick can no longer make another
  site look like Steam; addresses with a user name inside are not opened or loaded.
- The saved login stays encrypted: if the Windows key storage is briefly unavailable, it is not
  saved again rather than written as plain text.
- Huge animated stickers are not decoded; the frames kept in memory are limited.

**Accounts**
- Switching accounts is done step by step with a way back: a failed write changes nothing, a failed
  restart puts the old choice back; Steam is switched by the new window after its login.
- A pending Steam switch is retried after an error instead of being forgotten; a damaged
  loginusers.vdf is not edited, and when the registry refuses, the file goes back as it was.
- Signing into another account (for example "Sign in again" after a lost connection) drops
  everything of the previous one: purchase history, profile settings, store and inventory pages.
- A chat message of the previous account can no longer appear after the account changed.

**Interface and updates**
- The dark style always: with a light Windows theme some panels used to turn white with dark text.
- Reviews: after a language switch they load again (they used to spin forever), an old answer can
  not get into the new language, and changing the order or language is not undone by the next page.
  One "helpful" vote on a Russian review is counted.
- The update check accepts only a whole Windows program that is Vaporust; an error of an update
  started from the top bar is shown, not hidden.
- Unfreezing checks the process start time too, so a process that got the same number is not touched;
  only Steam's own processes with a known path are finished off.
- A shortcut of a portable copy no longer hands its game to the normal copy.

## ✅ 0.8.5-alpha: fixes from code reviews

*Released 2026-11-17.*

Fixes from two code reviews (Claude Fable and Gemini).

**Safety**
- Chat loads images by itself only from Steam sites (over https); an image from another site is a
  link with a "Show" button, so the sender does not learn your IP address. Network paths
  (`file://\\server\...`) are never loaded; very large files and "decompression bombs" are refused.
- A link whose text pretends to be another site's address shows the real address; a link to a
  non-Steam site asks first ("Do not enter your Steam login and password there").
- Restoring a save backup writes only to this game's save paths (an archive from the internet can
  no longer put a file anywhere); a backup made under another Windows user name still fits.
- Deleting leftovers warns when a folder does not fit into the Recycle Bin; leftovers are not
  searched if some game file of the library could not be read.
- Windows programs (cmd, Explorer, PowerShell, Notepad) are started by their full path; the exe from
  Steam's launch table cannot point outside the game folder; the log hides user folder names in any
  form and the account number of the Steam folder.

**Steam and files**
- Closing Vaporust (or a crash) during a game no longer leaves steamwebhelper frozen: the frozen
  processes are written to a file and unfrozen on exit and on the next start.
- New "Softly" freezing mode (the way NoSteamWebHelper-Reloaded does it): low priority and Windows
  efficiency mode instead of suspending, the Steam overlay keeps working.
- Steam is not killed while it is busy: updating itself at start (up to 15 minutes), syncing the
  cloud when closing. If a game does not appear within 120 s, the Steam window is shown instead of
  closing Steam.
- "Close forcefully" can no longer hit an unrelated process that got the number of a closed one;
  only processes from the Steam folder are finished off.
- Steam files with empty values ("BetaKey" "") and quotes inside are read correctly; the game file
  and the account list are written via a temporary file.
- A game launched without Steam can be released with "Stop tracking the game".
- A leftover in the temporary download folder no longer blocks continuing a download (it is moved
  aside).
- Backups and downloaded screenshots go to the real "Documents" and "Pictures" (also when moved to
  OneDrive or another disk).

**Fixes**
- Account switching finds the account in Steam by its login, not by the display name; switching
  from the "Sign in" menu closes the old window.
- "Quick sale" no longer lists an item above the cheapest listing in currencies like the hryvnia.
- Store reviews no longer re-request a failed page endlessly.
- Without a connection the top bar keeps "Library" and "Settings".
- Pausing a language change, a rollback or a check no longer turns it into a plain install.
- Chat: earlier messages stay after sending a sticker or an image; an echo of your own message is
  not added twice; a quote of a name with a space works; "Copy text" keeps spoilers and links; a
  closed tab does not come back as a draft.
- Group chats: the right default channel, images and stickers instead of plain text.
- Inventory: game items are shown one by one (different wear, trade lock), Steam items are stacked.
- Properties: "public" and an empty beta are the same branch; the language "Update now" button
  shows when Steam did not write the installed language; launch options and shortcuts go to the
  Steam account you are signed in with.
- Tray: a minimized window comes back on the screen; `--tray` with a maximized window stays in the
  tray.
- The window buttons in the corner are no longer taken by the resize edge.
- English interface: reviews, guides, tags and notifications in English; Steam texts load again
  after a language switch.

**Speed**
- The library list is built only when something changes (it was rebuilt several times per frame);
  chat messages are parsed once; the size of unfinished games is counted in the background; names
  of a Workshop collection come in one request per 100 mods.

## ✅ 0.8.4-alpha: one style

*Released 2026-11-16.* The library, settings and windows in the style of the new sign-in screen.

- Buttons, lists and fields across the program are dark plates with a soft hover, as on the sign-in screen.
- Larger top menu with a smooth hover and a growing underline; "Add a game", "Downloads" and
  "Friends and chat" share one animated button style with drawn icons.
- Library: "Home" with an icon and a blue marker, search with a magnifier. Settings: sections like
  the library column, groups on plates, quieter names. The key activation window is restyled.
- Without login: "Sign in" opens a menu of saved accounts (no password needed); key activation is
  shown only after sign-in.

## ✅ 0.8.3-alpha: new sign-in and accounts

*Released 2026-11-16.* A new sign-in screen and first-run wizard, reliable account switching.

- **Sign-in screen** in the middle of the window, in the program's style: account name, password and
  Steam Guard code on the left, the QR code on the right, a language switch; it fits low windows too.
- **First-run wizard** comes after sign-in (or "Continue without login"), redrawn as a card with
  choice cards and switches.
- **Account switching** also switches Steam: auto-login in Steam's `loginusers.vdf`, a restore point
  before each switch and "Restore the previous Steam login"; a new account or one switched while
  Steam was open is switched in Steam after sign-in.
- Fix: switching back to the main account no longer opens another account's session.
- The top bar without login, the no-login and offline bars and the update bar are restyled.

## ✅ 0.8.2-alpha: chat look and fixes

*Released 2026-11-16.* A small update after the second Codex review.

- Chat: two identical messages sent close together (for example two "yes" one second apart) are
  always shown as two; messages are matched by the number Steam gives them, not by text and time.
- Chat window in the new style: no extra close button in the search (the magnifier or Esc closes it),
  emoticon and picture buttons inside the input field, a send button, emoticon panel with tabs and tiles.
- Reviews: the chosen language is kept when the interface language changes; changing the language
  or order starts the list over, so languages no longer mix.
- The Vaporust update button really says "Update" now.

## ✅ 0.8.1-alpha: fixes after review

*Released 2026-11-16.* Fixes after the Codex review of 0.8.0-alpha.

- Switching the interface language during a download no longer breaks the download schedule or the
  "download complete" handling (the kind of operation is no longer recognised by its text).
- A new chat message identical to an older one (for example "yes") no longer disappears when the
  history loads at the same moment.
- Reviews open in the interface language by default; friends playing now are grouped under
  "IN GAME"; the Vaporust update button says "Update".

## ✅ 0.8.0-alpha: in English, lighter

*Released 2026-11-16.* The whole interface in English, light mode for weak PCs, a weekly check of Steam pages.

- **English interface.** The whole interface is available in English and Russian ("Settings ->
  Window -> Interface language", by default it follows the Windows language; also on the first
  step of the first-run wizard). Steam texts (descriptions, news, achievements) come in the chosen language.
- **Light mode** ("Settings -> Performance"): the window repaints less often, friend statuses
  refresh every 15 s, the Steam connection is checked once a minute, Steam notifications every
  30 minutes; the "What's new" shelf and friends activity on the game page are not loaded.
  Turning it on also turns animations off and memory saving on.
- **Weekly check of Steam pages** on GitHub: fresh public pages are downloaded and parsed, and if
  Valve changed the markup, an issue is opened automatically.
- The GitHub page, security notes, roadmap and this changelog are in English, with Russian copies
  (`*.ru.md`).

## ✅ 0.7.1-alpha: code for everyone

*Released 2026-11-16.* Fixes after the Codex and Gemini reviews, code comments in English.

- Code comments translated to English (for other developers).
- The "Restore Steam as it was" button is renamed to "Remove Vaporust changes in Steam": it removes
  service changes, while the language, beta and launch options of games stay.
- The tray icon is a white silhouette without a background, like other programs (dark on a light taskbar).
- The steamwebhelper freeze checkbox in the first-run wizard now really turns the freeze on and off.
- Two identical messages in a row in the chat (for example two "yes") are no longer merged into one.
- The "Remove from sale" and "Cancel buy order" buttons are shown greyed out with a hint without
  experimental features, instead of disappearing.

## ✅ 0.7.0-alpha: no password needed, safer

*Released 2026-11-16.* After an external review by Fable: trust, safety, a way back.

- **Without login mode:** installed games only, launched through Steam, no password needed. The
  choice is in the first-run wizard and as a "Without login" button on the login screen.
- **Experimental features** (Settings -> Account), off by default: selling and trades, version
  pinning and rollback, comments, ratings, awards, groups, blocking, profile editing.
- **"Restore Steam as it was"** (Settings -> About): unfinished games become visible to Steam
  again, pinned versions are unpinned, the offline mode is removed, temporary download folders go
  to the Recycle Bin.
- On Intel graphics the normal Windows frame is the default (against the black bar on laptops).
- A new logo: a V made of a connecting rod with a piston and a lever on a copper gear. The window
  icon is square, the tray one is round.
- Steam groups no longer appear in the friend list (they were shown as long numbers).
- The library grid opens at the top at startup (it used to open from the second or third row).
- A library cache per account; the old playtime history is moved only once; the chat history does
  not lose new messages; login keys are cut out of the log; family games without "Launch without
  Steam"; DLC without a name are not shown as numbers.
- GitHub build: actions pinned to exact versions, read-only permissions, provenance attestation
  for archives. New SECURITY.md and the "Password and security" README section, TESTING.md, issue templates.

## ✅ 0.6.5-alpha: responsiveness and order

*Released 2026-11-15.* Fixes after external code reviews (Codex, Gemini).

- QR login no longer holds up everything else: you can change your mind and log in with a
  password, or press "Cancel QR login".
- Chat history, achievements and library refresh load in the background and do not delay other actions.
- Heavy data (games, conversations, achievements) is not copied entirely on every event.
- Market buy orders are parsed as JSON, the currency is checked strictly.
- The language of Steam texts is gathered in one place (preparation for translation).
- Grid: no black bar at the bottom, the button does not disappear at the edge; the game list on
  the left has no empty space at the bottom.
- The old shared playtime history is moved only with a button in "Statistics"; the sale message is
  tied to the item itself; price calculation with a zero game fee.
- README: honest words about freezing steamwebhelper instead of `-no-browser`, a comparison with
  Steam compact mode and Playnite; the version history moved to CHANGELOG.md; a new social preview image.

## ✅ 0.6.4-alpha: selling and the library grid

*Released 2026-11-15.* Fixes after the author's and an external reviewer's check of 0.6.3-alpha.

- **Quick and instant sale for all games.** Items without buy orders (common in CS2) are no
  longer treated as "not selling"; quick sale is always available, even if the cheapest listing is
  already at the minimum price.
- **The quick sale step is configurable:** "Settings - Account - Quick sale" (by default one price
  step of the currency).
- The game's own market fee, if the game has one (as on the Steam website).
- The "confirm the sale" message is shown for 90 seconds and only for the listed item.
- **Library grid as in Steam:** on hover the whole tile grows together with the button; not
  installed games get a blue "Install" button; one game is no longer highlighted in two places;
  no repeated "ALL GAMES (N)".
- **The right-click menu** in Steam's order: Play, Game page, links, Collections, Manage (folder,
  uninstall), Properties.
- Statistics: the old shared history goes to an account only if Vaporust was used with one
  account and its time is not bigger than the current one; the old file is removed only after the
  new one is written.
- The "answer from the current account" check is under the same lock as the write.
- Diagnostics also hide short Windows user names.

## ✅ 0.6.3-alpha: after a detailed review

*Released 2026-11-15.* Fixes after an external reviewer's QA report (16 findings).

- **Market prices by the rules of the currency**, as on the Steam website: minimum price, price
  step and fees come from the wallet. Without the rules selling is not offered.
- **Restoring saves**: a file that cannot be read (used by the game) stops the restore before
  anything is replaced - the rollback could delete it before.
- **Answers of the previous account** do not reach the new one, from subtasks too ("Game
  properties", friends).
- **Playtime statistics per account.**
- **Each page has its own scroll**: "Downloads", achievements and the game page open at the top.
- **A small window and a big scale**: the minimum window size grows with the scale, settings rows
  and library filters wrap, the store search bar takes two rows in a narrow window, the inventory
  search fits the width, table headers do not stick together.
- The sale window: honest text about confirming on the phone, Esc - cancel.
- "Storage": paths without the technical `\\?\` prefix.
- "Settings -> About -> Copy diagnostics" for bug reports.

## ✅ 0.6.2-alpha: data safety

*Released 2026-11-15.* Fixes after the second external code review.

- Restoring saves is "all or nothing": the archive is checked entirely first, and on a failure in
  the middle the already replaced files are put back.
- Two save backups in the same second no longer overwrite each other.
- Answers of background tasks of the previous account (after logging out or into another one) do
  not reach the new one.
- If the login could not be encrypted (Windows key storage unavailable), Vaporust warns at once.
- The library search hint without a wrong game count.

## ✅ 0.6.1-alpha: reliability and security

*Released 2026-11-14.* Fixes after an external code review, and automated tests.

- The saved Steam login is stored encrypted (the key is in the Windows Credential Manager); an
  existing plain login file is encrypted at the first start.
- The key for Steam requests is tied to the account and reset at logout.
- Restoring saves does not start if a backup of the current ones could not be made.
- The market sale price is checked strictly; a wrong price does not allow listing.
- The self-update verifies the archive checksum and the program bitness.
- Automated tests: parsing Steam pages on saved samples, and failures (no space, interrupted
  download, damaged files, broken archives).
- The window size and position are remembered (with a check that the window fits the screen).

## ✅ 0.6.0-alpha: closer to Steam

*Released 2026-11-14.* Almost everything that was missing compared to Steam: the market, cart,
profile editing, several accounts, chat tabs.

**Library and games**
- "Recent games" and "What's new" (news of your games) shelves on the library home.
- "Ready to play", "Update available" and "Genre" filters; sorting "by name" is plain alphabetical.
- Game page: developer, publisher, release date, genres, DLC (what is owned), "Support",
  "Trailer", a desktop "Shortcut", your own "Note".
- "PAUSE" and "RESUME" right on the game page; double-clicking a not installed game offers to install it.
- Achievements and game properties are pages of the main window; auto-update per game.
- Non-Steam games both ways: import from Steam and add to Steam.
- Soundtracks from the library (MP3, WAV, WMA play right in the program).

**Downloads**
- Downloading with Steam open: into a temporary folder, then moved into the library.
- Uninstalling an installed game with Steam open.
- A new library folder, clearing the Steam download cache, download region as a list of cities.

**Store**
- "Home" with shelves (special offers, top sellers, new releases, recommendations, wishlist
  discounts) and search.
- A cart in the program (payment on the Steam website).
- The wishlist in Steam's order, reordering with a right click; a notification when a game is released.
- On the game page: curators, all tags, "Not interested", your own review, Points awards for reviews.

**Inventory and Community Market**
- For an item: the best buy order, the cheapest listing, a 30-day price chart.
- Selling from the inventory: your own price, quick (cheaper than the cheapest listing) and
  instant (at the highest buy order); confirmation in the Steam mobile app.
- "Remove from sale", "Cancel buy order", a "Trades" tab (accept, decline, cancel).

**Friends and chat**
- Friends in collapsible groups, a mini profile on hover.
- Your own nickname for a friend, detailed in-game status, "Recent players", blocking.
- Chat: conversation tabs, replying to a message, reactions, spoilers, code, quotes, "/me".
- Creating a group chat.

**Profile and community**
- Editing your profile, avatar, privacy settings.
- A community group page (join, leave), a new discussion topic.
- Workshop collections, rating and favoriting mods; Steam Family invitations.

**Program**
- Several accounts and quick switching; a first-run wizard.
- Interface scale 75-200%; "My licenses", purchase and wallet history.
- Download progress on the tray icon.

**Known issues**
- An unfinished game started while Steam was closed sometimes does not continue while Steam is
  open - close Steam and press "CONTINUE".
- An open Steam does not see a game downloaded while it was running until it restarts (that is how
  Steam itself works).
- Long names in the "Steam Family" table are cut off.
- A black bar at the top of the window on a laptop with Intel graphics. Workaround: "Settings -
  Window - Window frame: Standard Windows".

## ✅ 0.5.1-alpha: fixes after testing

*Released 2026-11-14.* Fixes after testing 0.5.0-alpha on two PCs.

- Uninstalling a game from the right-click menu; unfinished games are removed completely.
- Games in a shared folder (Counter-Strike, Half-Life, Blue Shift, Opposing Force in
  `common\Half-Life`): only their own files are removed, neighbouring games are not affected.
- "STOP" on the page of a running game; child processes of the game are closed too.
- Non-Steam games with an icon from the exe; a key window with examples, as in Steam.
- A "Downloads" page as in Steam: a speed chart, "Up next", "Not finished", "Completed".
- Friend profiles with a short URL are complete again; showcases with numbers.
- Workshop as a grid, as in Steam; the Points Shop without reloading images.
- No separate title bar: window buttons in the section row, next to the bell.
- A lost internet connection is noticed without a restart.
- A new look of pop-up notifications.

## ✅ 0.5.0-alpha: like Steam

*Released 2026-11-13.* A look like the Steam client, many community features, much less memory
and Aurelia 0.2.4 inside.

- At the top: STORE, LIBRARY, COMMUNITY and the profile, with subsections under them.
- Library: the game list on the left with icons, search and filters, on the right "Home" (a cover
  grid or a table sortable by columns) or a game page with a big background and a green "PLAY".
- At the bottom: "+ Add a game", "Downloads" with progress, "Friends and chat".
- Steam-like colors, an own window frame; Chinese, Japanese, Korean names and emoji instead of squares.
- Non-Steam games; "Close game", game protection check, launch scripts, relinking a game to
  another library; storage and leftovers cleanup, save backups, CSV export, statistics, "What to play?".
- A downloads page and queue, resuming interrupted downloads, offline mode.
- Charts, news of your games in one feed, recommendations, key activation, Points Shop, badges and cards.
- A friends page, chat header with avatar, messages grouped, day separators, search (Ctrl+F),
  favorite friends and notes.
- A Steam-like profile, friends' screenshots, discussions and guides, activity feed, group chats,
  Workshop mod pages, Steam notifications, detailed achievements, Steam Family, renaming and
  deleting collections.
- Memory: about 55-60 MB at startup, about 80 MB after visiting all sections (was 140 MB); a
  "Performance" section; account details, autostart, an error log.

## ✅ 0.2.0-alpha: everything for Windows

*Released 2026-11-12.* Almost all of Aurelia's features brought to Windows.

- A cover grid or a compact list; Steam collections; a game page with a background, achievements and news.
- The Steam Family library; "Already downloaded..." and duplicate installs search; screenshots on
  the PC and in the Steam cloud; launching DRM-free games without Steam; version rollback and
  pinning; manual cloud saves; beta descriptions.
- Updating games and changing beta and language without starting Steam; a download schedule and
  a speed limit that applies at once.
- Reviews, system requirements and Steam events in the store; inventory with prices, wallet,
  market search, own listings and buy orders.
- Profiles, adding and removing friends, requests, a friend's wishlist; room effects in the chat;
  own notifications with different sounds; Steam Workshop.
- A "Settings" tab, self-update from GitHub Releases, proxy, a 32-bit build, working in the tray,
  low resource use (about 0.3% of one core when idle), automated builds on GitHub.

## ✅ 0.1.0-alpha.3: store

*Released 2026-11-12.* The Steam store inside the program: search, specials, wishlist, sorting
and filters; a game page with price, reviews summary, release date, players online, tags,
screenshots, description, news, similar games; a selectable price region. Buying happens on the
Steam page in the browser.

## ✅ 0.1.0-alpha.2: everyday convenience

*Released 2026-11-12.* Settings saved between runs, online status, a tray icon; new message
notifications (sound, taskbar flashing, unread count); library sorting; a download queue with
pause per game and for the whole queue.

## ✅ 0.1.0-alpha.1: first public alpha

*Released 2026-11-11.* The first version on GitHub: login (password + Steam Guard, QR code),
library, playtime, search; launching games through a hidden Steam and closing it after the game,
freezing steamwebhelper; game properties; installing games with progress; achievements; friends
and chat (emoticons, animated stickers, images, Ctrl+V).
