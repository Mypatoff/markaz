# Markaz - specification

Markaz (working name) manages a private learning centre (o'quv markaz): students, groups, teachers,
the weekly timetable, attendance and monthly fees. It runs on one PC at reception; teachers use it from
their phones over the centre's Wi-Fi. It works without the internet.

## 0. The centre's website

- The program's address (`/`) is the centre's public website: its name and a short description, an
  "about us" text, the courses with their groups' days and times, live numbers (students in groups,
  courses, groups, teachers), the address with an "Open in the map" link, phone numbers (tap to call),
  opening hours, and Telegram / Instagram links. It never shows students' names.
- The owner writes it on Settings > Website and chooses what it shows. Prices and teachers' names are
  off until the owner turns them on. Links must be `https://`. The site can be hidden: visitors who are
  not logged in then go to the login page.
- Its top-right button is "Login" for visitors, "Dashboard" (`/dashboard`, the start page of the desk)
  for the owner and reception, and "My lessons" (`/t`) for teachers. Logging in takes the owner and
  reception to the dashboard.
- Before the first-run setup, `/` leads to the setup.
- More sections, written by the owner one item per line as `first part | second part`: "Why choose us"
  (title | text), "Our results" (number | what), "What parents say" (name | words) and "Questions and
  answers" (question | answer, opened by a tap), plus a "Come to a free trial lesson" band with the call
  and Telegram buttons. At most 8 items each.
- **Sample text**: while a section is empty and "Show the sample text" is ticked (the default), the site
  shows believable sample text there, in the visitor's language, so a new centre's site looks finished;
  the centre replaces it with its own. Unticking hides every section the owner has not filled in. The
  sample text is shown greyed in the empty boxes of the Website tab.
- **The banner**: the top of the site is a slideshow of the "Why choose us" items, one per slide, each
  with its own colour and picture. It moves to the next slide every 6 seconds (the bars under it fill up
  like a timer), waits while the mouse is over it and then goes on, and has arrows, a pause button,
  clickable bars and swiping on phones. It does not move by itself when the device asks for less motion,
  and without JavaScript the first slide stays. With no items it is one slide with the centre's name.
- The live numbers hide any that are 0, so a new centre does not show "0 students".
- The site has its own look (`static/site.css`, `static/site.js`), separate from the desk's screens.
- **Each centre's own look** (Settings > Website, owner): the website's **colour** (seven colours,
  `store::website::BRANDS`, each a `brand-*` class in site.css; teal at first), the centre's **logo**
  (on the website, at the top of every page, as the browser tab's icon and on login slips; the
  program's icon while there is none) and **banner photos** 1 to 4 (behind the first four slides,
  darkened on the text side; slides without one keep their drawing). Pictures are PNG, JPEG or WebP
  (known by their first bytes, never by the browser's word; SVG is refused because it can carry
  scripts), at most 2 MB, kept in the database (`images`) so backups include them, and served at
  `/images/<name>?v=<when changed>` to anyone.

## 1. Users and roles

| Role | Where | Can do |
|---|---|---|
| Owner | reception PC (or any PC/phone on the LAN) | everything: settings, users, prices, reports, teacher pay, cancelling payments, backups |
| Reception | reception PC | students and enrolments (without discounts), attendance, taking payments; sees groups and the timetable. No settings, prices, discounts, group changes, reports or cancelling payments |
| Teacher | phone, pages under `/t` | today's lessons, attendance of **their own groups only**, for today and yesterday; their own students' names, absences this month and (if the owner allows) what they owe, and recording their payments |
| Student | phone, page `/me` | the student (or their parents) sees **only their own** groups and times, this month's attendance, what is owed and the latest payments |

- The first start shows **Create owner account** (centre name, owner name, login, password, language).
  Until an owner exists every page leads there; afterwards that page is gone.
- Login is by login name + password. A session lasts 30 days (teachers should not log in every day).
  Logging out ends that session only.
- After 5 wrong passwords for one login within 15 minutes, that login must wait 1 minute.
- Passwords are stored as argon2id hashes. Session tokens are random (32 bytes); the database keeps
  only their SHA-256, so a copied database does not give working sessions.
