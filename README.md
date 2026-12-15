# Markaz

A learning centre manager (o'quv markaz): students, groups, teachers, the weekly timetable,
attendance and monthly fees. It runs on the reception PC and works without the internet; teachers
open it on their phones over the centre's Wi-Fi to mark attendance. Uzbek, Russian and English.

**Status:** all 7 phases are done: students, groups, timetable, attendance on the desk and on
teachers' phones, monthly fees, payments and receipts, debtors, reports and Excel; the Windows program
around it (its own window, a tray icon, backups and restore, updates, an installer); and messages to
parents and the owner through the centre's own Telegram bot.
See `SPEC.md` for what the finished program does and `CLAUDE.md` for the phase list.

## Run it (development)

Needs Rust (stable, 2024 edition).

```sh
cargo run
```

It prints the address (http://127.0.0.1:8090) and opens it in the browser. The first start asks
for the centre's name and creates the owner's account. After that, the address shows the centre's
public website (written on Settings > Website); log in from its corner and press "Dashboard".

| Variable | Default | Meaning |
| --- | --- | --- |
| `MARKAZ_PORT` | `8090` | Port; the server listens on every network interface so phones can reach it |
| `MARKAZ_DATA_DIR` | `%ProgramData%\Markaz` (Windows), `~/.local/share/markaz` (Linux) | Folder of the database `markaz.db` and of `backups/` (one copy a day, newest 30 kept) |
| `MARKAZ_NO_BROWSER` | unset | Set to anything to not open the window |
| `RUST_LOG` | `markaz=info` | Log detail |

## Test

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The tests run the real pages against a fresh in-memory database (`src/testing.rs`).

## Install on the reception PC (Windows 10 / 11)

1. Download `Markaz-Setup.exe` from the newest release on GitHub and run it (it asks for administrator
   rights once). Tick "Start Markaz when Windows starts" if the PC is the centre's server.
2. Markaz opens in its own window and puts an icon next to the clock. The first start asks for the
   centre's name and creates the owner's account.
3. Set the centre's Wi-Fi to **Private** in Windows (Settings > Network > the Wi-Fi > Private): the
   installer lets phones in on Private networks only.
4. Teachers open the address shown in Settings > General (or scan its QR code) on their phones.

Closing the window keeps Markaz running for the phones; use the tray icon's menu to quit. The data is in
`C:\ProgramData\Markaz` (database, daily backups, log) and stays there when Markaz is uninstalled.

## Telegram messages (optional)

In Telegram, open @BotFather, send `/newbot` and give the bot a name. Paste the token it gives you in
Settings > Telegram, press "Check the token", tick "Send messages" and save. Parents send the code from
the student card or the receipt to the bot (or scan the card's QR code); the owner sends the owner code
from the same tab to get an evening summary.

## Giving it to a centre

[docs/NEW-CENTRE.md](docs/NEW-CENTRE.md): installing, the first start, the "Getting started" list,
the centre's logo, colour, photos and website texts, logins and slips, Telegram, backups.

## Releasing a new version

1. Set `version` in `Cargo.toml` (for example `0.7.0`) and write what is new in
   `docs/release-notes.md` (the release page shows that file); commit and push.
2. `git tag v0.7.0 && git push origin v0.7.0`. The Release workflow builds `Markaz-Setup.exe`,
   `Markaz.exe` and `SHA256SUMS.txt` and publishes them; every centre's Settings > Program then offers
   the update.

A manual run of the Release workflow (Actions > Release > Run workflow) builds the same files as a
download of the run, without publishing anything. CI also builds `markaz.exe` on every push.

## Security notes

- Passwords are argon2id hashes; sessions are random tokens of which the database keeps only a
  SHA-256, so a copied database does not log anyone in.
- Pages are plain HTTP on the local network (the same trade-off as ClubControl): use it on the
  centre's private Wi-Fi only. Forms sent from another website are refused, and after 5 wrong
  passwords a login waits a minute.
