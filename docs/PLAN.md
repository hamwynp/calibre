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

## v0.2
- [x] Event details card: place, video call, notes, guests, RSVP; colors, busy / free, reminders in the form
- [x] Reminder notifications; tray icon with the next event; close to tray; one instance only
- [x] System-wide quick-add shortcut (X11, macOS, Windows; not on Wayland)
- [x] Search (`/`): cached events at once, Google for the rest
- [x] Quick add (`A`) with natural-language dates, times, lengths, `#calendar` and repeats
- [x] Drag events to move (across days) or resize; repeating ones ask this one / the series
- [x] Events of 24 hours or more shown in the all-day strip
- [x] Offline change queue; incremental sync (`updatedMin`) with a full refresh every 15 min
- [x] Sign-in in the OS keychain (file fallback); a content security policy
- [x] Signed auto-update from GitHub releases; CI builds update files on tags

## Next
- Drag all-day events between days; drag in the month view
- Snooze / open-the-event from a notification
- A built-in Google OAuth client for releases (needs a verified Google Cloud project)
- More providers behind `CalendarProvider` (CalDAV, Outlook)

## Open decisions
- UI stack: decided - Tauri + TypeScript
- Where tokens are stored: decided - OS keychain, owner-only file as fallback