- **Made-up logins.** The program makes logins for teachers and students so nobody has to invent one:
  - the login comes from the name (`Dilnoza Karimova` gives `dilnoza.k`, then `dilnoza.k2`...;
    Cyrillic is written in Latin letters), the password is a word and six digits (`kitob-482913`);
  - a teacher's login is made with one click on Settings > Teachers (or the teacher's page);
  - every new student gets one when added or imported; "Make logins for all of them" on Students
    covers students added before; a student's card can make one, give a new password, or turn it off;
  - a **slip** (centre, name, login, password, the login page's address and its QR code) prints on A4,
    two across, to cut out: one person's from their card or page, a whole group's from the group page.
- A made-up password is **kept readable** (`users.starter_password`) so a lost slip can be printed
  again. It protects nothing the staff cannot see anyway, so it is not hashed (that also keeps "logins
  for everyone" fast); it is checked as text in about the time a hash check takes. When the person
  picks their own password on My account it is hashed as usual and the readable one is deleted; from
  then on "New password" (which logs them out everywhere) is the only way back to a slip.
- A student's login works only while the student is not archived (restoring brings it back). Student
  logins are not on the Users tab.
- Every form that changes something is a POST. A POST whose `Origin` (or `Referer`) names another
  site is refused (403).
- Plain HTTP on the local network is an accepted trade-off (same as ClubControl): the app is meant for
  a private Wi-Fi; the Windows firewall rule allows the port on the Private network profile only.
- Password reset (phase 6): a file named `reset-password` in the data folder at startup lets the owner
  set a new password, then the file is deleted.
- Important actions are written to the audit log (who, what, when): setup, logins, logouts, settings,
  password changes, and later payments, cancellations, adjustments.

## 2. Languages

Uzbek (Latin, default), Russian, English. The language is chosen per user (saved with the user, changed
on My account) and, before logging in, per browser (cookie; UZ / RU / EN buttons in the top bar). The
centre's default language is set in Settings.

## 3. Centre setup (phase 2)

- **Courses**: name, default monthly price.
- **Rooms**: name, capacity.
- **Teachers**: name, phone, pay rule (percent of collected payments of their groups, or a fixed sum
  per lesson held), optional login (role Teacher). The teacher's page lists their active groups and
  can **give the teacher another group** (it moves only if the teacher is free at its times: the same
  conflict check as the group form).
- **Groups**: name, course, teacher, room, monthly price (starts as the course's default), weekdays
  (for example Mon/Wed/Fri), start time, length in minutes, start date, optional end date, status
  (active / finished).
- Courses, rooms, teachers, users and groups (all of which carry prices or pay) are set up by the owner.
  Courses, rooms and teachers are switched off ("not used") instead of deleted.
- **Conflict check**: a group cannot be saved if the same room or the same teacher already has an active
  group at an overlapping time on the same weekday (in overlapping date ranges). A lesson ending at 10:00
  and one starting at 10:00 do not clash. A lesson must end before midnight.
- **Students**: full name, phone, parent's name, parent's phone, note; archived instead of deleted.
  Search finds a part of the name (any letter case, also Cyrillic), the parent's name, or phone digits.
- **Enrolment**: `joined_on` is the student's first day in the group, `left_on` their last day (empty
  while still in it). Joining needs an active group, a date within the group's dates, a student who is
  not archived, and not being in that group already.
- **Moving** to another group from day D: the old group's last day becomes D - 1 and the new group's
  first day is D. Leaving: the last day may be at the earliest the day before the first day.
- **Archiving** a student ends every group they are still in (today, or for a group they had not
  started yet, the day before they would have). Restoring does not put them back into groups.
- **Discount** (owner only), per student per group: a percent (0-100) or a fixed sum per month, not more
  than the group's price.
- **Users** (owner): reception and teacher logins (a teacher login belongs to one teacher). Turning a user
  off logs them out everywhere; the owner can set a new password for anyone but themselves.
- **Weekly timetable**: one column per weekday (Sunday only when used) with the active groups by start
  time, filterable by room or teacher.
- **Daily backup**: at startup and then hourly the program makes the day's copy of the database
  (`backups/markaz-YYYY-MM-DD.db` in the data folder) if it does not exist yet; the newest 30 are kept.

## 4. Attendance (phase 3)

- A group has a lesson on a date when it is active, that weekday is one of its weekdays, the date is
  within the group's start..end dates, and the date is not a centre **day off** (Settings > Days off,
  owner only; for example Navruz).
- A lesson row is made when its attendance is first saved, when it is marked "not held", or for an
  extra (make-up) lesson. It keeps the group's time of that moment, so a later timetable change does not
  rewrite the past. One lesson per group per day.
- **Attendance** (desk menu): the lessons of one day (today, or any day picked), each with its state:
  not marked, "came/students" (for example 12/14), or not held.
- **Marking**: each student who is in the group that day gets one mark: present, absent, late or excused
  (a "Mark everyone present" button fills the rest). Saving again replaces marks. Marks are only taken for
  students who are in the group that day.
- **Not held** (desk): a lesson can be marked as not held and back; a not-held lesson cannot be marked.
- **Make-up lesson** (desk, on the group's page): a lesson on a day the group does not normally meet.
- **Who**: the owner and reception can mark any day. A teacher can open and mark only their own groups'
  lessons, and only today's and yesterday's; they cannot mark lessons as not held.
- **Month grid** (group page): one row per student, one column per lesson of the month, a letter per
  mark (`+` present, and per language: absent/late/excused), "not held" columns, and each student's share
  of marked lessons they came to (present or late).
- **Student card**: totals of each mark over all lessons held, and the 10 latest marks.
- **Teachers' phones** (`/t`): today's and yesterday's lessons of their groups, and My groups (names of
  their students only, no phone numbers, no money).
- Settings shows the address phones should open (for example `http://192.168.1.10:8090`) and its QR code.

## 5. Money (phase 4)

All amounts are whole so'm (`i64`), never fractions. The rules are in `src/billing.rs` (with tests).

- **Monthly charge**: every month each enrolment gets one charge, from the month the student joined up
  to the current month (never later months). It is made when a student is added to a group, when money
  pages open, at startup and every hour, so a new month starts on its own. Making charges is idempotent.
- **Amount**: the group's monthly price minus the student's discount (percent, or a fixed sum, never
  below 0). If the student is in the group for only part of the month (joined or left during it, or the
  group starts or ends during it): price x (lessons they are in the group for) / (all lessons of the month),
  counting by the group's weekdays, rounded to the rounding step (Settings: 1, 100, 500, 1 000 or 5 000;
  default 1 000; halves round up). A month with no lessons for the student has no charge.
