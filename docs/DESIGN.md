# Listastic design

Listastic (`cosmic-ext-listastic`, display name in `APP_NAME`) is a to-do and reminder app for the
COSMIC desktop, in the style of macOS Reminders.

## Scope of the first version

Smart lists (Today, Scheduled, All, Flagged, Completed) with counts; lists grouped by account with colors; rows with a
check circle, priority marks, due, repeat, list, subtask progress and flag; a detail pane (title, notes, date, time,
notify, repeat, flag, priority, list, section, subtasks); quick add with plain-language parsing.

## Dialogs and fields

Escape closes the top thing only, Enter presses the main button, and focus returns to where it was. A dialog takes
every key. Nothing under the pointer moves: the date and time rows keep room for their buttons, and what cannot be
read is said on the label's line. A typed date or time is read after a pause, on Enter and on leaving the field; a
time with no date is today's. Repeat rules are named by `reminders_core::meaning`; list colors are
`reminders_core::colors`. The small month is `mini-month` and its card `anchored`, both from `vendor/cosmic-ext-eds`.

## Data

Tasks are VTODO files. `reminders-core::ical` reads and writes the CalDAV properties other apps use (PRIORITY 1/5/9,
RELATED-TO for the parent, CATEGORIES, X-PINNED for the flag, X-APPLE-SORT-ORDER, X-OC-HIDESUBTASKS, VALARM) and our
own `X-COSMIC-LISTASTIC-SECTION`. Every other property and component is kept and written back unchanged. Times a
task writes are floating local time. A due time with a zone (`TZID` or `Z`) is shown in local time and goes back to the
file in its own zone. STATUS (including CANCELLED and IN-PROCESS) and PERCENT-COMPLETE are kept as read; only checking
a task off or reopening it changes them, and a cancelled task is in no list. A save keeps the task's alarm as it was
and moves only its trigger.

A repeating task moves its due (and DTSTART) to the next occurrence when checked off, and finishes when COUNT runs out
or UNTIL has passed. Daily, weekly (with days), monthly (day of month, or a weekday such as the second Tuesday) and
yearly rules are followed; any other rule reads "Custom" and finishes the task when checked off. Month ends return to
their day (the 31st after a 28th) by remembering it in `X-COSMIC-LISTASTIC-ANCHOR-DAY`. A changed single occurrence
of a series is not shown as its own row; EDS keeps it as it is.

A reminder made in such a list while EDS is offline gets another UID when the server takes it. Until then its
list, title and date are written down in `eds-extras.waiting`, and its kept fields move to the one new task that has
all three; with more than one candidate nothing moves (`reminders_core::waiting`).

A time kept for a reminder in a list that stores dates only is shown while the list has the same date. It is dropped
when the person clears it or changes the date, not by an edit of something else while the list has another date; a
task that repeats by itself takes a time not shown along to its new date.

An edit writes only the fields the person changed (`Extras::strip_change`), so it keeps what Calendar or an
exchange wrote since the window read the task. The open window looks at the file each second and puts changed
fields on its tasks without reading EDS.

An extras file holds a random id of its own, in a block under the UID `extras-file` that older programs keep.
Sharing trusts its record of the last exchange only with the file it was made with, so a lost file that was
written anew deletes nothing, while entries taken out of a file are deleted everywhere.

A list that stores no repeat (Google Tasks) has its repeats kept in `eds-extras.txt`. A task made in these apps
moves its own due when checked off. A repeat set on any other task, open or finished, makes a **followed series**: a
record on this computer, shown as one task (its entry) on the next date. A copy of the task read from the list (same
list and title) wins over the entry: a finished one moves the series past its date, an open one is shown in its place.
Nothing of a series is written to the server.

