# Vaporust changes to Aurelia 0.7.1

**English** · [Русский](VAPORUST_CHANGES.ru.md)

This directory is a copy of [Aurelia](https://github.com/Drackrath/Aurelia) version 0.7.1
(crate `aurelia-steam`, author Drackrath, license GPL-3.0-or-later, see `LICENSE`).
Vaporust uses it as a library and made the changes listed below (November - December 2026).
All other files are unchanged. Every change in the code is marked with a `vaporust` comment.

## Updates of the copy

- **0.2.3 -> 0.2.4:** the author's changes merged (`git merge` of tag v0.2.4), no conflicts with
  the Vaporust changes.
- **0.2.4 -> 0.2.5:** merged the same way (tag v0.2.5). The only conflict was `web/web_session.rs`:
  the author added the market eligibility check pass upstream, so the author's `get_text` was taken
  instead of ours; our `post_form` and `put_bytes` were moved to the upstream cookie storage
  (`cookie_header()`).
- **0.2.5 -> 0.2.6:** merged the same way (tag v0.2.6). Conflicts: `core/config.rs` - the author
  made `save_session` fail closed himself (an encrypted session is never rewritten as plain text), so
  his version was taken instead of ours; `library/cloud_sync_tests.rs` - both new test sets kept. The
  Steam crates moved to aurelia-steam-vent 0.8, -chat 0.9, -proto 0.6 (Vaporust uses the same).
- **0.2.6 -> 0.3.1:** merged the same way (tag v0.3.1). The author split big files into folders
  (`steam_client.rs` -> `steam_client/mod.rs`, `library/cloud_sync.rs` -> `library/cloud_sync/`), so our
  changes there were moved by hand: the module declarations and exports to `steam_client/mod.rs`, the
  cloud fixes to `cloud_sync/paths.rs` (known folders), `transfer.rs` (paged file list) and `transport.rs`
  (a damaged download is an error) with the test in `tests/body.rs`. The author removed the `sessionid`
  field of `WebSession`; it is kept again for our form posts. `windows-sys` is 0.61 now (with our
  `Win32_System_Com`). Aurelia 0.3 needs Rust 1.100.
- **0.3.1 -> 0.5.7:** merged the same way (tag v0.5.7). Conflicts: `Cargo.toml` (the author's new
  `windows-sys` features plus our `Win32_System_Com`), `core/models.rs` and `steam_client/workshop.rs` (the
  author added the same Workshop fields and more, so his version was taken), `library/cloud_sync/paths.rs`
  (the root names became `RootToken` values; our known folders kept). New API used by Vaporust: DLC
  selection in size estimates, `plan_move` / `plan_import` before a move or import, DLC switching under a
  lease on Steam's files. The QR login follows the rotated client id (0.5.7).
- **0.5.7 -> 0.7.1:** merged the same way (tag v0.7.1). The author now has a download region of his own,
  so our `CELL_OVERRIDE` is gone and Vaporust sets the author's setting.

## Changed files

- `src/steam_client/mod.rs` - connects the new modules (`vaporust_chat`, `vaporust_props`,
  `vaporust_media`, `vaporust_store`, `vaporust_groups`) and exports `CloudScreenshot`, `ChatGroup`,
  `ChatChannel`, `GroupMessage`, `RawChatEvent`, `RawChatKind`, `SentChatMessage`.
- `src/steam_client/chat.rs` - `recent_chat_messages` asks for the history with
  `bbcode_format = true`: without it stickers drop out of the history, and emoticons and images
  come simplified.
- `src/steam_client/content.rs`:
  - `fetch_achievements` moved to `fetch_achievements_for(appid, language, steam_id)`: achievements
    of any user (comparison with a friend);

- `src/steam_client/friends.rs`:
  - `Friend.avatar_hash` (avatar hash in hex) from `CMsgClientPersonaState` - avatars in the friends list;
  - `Friend.nickname` (own nickname for a friend from `CMsgClientPlayerNicknameList`, parsed together
    with the friends list right after login, `apply_nicknames`) and `Friend.rich_status` (the "status"
    text from the game's rich presence); `PERSONA_REQUEST_FLAGS` gains flag 4096 (rich presence).
  - `JoinInfo.rich`: all rich presence pairs of the friend's game (for games on Vaporust's own steamclient).
  - `Friend.join` / `JoinInfo` (exported): where a friend plays - game server address and query port,
    lobby id and the rich presence "connect" string - for "Join game" and "View server info". The test
    `Friend` in `ident/tests/parse.rs` gets `join: None`.
- `src/steam_client/ident_tests.rs` - the test `Friend` gets the `nickname` and `rich_status` fields
  (otherwise the Aurelia tests did not build after the friends changes).
- `src/steam_client/install.rs` - `set_download_limit_now` (the speed limit applies at once instead of
  after up to 5 s when config.json is reread), exported.
- `src/steam_client/market.rs`:
  - `inventory_via_lang` (inventory with item names in a chosen language; `inventory_via` now calls it
    with "english"); it and `format_currency` are exported;
  - `WalletBalance.fee_rules` and `MarketFeeRules` (minimum price, price step and fees from
    `g_rgWalletInfo`: `wallet_market_minimum`, `wallet_currency_increment`, `wallet_fee_percent`,
    `wallet_publisher_fee_percent_default`), exported - to calculate market prices as the Steam site does.
  - `InventoryItem.name_color` (rarity color) and `InventoryItem.description` (description lines without
    HTML tags) - for the item tiles and the item card, as on the Steam inventory page.
  - `InventoryItem.market_fee_app`, `can_grind`, `is_booster`, `context_id` (the game of a Steam item and
    its "Turn into Gems" / "Open booster" actions) and `inventory_of` (anyone's public inventory, for a
    trade offer).
  - `wallet_via` reads the wallet from the own inventory page first: the new market page (December 2026)
    has no `g_rgWalletInfo`; the market page stays as the fallback.
- `src/web/web_session.rs`:
  - `post_form_text` (a form POST with the web session cookies) and `put_bytes` (a file PUT to the upload
    server);
  - `take_rejected` - true once after Steam refused the web login, so that Vaporust gets a new token;
  - `post_raw` (POST of a ready body - JSON, multipart - with headers) and `get_raw` (GET with headers,
    for example `x-valve-action-type` for the new market pages);
  - `get_text` follows ordinary redirects inside steamcommunity.com (up to 4 hops, except login and
    eligibilitycheck): otherwise profiles with a short address (`/profiles/<id>/` -> `/id/<name>/`)
    returned an error. A redirect is followed only over https and only to the same host (steamcommunity.com or
    store.steampowered.com).

## New files

- `src/steam_client/vaporust_chat.rs`:
  - own emoticons (Player.GetEmoticonList) and stickers (from the Steam inventory 753/6);
  - uploading an image to the chat (beginfileupload -> PUT -> commitfileupload);
  - conversation history in batches (`chat_history`: time_last / ordinal_last of the oldest loaded
    message, the more_available flag) with message reactions (`HistoryMessage.reactions`);
  - `chat_events` (incoming chat messages with the message number `ordinal`, which steam-vent-chat
    drops) and `send_chat_message_ordered` (sending that returns the `ordinal`) - to tell apart two
    identical messages sent one after another.
- `src/steam_client/vaporust_props.rs` - game languages from PICS appinfo; which installed games need
  an update; the country for store prices (by connection IP) and the SteamID64 of the logged-in
  account; the latest depot versions of a branch and the build number (`latest_depot_versions`, for
  pinning a game version); depot descriptions (`depot_descriptions`: name, oslist, language, dlcappid)
  for the rollback table; all branches with a description and a password flag (`branches_detailed`);
  language depots with depotfromapp and version (`language_depots`) and depot file names
  (`depot_file_names` - CDN servers and key as for an install; `fetch_manifest_files` from
  depot_browser does not work: "no available cdn servers") - to change a language without Steam.
- `src/steam_client/vaporust_media.rs` - own screenshots in the Steam cloud (`my_cloud_screenshots`:
  PublishedFile.GetUserFiles, type "myfiles", filetype 4 - screenshots; 5 - collections) and
  screenshots of any user (`user_screenshots`, for friends).
- `src/steam_client/vaporust_store.rs` - the store discovery queue (`discovery_queue`,
  `discovery_skip`); a web access token for Steam Web API methods (`web_access_token`).
- `src/steam_client/vaporust_family.rs` - who of the Steam Family plays which shared game right now
  (`family_running`), and the owners of its copies.
- `src/steam_client/vaporust_groups.rs` - group chats: own groups with channels (`my_chat_groups`,
  `ChatGroup.top_members` - a few members to name a group without a name; the group icon address
  `{sha}_64.jpg` as in the Steam client, `_medium.jpg` gave 404), channel history (`group_messages`),
  sending (`send_group_message`), the session's active groups (`activate_chat_groups`).
  `GroupMessage.event` (`GroupEvent`) - lines written by Steam itself (joined, left, invited...): their text
  is empty.
- `src/library/cloud_sync/` (`paths.rs`, `transfer.rs`, `transport.rs`): a download that matches the expected hash neither as received nor unzipped
  is an error (retried; a damaged body never overwrites a local save that the next sync would upload);
  the cloud file list is read page by page up to `total_files`; `WinMyDocuments`, `WinSavedGames` and
  `WinAppDataLocalLow` are the real Windows known folders (Documents moved to OneDrive or another disk).
- `src/core/session_crypto.rs`: a new keyring key is made only when there is no entry (a passing keyring
  error no longer replaces the key of an encrypted session); a nonce of a wrong length is an error, not a
  crash.
- `src/steam_client/vaporust_props.rs` `language_depots`: the manifest id is read with
  `extract_manifest_id_robust` (binary PICS can store it as a number).
- `Cargo.toml`: the `Win32_System_Com` feature of windows-sys (for the known folders).
- `src/steam_client/vaporust_chat.rs` `chat_items` - own emoticons, stickers and effects with the names the chat uses.
- `src/steam_client/vaporust_store.rs`: `guard_details` (Steam Guard, phone, dates of changes), `cloud_quota`
  (cloud space of a game), `request_free_license` (add a free game to the account).
- `src/steam_client/store_mapping.rs`: `StoreAppAssets.main_capsule`.
- `src/web/web_session.rs` `steam_only`: requests with the login cookies go only to Steam sites over https.
- `VAPORUST_CHANGES.md` and `VAPORUST_CHANGES.ru.md` - this list.
