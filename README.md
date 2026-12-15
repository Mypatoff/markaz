# Markaz

A learning centre manager (o'quv markaz): students, groups, teachers, the weekly timetable,
attendance and monthly fees. It runs on the reception PC and works without the internet; teachers
open it on their phones over the centre's Wi-Fi to mark attendance. Uzbek, Russian and English.

**Status:** phases 1-5 of 7 are done: logins for owner / reception / teacher, three languages,
settings; courses, rooms, teachers, users; groups with a clash check and the weekly timetable; students
with search, enrolment, moving, leaving and archiving; attendance at the desk and on teachers' phones;
monthly fees, payments with receipts, refunds, adjustments, cash and debtors; a start page with today's
numbers, the owner's monthly reports (income with a 12-month chart, teacher pay, attendance, students),
Excel downloads and importing students from Excel; a daily database backup.
See `SPEC.md` for what the finished program does and `CLAUDE.md` for the phase list.

## Run it (development)

Needs Rust (stable, 2024 edition).

```sh
cargo run
```

It prints the address (http://127.0.0.1:8090) and opens it in the browser. The first start asks
for the centre's name and creates the owner's account.

| Variable | Default | Meaning |
| --- | --- | --- |
| `MARKAZ_PORT` | `8090` | Port; the server listens on every network interface so phones can reach it |
| `MARKAZ_DATA_DIR` | `%ProgramData%\Markaz` (Windows), `~/.local/share/markaz` (Linux) | Folder of the database `markaz.db` and of `backups/` (one copy a day, newest 30 kept) |
| `MARKAZ_NO_BROWSER` | unset | Set to anything to not open the browser |
| `RUST_LOG` | `markaz=info` | Log detail |

## Test

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The tests run the real pages against a fresh in-memory database (`src/testing.rs`).

## Windows

GitHub Actions builds `markaz.exe` on every push (artifact "markaz-windows"). The installer,
the program's own window and the updater come in phase 6.

## Security notes

- Passwords are argon2id hashes; sessions are random tokens of which the database keeps only a
  SHA-256, so a copied database does not log anyone in.
- Pages are plain HTTP on the local network (the same trade-off as ClubControl): use it on the
  centre's private Wi-Fi only. Forms sent from another website are refused, and after 5 wrong
  passwords a login waits a minute.
