# Vaporust roadmap

**English** · [Русский](ROADMAP.ru.md)

Where the project is heading. The order is approximate: priorities change with feedback. What has
already shipped - in [CHANGELOG.md](CHANGELOG.md).

Icons: 📋 planned · ⏸ postponed · ⛔ not possible for now · 💭 idea for the future.

**Contents**
- [Plans](#plans): [measurements](#-next-measurements-on-a-weak-laptop), [checking the new design](#-now-checking-the-new-design), [remaining features](#-later-remaining-features), [last](#-last)
- [Postponed](#-postponed), [Not possible for now](#-not-possible-for-now), [Ideas for the future](#-ideas-for-the-future)

---

# Plans

## 📋 Next: measurements on a weak laptop

Light mode and the English interface are ready (see the CHANGELOG). What is left is to prove the
benefit with numbers.

- A "regular Steam vs Vaporust" table on a ThinkPad E330: memory of all Vaporust and Steam
  processes, time until the game starts, CPU load; with the counter and the PC named.
- The light mode goal is 25-35 MB of memory on a laptop with Intel graphics.
- Compare the modes the same way: normal Steam, full Vaporust, light mode, soft and full
  freezing; cold and repeated start; several runs of the same game.
- A launch check on real games: a game with its own launcher, a slow update, cancelling, a lost
  connection, closing Vaporust during a game. After each case Steam must be unfrozen and usable.

## 🚧 Now: checking the new design

Every page, menu and small window has been rebuilt after the Steam client (see the CHANGELOG). What is left:

- Trying everything by hand on two PCs: readability at 1366x768 and 125-150% scale, long names of games, friends
  and groups.
- What changes an account (buying, selling, trading, crafting badges, writing showcases) is checked only in part:
  such features are marked "Experimental".
- Order in the code: modules in folders (interface, network, Steam files, Windows), an HTML parser instead of
  searching for pieces of text.
- Signed releases, so that Windows and the updater can tell our file from someone else's.

## 📋 Later: remaining features

**Library and games**
- Steam Cloud on/off per game: where Steam keeps this switch is not known yet.
- The full list of download regions, as in Steam (Steam keeps it only inside its client).
- Grouping the list, sorting by Metacritic and by friends playing.

**Store and market**
- Your own game tags.
- The personal calendar of releases, weekly and monthly charts, sale pages with their storefronts.
- The wishlist: filters by kind and platform, the public link.

**Profile and community**
- Groups: events, inviting friends, the tools of administrators.
- Forums: editing your own posts, "mark as answer".
- Steam Family: restrictions and the children's PIN.

**Program**
- A light theme.

## 📋 Last

Hard things: a week or more each.

- **Voice calls.** Steam's voice goes over WebRTC: its own encryption, sound codec and echo removal. Possible, but
  it is the largest single piece of work here, and the program would get heavier.
- Remote install of a game on another of your PCs.
- Uploading your screenshots to the Steam cloud.
- Writing guides, uploading artwork and Workshop items.
- Gameplay recording: by capturing the window through Windows, without getting into the game.

---

## ⏸ Postponed

- **A portable version** (data next to the program, for a USB stick). For the login to work on
  any PC it would have to be stored unencrypted. We will come back when there is a safe solution.

## ⛔ Not possible for now

We will come back if a way is found.

- **A real in-game overlay.** It requires injecting into the game process, and anti-cheats (VAC,
  EAC) may ban the account for that. Instead - a window over the game by a hotkey (already there).
- **Steam Input (gamepad layouts).** It works only inside Steam itself: games launched through
  Vaporust get it, but layouts have to be set up in Steam.
- **Remote Play, Remote Play Together, Steam Link.** Video streaming over a closed protocol.
- **Filters of reviews by the kind of purchase and hours, the graph of reviews.** Steam gives them only to its own site.
- **Buying a gift and adding funds to the wallet.** Only on the Steam website: Vaporust does not
  enter payment details.
- **Changing the password and email, Steam Guard, the mobile authenticator.** Account security -
  only in the official Steam and app.

## 💭 Ideas for the future

- **Windows 7.** Steam itself has not worked on Windows 7 since January 1, 2024, so only launching
  without Steam is left there; plus a special Rust build is needed.
- **Fixes in Aurelia and SteamInRust.** Follow them and check our own code for the same problems
  (looked through up to Aurelia 0.7.1 and SteamInRust 0.24.1).

---

Have an idea or found a bug? Open an [issue](../../issues).