- Days off do **not** change charges (they only remove lessons from attendance).
- **Leaving / moving / archiving**: the charges from the month of the last day on are recalculated with
  the price each charge was made with; a charge that becomes 0 is removed. More paid than owed is credit.
- **A new discount** recalculates the current month (and later) with today's price; earlier months stay.
- **A group's price change** affects only charges made after it.
- **Adjustments** (owner): a sum added to (or, with `-`, taken off) the current month of a student's
  group, with a reason (a pause, a one-off discount, a book...).
- **Balance** of an enrolment = its charges - its payments that are not cancelled. A student's debt is
  the sum over their enrolments. Payments cover the oldest months first ("months owed").
- **Payments** (owner and reception): for one of the student's groups; sum, method (cash, card, transfer),
  optional note; who took it and when are kept; a receipt number counting up from 1. Paying more than owed
  is allowed (paid ahead). After saving, an 80 mm receipt opens with a Print button.
- **Teachers' payments** (Settings > General, "Teachers can record payments on their phones", on by
  default): on My groups a teacher sees what each of their students owes and this month's absences,
  and a "Paid" form (sum filled in with the debt, method). Only for a student in one of their own
  groups now, at most 10 000 000 at once (a slip of the finger is caught; the desk has no limit). It is
  an ordinary payment taken by the teacher: receipt number, Telegram message, audit log, Money > Cash
  under the teacher's name, cancelled by the owner like any other. The teacher's pages show "You took
  today" to hand over to the desk. Turned off, teachers see no money at all.
- **Cancelling** (owner only, with a reason): the payment stays on the lists, struck through, and no
  longer counts. Payments are never deleted. Written to the audit log.
- **Refund** (owner only): gives back at most what was paid ahead in a group; it is a payment with a
  negative sum and its own receipt.
- **Money > Cash**: one day's payments (today, or any day picked), the total, by method and by who took
  them (for handing over a shift); cancelled ones shown struck through.
- **Money > Debtors**: students who owe, the biggest debt first, with months owed, their groups, their
  and their parent's phone (tap to call); filter by group or teacher; the total owed.
- The student card shows the debt (or credit), each group's balance, and every charge and payment in
  date order with the balance after it. The student list shows each student's debt.

## 6. Dashboard, reports and Excel (phase 5)

- **Start page** (owner and reception): today's lessons (how many marked), today's cash, the total owed
  and the biggest debtors (tap to call), students in groups today with this month's new and left. The
  owner also sees this month's income.
- **Getting started** (owner): a list of what a new centre sets up, each step ticked by itself when
  done: courses and rooms, teachers, groups, students, a login for every teacher, the website's phone
  or address, the logo, the website's own texts (or sample text turned off), and a Telegram bot
  (optional). It goes away when every step but the optional one is done, or when the owner hides it.
  The hand-over guide for a new centre is `docs/NEW-CENTRE.md`.
- **Reports** (owner only), for one month (arrows or a month picker):
  - **Income**: what was paid (cancelled payments left out, refunds taken off) in total, by method, by
    course, teacher and group, what was charged for the month, and a 12-month chart (one bar per month,
    with a hover title, values on the picked month and the highest month, and the same numbers as a table).
  - **Teacher pay**: per teacher, by their pay rule: percent x what their groups paid that month (never
    below 0), or a sum x the lessons held (not cancelled, with marks). A group counts for the teacher
    it has now.
  - **Attendance**: per group, lessons held and not held, absences, and the share of marks where the
    student came (present or late).
  - **Students**: students in groups at the end of the month; new students (their first group started
    that month); students who left the centre (their last group ended that month); and every joining and
    leaving of a group.