Google does not say that a task repeats. Checking off a dated task in such a list, with no repeat known here, puts up
a notice with Undo. When the finished copies of its title and list have a steady rhythm of due dates
(`reminders_core::rhythm`), it asks whether the task repeats, and Yes does what choosing Repeat by hand does.
Otherwise it offers "Repeat…", which opens the details at that row. A question closed or left to run out twice is not
asked again for that title and list. The notice is the app's own card, as a toast holds one button. Titles are the
same when their words are, whatever the case and spaces. An open, dated copy with no time of day or notify time of its own is
shown with the series'; those are not its own, and changing either on a copy changes the series. The entry has a title, date, time, repeat and notify time, so the details
offer nothing else, and it cannot be moved or nested; checking it off moves the series to its next date, and deleting it
or choosing Never ends the series. The window looks at the file once a second, so what Calendar changes shows without a
restart.

A reminder in a read-only list cannot be edited, checked off, deleted or moved.

`TaskStore` is the one interface the window uses. M1 has `MemoryStore` (demo, tests) and `FileStore`
(`<data dir>/<list>/<uid>.ics` plus `list.meta`). `EdsStore` is another
`TaskStore`, over Evolution Data Server.

## Recently deleted

Evolution Data Server and the online services delete for good, so the app keeps what it deletes in
`recently-deleted.json` in its data folder, readable by its owner only, for 30 days: one entry for a reminder with
its subtasks. The entry is written before the delete is sent, and nothing is deleted when it cannot be. It leaves
when the store has the reminder again, by Restore or Undo. A file that does not read is set aside. It is this
computer's alone, and search, smart lists, counts, alerts and other apps never read it.

## Window

Sidebar of smart-list tiles and lists; the middle pane groups rows into sections (Overdue, Morning, Afternoon,
Tonight, Anytime in Today; Overdue and then one per day in Scheduled; the list's own sections in a list); the detail pane opens when a
row is selected. Quick add is a field with chips under it that show what was recognized and where it will be saved.
A list that cannot store a field says so before Enter.

A window libcosmic calls condensed shows the sidebar or the list, not both. Sections can be renamed and
deleted, stay folded across restarts, and take dragged rows; a row dragged onto a sidebar list moves there.

All colors and sizes come from the COSMIC theme; list colors are data. The window follows dark and light.

## Store access

The window never calls the store. `worker::Worker` owns it on its own thread. A change updates the window's copy of
the lists at once and queues the write; a write that fails comes back with a snapshot of what the store holds, which
replaces the window's copy, and a toast says the save failed. Reads after a change by another program (EDS) are
snapshots asked of the same thread.

## Starting

A list on a server answers only after connecting to it, which can take many seconds, so the window does not wait.

- The store thread opens EDS after the window exists. It learns the lists, then each list is read and shown on its
  own. The demo and `--files` are read before the window.
- A copy of what was shown (every list, open tasks) is kept in `$XDG_CACHE_HOME/<app id>/shown.json`, readable by
  the user alone, written off the window's thread once the lists have been quiet for half a second.
- The next start draws the copy at once. A missing, broken or other-format copy is ignored, and so is a list in it
  read more than 14 days ago. A list that is gone leaves when the lists are known.
- A list that has not been read takes no changes: its controls do nothing and nothing says why. A quick-add text for
  it stays in the field. A list whose read fails stays that way until a try succeeds.
- A read that began before a write to its list is dropped and the list is read again.
- A spinner beside New shows once loading has lasted 300 ms, until every list has answered or failed.
- EDS holds back the whole of a list it has not held before until the last page of it has come from the server
  (about 21 requests for 1,400 tasks on CalDAV), so there is nothing to show of it earlier. A read waits up to 3 minutes.
- Without EDS the lists are the files, whatever the copy holds.
- Alerts, the due window and the command line read EDS itself, never the copy.

## Default list

Quick add saves a reminder with no `#list` into the list on screen. In a smart list, in search results or in a
read-only list it uses the default list, as `--add` and Sextant always do. The quick-add field shows which list
it is. A `#list` in the text wins everywhere. The default list is chosen in the list drawer
("Quick add saves here") and kept in `settings.txt` next to the lists folder (`default_list=<list id>`). While none is
chosen, or the chosen list is gone or read-only, it is the list the last new reminder of the window went to
(`last_list`), else the first writable list of an online account, else the first on this computer. `reminders_core::plan` decides the
list for the window and the command line alike.

## Moving the old file lists

Before EDS the lists were files under the data folder. When EDS is the store and that folder holds reminders (or more
than one list), a dialog offers to move them under "On this computer": Move, Not now (asked again at the next start),
Don't ask again. The move is `reminders_core::migrate::run`: it creates one EDS list per old list, saves every
reminder, then reads each list back and compares the reminders; only then is it complete. Nothing in the old folder is
changed or deleted. `<data folder>/.eds-move.txt` records which new list each old list became, so a move that stopped
partway is finished by the next run without making a second copy of a list or a reminder.

## Accounts that do not work

`eds_calendar::health` reports each online account, and `eds_calendar::sign_in` holds the rules Calendar and Contacts
use too:

- The bar is filled with the theme's warning color, and the sidebar mark has that color (the shared `account-bar`
  crate). Under the message it says what "Sign in…" opens, and for Google accounts that Google will name "GNOME".
  An account with a password of its own gets the bar without "Sign in…": it says to update the password where the
  account was added.
