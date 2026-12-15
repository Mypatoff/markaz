# Markaz - specification

Markaz (working name) manages a private learning centre (o'quv markaz): students, groups, teachers,
the weekly timetable, attendance and monthly fees. It runs on one PC at reception; teachers use it from
their phones over the centre's Wi-Fi. It works without the internet.

## 1. Users and roles

| Role | Where | Can do |
|---|---|---|
| Owner | reception PC (or any PC/phone on the LAN) | everything: settings, users, prices, reports, teacher pay, cancelling payments, backups |
| Reception | reception PC | students, groups, enrolments, attendance, taking payments. No reports, no cancelling payments, no settings |
| Teacher | phone, pages under `/t` | today's lessons, attendance of **their own groups only**, for today and yesterday; names of their own students |

- The first start shows **Create owner account** (centre name, owner name, login, password, language).
  Until an owner exists every page leads there; afterwards that page is gone.
- Login is by login name + password. A session lasts 30 days (teachers should not log in every day).
  Logging out ends that session only.
- After 5 wrong passwords for one login within 15 minutes, that login must wait 1 minute.
- Passwords are stored as argon2id hashes. Session tokens are random (32 bytes); the database keeps
  only their SHA-256, so a copied database does not give working sessions.
- Every form that changes something is a POST. A POST whose `Origin` (or `Referer`) names another
  site is refused (403).
- Plain HTTP on the local network is an accepted trade-off (same as ClubControl): the app is meant for
  a private Wi-Fi; the Windows firewall rule allows the port on the Private network profile only.
- Password reset (phase 6): a file named `reset-password` in the data folder at startup lets the owner
  set a new password, then the file is deleted.
- Important actions are written to the audit log (who, what, when): setup, logins, logouts, settings,
  password changes, and later payments, cancellations, adjustments.

## 2. Languages

Uzbek (Latin, default), Russian, English. The language is chosen per user (saved with the user) and,
before logging in, per browser (cookie). The centre's default language is set in Settings.

## 3. Centre setup (phase 2)

- **Courses**: name, default monthly price.
- **Rooms**: name, capacity.
- **Teachers**: name, phone, pay rule (percent of collected payments of their groups, or a fixed sum
  per lesson held), optional login (role Teacher).
- **Groups**: name, course, teacher, room, monthly price (starts as the course's default), weekdays
  (for example Mon/Wed/Fri), start time, length in minutes, start date, optional end date, status
  (active / finished).
- **Conflict check**: a group cannot be saved if the same room or the same teacher already has a group
  at an overlapping time on the same weekday (in overlapping date ranges).
- **Students**: full name, phone, parent's name, parent's phone, note; archived instead of deleted.
- **Enrolment**: a student joins a group on a date, with an optional discount (percent or fixed sum
  per month). Moving to another group = leave the old one and join the new one on the same day.
- **Weekly timetable**: a grid of weekdays x time, filterable by room or teacher.

## 4. Attendance (phase 3)

- A group has a lesson on a date when that weekday is one of its weekdays, the date is within the
  group's start..end dates, and the date is not a centre **day off** (for example Navruz).
- A lesson row is created when its attendance is first opened. A lesson can be cancelled; an extra
  (make-up) lesson can be added on any date by owner or reception.
- Each enrolled student gets one mark per lesson: present, absent, late or excused.
- Teachers can mark only their own groups, and only today's and yesterday's lessons. Owner and
  reception can mark any date.
- Settings shows the address phones should open (for example `http://192.168.1.10:8090`) and a QR code.

## 5. Money (phase 4)

All amounts are whole so'm (`i64`), never fractions.

- Every month each active enrolment gets **one monthly charge**: the group's price minus the student's
  discount. Creating charges is idempotent (one monthly charge per enrolment per month); it runs at
  startup, at midnight and when money pages open, never for future months.
- **Joining mid-month**: charge = price x (lessons from the join date to the month's end) / (lessons in
  the whole month), counting by the group's weekdays, rounded to the rounding step (default 1 000).
- **Leaving mid-month**: that month's charge is recalculated to the lessons up to the leaving date.
  If more was paid, the student has credit; the owner can record a refund.
- A **price change** affects only charges created after it.
- Pauses and one-off discounts are owner **adjustments**: an extra charge (positive or negative) with a
  reason.
- Days off do **not** change charges (they only remove lessons from attendance).
- **Balance** of an enrolment = its charges - its payments that are not cancelled. A student's debt is
  the sum over their enrolments.
- **Payments**: amount, method (cash, card, transfer), who took it, note, sequential receipt number;
  an 80 mm printable receipt. Payments are never deleted: the owner may cancel one with a reason; it
  stays visible (struck through), is left out of totals, and is written to the audit log.
- **Debtors**: students with a positive balance, months owed, parent's phone (tap to call), filter by
  group or teacher.
- **Cash today**: today's payments by method and by who took them.

## 6. Reports (phase 5)

Owner only: dashboard (today's lessons, today's cash, total debt, active / new / left students),
income by month, course, group and teacher, attendance %, students joined and left, teacher pay
(percent of collected payments of their groups, or fixed sum per lesson held). Excel (.xlsx) export of
students, debtors, payments and reports; import of students from Excel with a preview.

## 7. Program (phase 6)

- One program file. It serves `http://0.0.0.0:8090` (port changeable) so phones can reach it, and on
  the reception PC opens its own window (WebView2). Closing the window hides it to the tray; the server
  keeps running so phones keep working; Quit is in the tray menu. A second start opens the window of the
  one already running.
- Data folder: `%ProgramData%\Markaz` on Windows, `~/.local/share/markaz` on Linux (`MARKAZ_DATA_DIR`
  overrides). Database `markaz.db` (SQLite). Daily backup (keep 30), backup now / download / restore.
- Update from the admin panel: newest GitHub release, checked against `SHA256SUMS.txt`, installed silently.
- Installer: Program Files, data folder writable by Users, firewall rule for the port (Private profile
  only), optional start with Windows, data kept on uninstall.

## 8. Telegram (phase 7, later)

Bot token in Settings; long polling (no public address needed). Parents link with `/start <code>`
(code on the receipt and the student card). Messages: absence, payment received, debt reminder on day N
of the month, owner's evening summary. Messages wait in an outbox and are retried while offline.

## 9. Out of scope for version 1

Online payments (Click/Payme), SMS, a parent or student app, several branches in one database, exams
and grades, salary payouts (only the teacher pay report).