- **Excel** (owner only): the month's four reports in one workbook; every student with groups and debt;
  the debtors; every payment of a month.
- **Import students from Excel** (owner): a template to fill (full name, phone, parent's name, parent's
  phone, group, first day; the first row is the headers), an upload, then a preview where each row is OK or
  shows its problems (no name, a bad phone number, a group that is not an active group's name, a date
  that is not a date or is outside the group's dates, the same name and phone as a student already there
  or as an earlier row). Nothing is saved until the owner confirms; the good rows are checked again
  then. Students with a group are put into it from their first day (today if empty). At most 2000 rows
  and 5 MB per file.

## 7. Program (phase 6)

- One program file, `markaz.exe`. It serves `http://0.0.0.0:8090` (`MARKAZ_PORT` changes it) so phones
  can reach it, and on the reception PC opens its window: Microsoft Edge in app mode (a window without an
  address bar; Edge comes with Windows 10 and 11), or the default browser if Edge is missing.
- On Windows it has no console and lives in the **tray** (next to the clock): a click opens the window;
  the menu has Open and Quit. Closing the window keeps the program running, so phones keep working.
- **One copy**: a second start finds the running program (its `/health` page answers `markaz <version>`)
  and only opens its window.
- If the program cannot start (for example the port is used by another program), Windows shows a
  message box with the reason. Everything is also written to `markaz.log` in the data folder (started
  again at 5 MB, the old one kept as `markaz.log.old`).
- Data folder: `%ProgramData%\Markaz` on Windows, `~/.local/share/markaz` on Linux (`MARKAZ_DATA_DIR`
  overrides). Database `markaz.db` (SQLite).
- **Backups** (Settings > Program, owner): a copy every day by itself (newest 30 kept); make one now;
  download any; add one from another PC (it must be a Markaz database of this version or older);
  restore one, after ticking a confirmation: a copy of today's data is made first (`...-before-restore`),
  then the program restarts with the backup.
- **Forgotten owner password**: a file named `reset-password` in the data folder, then a restart. A
  password on its first line (6+ characters) becomes the owner's; an empty file makes a new one, written
  to `new-owner-password.txt` there. All the owner's sessions end; the file is deleted.
- **Update** (Settings > Program, owner, Windows): "Check for updates" reads which version GitHub's
  latest release is (from the `releases/latest` link, not GitHub's API, whose anonymous limit is often
  used up on shared internet). "Install the update" downloads `Markaz-Setup.exe`, checks it against the
  release's `SHA256SUMS.txt` (a wrong file is never run), runs it silently and closes the program; the
  installer replaces it and starts it again. The data folder is not touched.
- **Installer** (`Markaz-Setup.exe`, Inno Setup): the program in Program Files; the data folder created
  writable by all users of the PC; a firewall rule for TCP 8090 on Private networks only; optional
  desktop icon and start with Windows; uninstalling keeps the data.
- **Releases**: pushing a tag `vX.Y.Z` (equal to Cargo.toml's version) builds and publishes the installer,
  the program and `SHA256SUMS.txt`; a manual run of the Release workflow builds them without publishing.

## 8. Telegram (phase 7)

- The centre makes its own bot with @BotFather and pastes the token in Settings > Telegram (owner).
  "Check the token" asks Telegram who the bot is (and learns its @name). The token is kept only in the
  database on the reception PC; the page never shows it again. Messages go out only while "Send
  messages" is ticked.
- The bot uses long polling, so the centre needs no public address. Texts are in the centre's default
  language, plain text.
- **Parents link** a Telegram chat to a student by sending `/start <code>` to the bot (or opening
  `https://t.me/<bot>?start=<code>`, also shown as a QR code). The 6-character code is on the student card
  and on every receipt (letters and digits that cannot be mixed up; any letter case). A chat can follow
  several children, a child can have several chats. `/stop` stops all messages to that chat; staff can
  stop all messages about a student on the student card.
- **Messages** (each can be switched off):
  - a child marked absent: once per lesson, however often the attendance is saved;
  - a payment taken (not refunds): the sum, the receipt number and what is still owed;
  - a debt reminder on a day of the month (1-28, or none), not before 10:00, once per month;
  - the owner's evening summary at a chosen hour (or none), once per day, after the owner linked their
    own chat with the owner code shown on the tab: the day's cash and payments, lessons marked, absences
    and the total owed.
- **Outbox**: every message is saved first and sent within seconds while there is internet; one that
  fails is tried again later (waiting longer each time, at most 20 tries). If Telegram refuses a chat for
  good (the parent blocked the bot), that chat is unlinked. The tab shows how many messages wait, how
  many were sent and the last problem.

## 9. Out of scope for version 1

Online payments (Click/Payme), SMS, a parent or student app, several branches in one database, exams
and grades, salary payouts (only the teacher pay report).
