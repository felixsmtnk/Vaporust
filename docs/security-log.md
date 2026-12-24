# Security log

Weak places found in Vaporust, how they were closed and which test keeps them closed.
The rules for reports from outside are in [SECURITY.md](../SECURITY.md).

| Date | What it was | What was done | Test |
|---|---|---|---|
| 2026-12-24 | The name of a game folder was taken from `appmanifest_*.acf` unchecked in the scan of the library: a changed file could point outside of it, and the folder of a game is measured, moved and deleted, the programs in it closed | One check for every place (`local::game_folder`) | `a_manifest_cannot_lead_out_of_the_library` |
| 2026-12-24 | Removing Vaporust put the name of its folder into a command for `cmd.exe`, where Windows replaces `%NAME%` | The files are removed by the program itself, no command line | `only_our_files_are_removed` |
| 2026-12-24 | A damaged file of Steam brought the reader down: the error text was cut in the middle of a letter | The text of the error is not asked for | `an_error_near_a_long_letter`, `spoiled_steam_files` |
| 2026-12-24 | A thread that failed while it held a lock took every other thread with it | Locks survive it (`util::Locked`) | - |
| 2026-12-24 | The key of the saved login went through Argon2: 19 MB at every start for a key that is random anyway | SHA-256 over the key and a salt; old files are read and written anew | `old_files_open`, `hidden_and_open_again` |

## Known and accepted

- **The key of a web request stands in its address.** Steam takes its reading methods only by GET with
  `access_token` in the address (POST is answered with 405, checked on 2026-12-24); its own client does the
  same. The address goes only to `api.steampowered.com` over HTTPS, and it is taken out of every error and log.
- **Scripts before and after a game run through `cmd /C`.** They are written by the user for that purpose. Plugins
  neither see nor change them.
- **The own steamclient changes the registry while a game runs.** An experiment, off by default; put back after the
  game and at the next start if the program was closed in between.

## Checked at every build

`cargo deny` (known holes, licences, sources of the libraries), `clippy`, and tests that spoil saved pages and
files of Steam at random (`src/fuzztests.rs`): no parser may fail or hang.