- Signed out: a bar over the list says the account's tasks are missing, or show the last saved copy, with
  "Sign in…", which opens Online Accounts. Close hides it for this run, until the account has worked again. The
  sidebar has a warning mark; its "Sign in…" link shows only while the account has no bar.
- Out of reach and other errors: the warning mark only, with the reason on hover.

When an account works again every list is read once more.

## Due window

`--show-due SOURCE UID [SOURCE UID]...` is what the alert service (`cosmic-ext-alerts`, in `cosmic-ext-eds`) runs
when a reminder's card is clicked. It is a window of its own, apart from the single-instance main window, and
lists the open reminders asked for. Done (Enter) completes the selected one; a repeating one moves to its next date.
Snooze 10 min (S) and the later choices (M: 1 hour, this evening, tomorrow morning, a typed time) ask the service
to bring it back. Close (Esc) closes and changes nothing. The window closes with its last reminder.

The service owns the state EDS shares between programs, so the app calls it on the session bus: name
`dev.kuiperbelt.Alerts`, object `/dev/kuiperbelt/Alerts`, interface
`dev.kuiperbelt.Alerts1`, methods `Snooze(a(ss) source_and_uid, x until_unix) -> u` and
`Dismiss(a(ss) source_and_uid) -> u`, each returning how many reminders it acted on. When the call fails, a snooze
says so and leaves the window open; a completed reminder stays completed.

## Alerts

- A reminder that gains a time, from quick add, the command line or the details, gets an alert at the due time,
  in every list; where the list keeps none it is kept on this computer. Choosing **None** is remembered in `X-COSMIC-LISTASTIC-NOTIFY-OFF`, so later times
  leave it off. One that loses its time drops an "at due time" alert, which would be midnight.
