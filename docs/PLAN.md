# Plan

## v0.1 - "the dashboard, as its own app"
- [x] Week grid (Mon-Sun, 24h) with a "now" line
- [x] All-day strip at the top of the scroll area
- [x] Lane-packed overlapping events
- [x] `h`/`l` change week (jumps to 12am), `t` today, `j`/`k` scroll
- [x] Recurring events (daily / weekdays / weekly / monthly / yearly, until or N times)
- [x] `Ctrl+/` help for each screen
- [x] Google sync: calendars, events, create incl. repeats
- [x] Built-in Google sign-in (OAuth loopback + PKCE), sign-out; setup in docs/GOOGLE_SETUP.md
- [x] `a` add-event form: title, date, start, length, calendar dropdown, repeat
- [x] Draft saved to disk until the event is added

## Done since v0.1
- [x] Day view (`d`), month view (`m`) with Shamsi dates and task balls, list view (`s`)
- [x] Taskwarrior tasks in the strip, grid, month and list
- [x] Edit, duplicate, move and delete events (one occurrence or the whole series)
- [x] Click / drag to create, right-click menu, Tab cursor over events, go to date (`g`)
- [x] Settings: dark / light / system theme, week start, 24-hour clock, Shamsi, sidebar
- [x] Header toolbar (navigation, view switcher, new event); time grid fills the window
- [x] Shortcuts work on non-Latin keyboard layouts

## Next
- Reminders and desktop notifications
- Event details: location, description, guests, video link; a read-only details popover
- Search (`/`) across cached events
- Offline change queue: create / edit / delete while offline, sync later
- Drag to move / resize events on the grid
- Incremental sync with Google's `syncToken` instead of refetching the window

## Later
- Store the sign-in in the OS keychain instead of a file
- Natural-language quick add ("lunch with Sam fri 1pm")
- Published, signed installers; auto-update
- More providers behind `CalendarProvider` (CalDAV, Outlook)

## Open decisions
- UI stack: decided - Tauri + TypeScript
- Where tokens are stored: an owner-only file for now; OS keychain later
