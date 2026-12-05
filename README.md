<div align="center">

# calibre

**A fast, keyboard-first Google Calendar app for Linux, macOS and Windows.**

Vim-style keys, a clean dark (or light) look, offline cache, Shamsi dates and Taskwarrior tasks,
in a small native app instead of a browser tab.

[![build](https://github.com/hamwynp/calibre/actions/workflows/release.yml/badge.svg)](https://github.com/hamwynp/calibre/actions/workflows/release.yml)
[![license: MIT](https://img.shields.io/badge/license-MIT-a2cffe.svg)](LICENSE)
![platforms](https://img.shields.io/badge/platforms-Linux%20%C2%B7%20macOS%20%C2%B7%20Windows-8bd5ca.svg)
![status](https://img.shields.io/badge/status-early%20prototype-eed49f.svg)

![calibre week view](docs/screenshots/week.png)

</div>

## Why

Google Calendar in a browser is slow to open, mouse-heavy, and gone when the network is.
calibre is a native window that opens instantly from cache, is driven almost entirely
from the keyboard, and talks to the Google Calendar API directly, with no server in between.

## Features

- **Four views**: week, day, month and an "Upcoming" list, with a mini calendar and a
  per-calendar show/hide sidebar.
- **Keyboard first**: `h`/`l` to move, `t` for today, `a` to add, `Tab` through events,
  `e`/`y`/`x` to edit, duplicate or delete, `g` to jump to a date. `Ctrl+/` shows every
  shortcut for the screen you're on. Shortcuts keep working on non-Latin keyboard layouts.
- **Mouse friendly too**: click or drag an empty slot to create an event, drag an event to move
  it (or its bottom edge to resize it), click it for its details, right-click for a menu.
- **Quick add** (`A`): type `lunch with Sam fri 1pm for 2h #personal every week` and see how it
  was understood before you press Enter. **Search** (`/`) by title, place or notes.
- **Event details**: place (opens in maps), video call link (`j` joins), notes, guests and their
  answers, and RSVP yes / no / maybe. Colors, busy / free and reminders in the form.
- **Reminders** as desktop notifications, a **tray icon** showing your next event, and closing the
  window keeps calibre running there. A system-wide shortcut (`Ctrl+Alt+C`) opens quick add.
- **Real two-way Google sync**: all your calendars, create / edit / move / delete, repeating
  events (this one or the whole series), and time zones kept intact on edit.
- **Offline-friendly**: calendars and events are cached, so the app opens immediately and still
  shows your week without a connection. Changes made offline are queued and sent when you're
  back; only what changed since the last sync is fetched.
- **Shamsi (Jalali) dates** alongside Gregorian ones, and weeks starting on Saturday, Sunday or Monday.
- **[Taskwarrior](https://taskwarrior.org) tasks** (if `task` is installed) in the all-day strip,
  on the grid, and as priority dots in the month and list views.
- **Themes**: dark, light, or follow the system. 12 or 24-hour clock.
- **Private by design**: your sign-in token stays on your machine, in the OS keychain (or an
  owner-only file where there is none), and requests go straight to Google.
- **Updates itself** from GitHub releases (signed).

<table>
  <tr>
    <td><img src="docs/screenshots/month.png" alt="Month view"></td>
    <td><img src="docs/screenshots/list.png" alt="Upcoming list view"></td>
  </tr>
  <tr>
    <td align="center">Month view</td>
    <td align="center">Upcoming list</td>
  </tr>
  <tr>
    <td colspan="2"><img src="docs/screenshots/light.png" alt="Light theme"></td>
  </tr>
  <tr>
    <td colspan="2" align="center">Light theme</td>
  </tr>
</table>

## Getting started

Installers for Linux, macOS and Windows are on the [releases page](https://github.com/hamwynp/calibre/releases)
when one is published; installed apps update themselves. Or build it from source (a few minutes the first time):

**Requirements:** Node 22.12+, Rust 1.88+, on Linux also `libdbus-1-dev` and `libayatana-appindicator3-dev`,, and
[Tauri's system dependencies](https://tauri.app/start/prerequisites/) for your OS.

```sh
git clone https://github.com/hamwynp/calibre.git
cd calibre
npm install
npm run tauri dev      # run the desktop app
```

To try the interface without a Google account, run `npm run dev` and open
<http://127.0.0.1:1420>. It runs on built-in demo data.

### Connect Google Calendar

calibre needs an OAuth client of your own (a one-time, five-minute setup in the Google Cloud
console). Follow **[docs/GOOGLE_SETUP.md](docs/GOOGLE_SETUP.md)**, then press
**Sign in with Google** in the app. If Google is blocked on your network, turn your VPN on.

### Install it (Linux)

```sh
scripts/install-local.sh   # builds, then installs to ~/.local/bin with a desktop entry and icon
```

On any OS, `npm run tauri build` makes installers (`.deb`/`.rpm`/AppImage, `.dmg`, `.msi`)
under `src-tauri/target/release/bundle/`. Pushing a `v*` tag builds all three platforms in CI
and drafts a GitHub release with signed update files; publishing it ships the update.

## Keyboard shortcuts

Press `Ctrl+/` anywhere in the app for the full list for that screen.

| Everywhere | |
| --- | --- |
| `w` `d` `m` `s` | Week, day, month, list (schedule) view |
| `h` / `l` (or `←` / `→`) | Previous / next week, day or month |
| `t` | Today |
| `a` | Add an event |
| `A` | Quick add from one line |
| `/` | Search events |
| `g` | Go to a date (`2026-12-08`, `12-08`, `15`, `+30`, `-7`, `tomorrow`) |
| `v` | Choose which calendars are shown |
| `b` | Show / hide the sidebar |
| `r` | Refresh from Google now |
| `Ctrl+I` | Settings: theme, week start, clock, Shamsi dates, sidebar, notifications, tray, global shortcut |
| `Ctrl+/` | Shortcuts for this screen |

| Week, day and month | |
| --- | --- |
| `Tab` / `Shift+Tab` | Select the next / previous event |
| `Space` or `o` | Show its details (`j` join call, `a` / `n` / `m` answer, `g` open in Google) |
| `e` or `Enter` | Edit the selected event |
| `y` | Duplicate it |
| `x` or `Delete` | Delete it (asks first; for repeating events, this one or the series) |
| `j` / `k`, `J` / `K` | Scroll, or jump to the bottom / top (week and day) |
| `-` / `=`, `0` | Zoom the time grid out / in, reset |
| arrows, `H` / `L`, `Enter` | Move the selected day, open it (month) |

| List | |
| --- | --- |
| `j` / `k` | Move |
| `Space` | Select (multi-select) |
| `x` or `d`, `u` | Dismiss the selected rows, undo |
| `Enter` | Open the day in Google Calendar |

### The add / edit form

Fields accept quick formats: **Date** `2026-12-08` · `12-08` · `+3` · `tomorrow`;
**Start** `14:30` · `2:30pm` (blank = all day); **Length** `90` · `45m` · `1h30`
(days for all-day events); **Until** a date, `10x` for ten times, or blank for forever.
New events are saved as a draft until they're added (`Ctrl+L` clears it).

## How it works

calibre is a [Tauri 2](https://tauri.app) app: a small Rust core and a TypeScript UI
(Vite, no framework) rendered by the system's own web view, so the app is under 10 MB
rather than a bundled browser.

```
src/                 TypeScript UI
  main.ts            app state, keyboard, view switching
  grid.ts month.ts list.ts sidebar.ts    the views
  form.ts            add / edit / duplicate form
  google.ts          Google provider: cache, background refresh, optimistic edits
  demo.ts            offline demo provider (used in a plain browser)
  dates.ts recurrence.ts jalali.ts       dates, repeat rules, Shamsi calendar
src-tauri/src/
  google.rs          OAuth sign-in (loopback + PKCE) and Google Calendar REST calls
  tasks.rs           Taskwarrior export
tests/               Vitest suites (Rust tests live next to the code)
```

The UI talks to calendars through a `CalendarProvider` interface (`src/types.ts`), so other
backends (CalDAV, Outlook...) can be added beside Google.

## Development

```sh
npm test               # frontend tests (Vitest)
npm run build          # type-check and build the UI (the Rust build embeds it)
cd src-tauri && cargo clippy --all-targets -- -D warnings && cargo test
```

CI runs the same checks on every push, then builds on Linux, macOS and Windows.
`scripts/build.sh` makes a quick optimized build in `releases/`, stamped with the git hash
(shown at the bottom of the `Ctrl+/` help).

In the browser demo, `?view=month` (or `week`, `day`, `list`) and `?theme=light` open a given
view or theme, which is handy for screenshots.

## Roadmap

See **[docs/PLAN.md](docs/PLAN.md)**.

## Website

The homepage and privacy policy ([hamwynp.github.io/calibre](https://hamwynp.github.io/calibre/)) are in
`docs/site/`. Getting the Google client verified: [docs/VERIFICATION.md](docs/VERIFICATION.md).

## Contributing

Issues and pull requests are welcome. Please run the checks above before opening a PR, and keep
the keyboard-first feel: every new action should have a key and show up in the `Ctrl+/` help.

## License

[MIT](LICENSE)
