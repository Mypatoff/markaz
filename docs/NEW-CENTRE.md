# Giving Markaz to a new centre

Everything that belongs to one centre (its name, logo, colour, website texts, courses, prices,
teachers, logins) is set **inside the program**. Nobody has to change code: you hand over
`Markaz-Setup.exe` and set it up together with the owner, in about an hour.

## 1. Install (on the reception PC)

1. Download `Markaz-Setup.exe` from the newest release:
   https://github.com/Mypatoff/markaz/releases/latest
2. Run it. The program is not code-signed, so Windows may say *"Windows protected your PC"*:
   press **More info**, then **Run anyway**.
3. Tick *"Start Markaz when Windows starts"*: the phones need the PC's Markaz to be running.
4. In Windows, set the centre's Wi-Fi to **Private** (Settings, Network, the Wi-Fi, Private).
   Markaz lets phones in on private networks only.

Closing the window keeps Markaz running; quit from the icon next to the clock. The data lives in
`C:\ProgramData\Markaz` and stays there if the program is uninstalled.

## 2. First start

The first start asks for the **centre's name**, the owner's name, **login and password**, and the
language (Uzbek, Russian or English). Write the owner's login down for them.

## 3. Follow "Getting started"

The owner's dashboard shows a **Getting started** list. Each step ticks itself when it is done:

| Step | Where |
|---|---|
| Courses and rooms | Settings > Courses, Settings > Rooms |
| Teachers (and how each is paid) | Settings > Teachers |
| Groups: course, teacher, room, days, time, monthly price | Groups > New group |
| Students, one by one ("New student") or from Excel ("Import from Excel": download its template first) | Students |
| A login for every teacher: one click, then print the slip | Settings > Teachers |
| The centre's phone and address for the website | Settings > Website |
| The centre's logo and banner photos | Settings > Website, "Logo and photos" |
| The website's own texts instead of the samples | Settings > Website, "Sections" |
| A Telegram bot for parents (optional) | Settings > Telegram |

General settings worth checking: Settings > General (currency label, rounding of part-month fees,
whether teachers may record payments on their phones).

## 4. Make the website theirs

Settings > Website, then press **Open the website** to look at it:

- **Colour**: seven colours to choose from.
- **Logo**: PNG, JPEG or WebP, up to 2 MB. A square logo with a transparent background looks best.
  It also appears at the top of every page and on login slips.
- **Banner photos 1 to 4**: photos of the centre (classrooms, students, the building) behind the
  first four slides. Wide photos work best; slides without a photo keep their drawing.
- **Texts**: a short description, "about us", address, map link, phones, opening hours, Telegram and
  Instagram links.
- **Sections**: "Why choose us" (these are the sliding banner), results, parents' reviews, questions
  and answers. One item per line as `first part | second part`. While a box is empty the site
  shows sample text; **untick "Show the sample text in sections I have not filled in yet"** before
  the site goes public, so no made-up reviews or results appear under the centre's name.
- What the site shows: live numbers, prices, teachers' names (prices and teachers are off at first).
- "Show the website to visitors" off: visitors go straight to the login page.

## 5. Logins for teachers, students and parents

- **Teachers**: Settings > Teachers, "Make a login", print the slip. Teachers open the address on the
  slip (or scan its QR code) on their phone, on the centre's Wi-Fi.
- **Students**: every new student gets a login. For students added before, press "Make logins for
  all of them" on Students. Each group's page has **Login slips**: one A4 page per group, cut out and
  hand out in class. A student or their parents see only their own timetable, attendance and payments.
- A lost slip: print it again from the student's card or the teacher's page. A password someone else
  may know: "New password".

## 6. Telegram (optional)

In Telegram, open @BotFather, send `/newbot`, and paste the token it gives into Settings > Telegram.
Parents send the code from the student's card, receipt or `/me` page to the bot. The owner can get an
evening summary with the owner code from the same tab.

## 7. Before you leave

- **Backups**: a copy is made every day (30 are kept). Settings > Program: "Make a backup now" and
  "Download". Show the owner how to copy one to a USB stick or a cloud folder now and then.
- **Forgotten owner password**: put a file named `reset-password` in `C:\ProgramData\Markaz` and
  restart Markaz (see the README).
- **Updates**: Settings > Program > "Check for updates", then "Install the update".

## Changing the product itself (for you, not for a centre)

Only if you sell it under another name or icon:

- the name "Markaz": `installer/Markaz.iss` (`AppName`), `setup.title` and `tray.open` in
  `i18n/*.json`, `templates/restarting.html`, `src/tray.rs`, `src/desktop.rs`;
- the icon: `assets/icon.ico` (Windows) and `static/icon.svg` (pages, when a centre has no logo);
- where updates come from: `REPO` in `src/update.rs` (a GitHub `owner/repository` with releases).