- At launch with EDS, on COSMIC, the window starts `cosmic-ext-alerts` (`StartServiceByName`) and reads the
  notifier state through `eds_calendar::alerts`, as Calendar does (see the service's docs/ALERTS.md).
- COSMIC alerts unless Settings says Evolution; the window never asks. Settings holds the service's `alerter`
  setting and says whether alerts are on. Choosing Evolution starts its notifier; a window closed meanwhile waits
  for that to be settled.
- When nothing shows alerts, one line says why.

## Reminders in other apps

While the window runs, Listastic owns its reminders for other apps (`vendor/scrap-core`, format in its
`docs/FORMAT.md`): it answers on the session bus as `<app id>.Scrap` for looking and `<app id>.ScrapActions`
for changes, under the old ID too. A link is `scrap://<app id>/<UID>`, so it outlives edits and moves.

- A card has a check box, the due as a date and time that can be picked, the list and the notes. A day stays a day;
  a time keeps its zone. A repeating reminder's controls name the date they are for.
- `List` gives open reminders first, the soonest due first.
- `Add` takes one VTODO or plain text into the default list, and gives the link once the store has it.
- `Remove` deletes as the Delete key does: into Recently deleted, and the window offers Undo.
- Changes from outside go the way the window's own go, with Undo, and not into read-only lists.

`src/scrap.rs` builds cards and clipboard formats and serves the bus; it asks the window, which answers in
`src/app/scrap.rs`. `Msg::CopySelected` puts the selected reminder on the clipboard as a card, VTODO and text (Ctrl+C in the list, and the Edit menu). `tests/scrap.rs` checks this over a private bus.

## Searches from elsewhere

`cosmic-ext-listastic search-provider` answers GNOME's `org.gnome.Shell.SearchProvider2` as
`dev.kuiperbelt.Listastic.SearchProvider`, for Sextant or any searcher that reads the `.ini` files in
`gnome-shell/search-providers/`. The bus starts it, it opens no window, and it ends after three minutes without a
question. The D-Bus part is `vendor/search-provider`, shared with Jotmark.

- The reminders are EDS's, in a store like the window's that follows changes (`EdsStore::open_to_read`). The window's
  copy would not do: it holds open reminders only, as they were when a window last ran. The first question waits up
  to 3 s for the lists.
- Matching and order are the window's search (`search_hits`), open reminders only. At most 10.
- It writes nothing: no kept fields, no series progress, no copy, no list, no folder of an earlier release. It does
  not start the alert service. While EDS cannot be reached it finds nothing, also where the window shows file lists.
- A result id is a hash of the list and the UID. Picking one runs `open-reminder ID`, a search `search WORD...`;
  either goes to the open window, or opens one. An id that stands for nothing opens the window and nothing else.

## Command line (Sextant's quick add)

Sextant has no code in this app and this app has none of Sextant's. Sextant runs the binary and reads its output.
No window opens; the exit status is 0 on success and 1 when nothing was done (the reason is on stderr, with a time).

| Command | Does |
|---|---|
| `cosmic-ext-listastic --preview "TEXT"` | Prints what `TEXT` would save; saves nothing. One line per reminder. |
| `cosmic-ext-listastic --add "TEXT"` | Saves it (a pasted list is one reminder per line) into the typed `#list` or the default list; prints one line per reminder saved. Nothing is saved when any line has no title or names a list that does not exist. |
| `cosmic-ext-listastic --today` | Today's open reminders, overdue first: `uid`, then the fields below, then `overdue` (0 or 1). |
| `cosmic-ext-listastic --done UID` | Marks one reminder done. |
| `cosmic-ext-listastic --quick "TEXT"` | Opens the window with quick add filled in (Ctrl+Enter in Sextant). A window that is already open is only raised. |

A line is tab-separated: `title`, `list name`, `due` (`YYYY-MM-DD`, `YYYY-MM-DDTHH:MM`, or empty), `priority`
(`none`, `low`, `medium`, `high`), `flag` (0 or 1). Tabs and line breaks in a title become spaces. The parser is the
one the window uses, so "tomorrow 9am" reads the same in both. Stderr carries log lines; read only stdout.

The commands open Evolution Data Server like the window does and fail with exit status 1 when it cannot be reached; `--files` makes them use the old file lists instead.

## Test hooks

`--slow-store MS` makes every store write take MS milliseconds and `--fail-store` makes every write fail, to check the
window stays usable and puts back what was not stored.

`LISTASTIC_DATE_ONLY=UID,...` takes those lists for ones that keep what Google Tasks keeps, as no private server stands
in for Google (`tools/repeat-check.py`).

In a debug build, `LISTASTIC_TEST_GOOGLE=http://127.0.0.1:PORT` sends the token and Drive calls to a pretend Drive,
and the lists named in `LISTASTIC_DATE_ONLY` then take part in the exchange under made-up server ids.

`--demo` shows made-up lists in memory. `LISTASTIC_NOW=2026-12-21T08:00` freezes the clock, `LISTASTIC_DATA_DIR`
moves the data folder, `LISTASTIC_SCENE` (today, list-detail, quick-add, quick-add-google) sets up a screenshot.
