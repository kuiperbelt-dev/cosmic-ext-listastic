# Listastic manual

Listastic keeps your to-do lists and reminds you of what is due. For installing and building, see the [README](../README.md).

## Contents

- [The window](#the-window)
- [Adding reminders](#adding-reminders)
- [Changing reminders](#changing-reminders)
- [Lists and sections](#lists-and-sections)
- [Online accounts](#online-accounts)
- [Sync between computers](#sync-between-computers)
- [When something is due](#when-something-is-due)
- [Keyboard reference](#keyboard-reference)
- [Command line](#command-line)
- [Troubleshooting](#troubleshooting)

## The window

![The Today view](images/today.png)

The sidebar holds five smart lists and, under them, your lists grouped by account.

- **Today**: what is due today. Overdue reminders are at the top, then those with no time. The arrow
  beside **Overdue** folds it away.
- **Scheduled**: everything with a date. **Overdue** is at the top, then one group per day.
- **All**, **Flagged**, **Completed**.

The button at the far left of the header, F9 or **Show sidebar** in the View menu hides the sidebar. **Add list** and
**Accounts…** are at its bottom.

The **View** menu ends with Settings, Keyboard shortcuts and About.

Search looks at titles and notes in every list: type in the box in the header, or choose **Search…** in the Edit
menu (Ctrl+F). In a narrow window a magnifier in the header opens the box. In a small window the sidebar and the list take turns; **Lists**
goes back to the sidebar. Open reminders are listed first; Down or Enter goes from the box to the first one.

A search elsewhere on the desktop, one that asks apps for matches, lists your open reminders too, with their list and
due date, also while Listastic is closed. Picking one opens it here.

## Adding reminders

Press Ctrl+N, or click **New**. Type one line and press Enter.

![Quick add](images/quick-add.png)

Recognized words are colored, and a preview shows what will be saved and in which list. Click a colored word to
keep it as text.

| You type | You get |
|---|---|
| `today`, `tomorrow`, `friday`, `next friday`, `next week`, `dec 31`, `in 2 hours`, `in an hour` | A date |
| `9am`, `9:30 pm`, `21:00`, `noon`, `evening` | A time |
| `tonight`, `tonight at 9` | Today at 6 PM, or at the hour you name |
| `every day`, `every 2 weeks`, `every other friday`, `weekdays`, `monthly` | A repeat |
| `mon wed fri`, `every mon, wed and fri` | Weekly on those days |
| `on the 15th` | The next 15th |
| `on the 1st every month`, `every month on the 15th` | Monthly on that day |
| `by friday`, `by 5pm` | A date or time |
| `3pm-4pm`, `from 3pm to 4pm` | The start time. A reminder has no end. |
| `!`, `!!`, `!!!` | Low, medium or high priority |
| `#home` | The list whose name starts that way |
| `*` | A flag |

- A date in numbers follows your region: `3/4` is March 4 in the US and April 3 in the UK.
- Times are shown on the 12 or 24-hour clock set for the COSMIC time applet, or your region's without one.
  You can type either kind.
- With one of your lists open, the reminder goes into that list.
- In a smart list or in search results, it goes into the default list. Until you choose one, that is the list your
  last new reminder went into, else a list of an online account, else one on this computer.
- `#list` in the text always wins. A `#word` that names no list stays in the title.
- Written in Today, a reminder with no date is due today.
- Set the default list in Settings (Ctrl+,), or with **Default list** in a list's edit panel.
- A month without the day you named uses its last day.
- A single day name is a date. Two or more in a row repeat weekly.
- What is not recognized stays in the title as you typed it.
- A time sets **Notify** to **At due time**. A date without a time does not; there Notify
  offers 9:00 on the day or the day before.
- Shift+Enter starts a new line. A pasted list adds one reminder per line.
- Lines that start with `-` under the first become its subtasks.

## Changing reminders

- Check the circle to complete a reminder. A repeating one moves to its next date;
  Its open subtasks are checked off with it.
- Click a reminder to open its details: date, time, notification, repeat, flag, priority, list, section,
  subtasks and notes.
- Notes take as many lines as you like; the box scrolls.
- Click twice to edit the title in place. Enter starts another below it. Tab makes it a subtask, Shift+Tab
  takes it back out.
- Drag a row to move it. Drop it on a section to file it there, or on a list in the sidebar to move it to that
  list.
- Drag a list in the sidebar up or down to change the order. Each account's lists stay together.
- Google Tasks keeps no repeat. Set one on any of its tasks, also a finished one, and it is kept on this
  computer: the next one shows on its day, and checking off a copy in Google moves it on.
- A time and notify set on such a task stay with it from one date to the next.
- When you check off a dated Google task, the note at the bottom can set the repeat:
  - **Yes** answers “Repeats every week?”, asked when finished copies show a rhythm.
  - **Repeat…** opens the task at **Repeat**.
  - A question left unanswered twice is not asked again for that title and list.
- **Show completed**, under a list's name, brings back what you have checked off.
- To copy one, select it and press **Ctrl+C**. It pastes as text, and in a Jotmark note as a card you can check off.
  Dragging a reminder into the note does the same. The card works while Listastic is open.
- To delete one, open it and choose **Delete reminder**. Its subtasks go with it, to **Recently deleted**.
- Ctrl+Z takes back a check-off, a move, a delete or a date change, one step after another. Ctrl+Shift+Z does
  it again. So does **Undo** on the note that appears at the bottom.

![A list with details open](images/list-detail.png)

## Recently deleted

What you delete stays for 30 days in **Recently deleted**, at the bottom of the sidebar. The entry shows while
there is something in it.

- **Restore** puts a reminder back in its list, with its subtasks. If that list is gone or cannot be changed, it
  goes to your default list.
- **Delete forever** removes one, and **Empty…** removes all. Neither can be undone.
- Only reminders deleted in Listastic on this computer are there. Those deleted on a phone or on the web are not.

## Lists and sections

- **Add list** at the bottom of the sidebar makes a new list.
- The pencil beside a list's name renames it, changes its color or deletes it. A deleted list can be brought
  back with **Undo** for a few seconds, and its reminders are in **Recently deleted**. **Delete list** is gray
  where the list cannot be deleted.
- Right-click a list to edit or delete it, or a reminder to check it off, flag, move, copy or delete it.
  The **File** and **Edit** menus have **New list**, **Edit list** and **Delete list**.
- **+ Section** adds a section to the open list.
- The pencil beside a section renames or deletes it. Deleting a section keeps its reminders.
- The arrow beside a section folds it. It stays folded the next time.

## Online accounts

Choose **Accounts…** in the sidebar or the File menu. It opens the Online Accounts program, where you add
Google, Microsoft 365, Nextcloud and other accounts. Their task lists appear in the sidebar.

Some accounts cannot store every field. Listastic keeps those fields on this computer and says so under the
reminder, unless [sync](#sync-between-computers) is connected. Your phone and the web will not show them.

A warning sign beside an account's name in the sidebar means it is not working. Hold the pointer over it for the
reason.

## Sync between computers

Google Tasks and Microsoft To Do cannot store times, repeats and some other fields. Connect Google Drive,
Nextcloud or another WebDAV server, and those are the same on all your computers that run Listastic. Your phone
and the web still do not show them.

- Open Settings (Ctrl+,) and pick the service under **Sync**. Do this on each computer.
- **Google Drive**: press **Connect**. Your browser opens to sign in.
- **Nextcloud or another server**: enter the address, your user name and password, and press **Connect**. For
  Nextcloud, give its web address and an app password, made under Settings > Security there.
- **Sync** is there when you have a Google or Microsoft task list.
- Listastic keeps one file, `listastic-extras.json`, in a **Listastic** folder in your Drive or on your
  Nextcloud. On another WebDAV server it is in the folder whose address you gave.
- While the window is open, changes are sent within seconds, and others' changes arrive within five minutes.
- With the window closed, the alerts package syncs after a change and every ten minutes.
- The line at the foot of the sidebar shows how the sync stands. Press it to open Settings.
- **Disconnect** keeps everything on this computer and on the service. To change services, disconnect first.

Settings says what is wrong:

- **Signed out**: press **Sign in**.
- **Keyring is locked**: press **Sync now** and unlock it.
- **Google Drive is full** (or the server's name): make room there.
- **Update Listastic**: another computer has a newer version.
- **The synced file cannot be read**: Listastic leaves it as it is. To start it over, delete
  `listastic-extras.json`; the next sync makes it anew from what is on this computer.

## When something is due

A reminder notifies you if **Notify** is set on it. Giving a reminder a time for the first time sets it to
**At due time**. Set it to **None** and it stays that way.

Google Tasks cannot store a time or a notification. A time still sets **At due time**: both are kept by
Listastic, and your computer shows the alert. Your phone does not.

Notifications come from `cosmic-ext-alerts`, a second package that Listastic starts when it opens. It works
on the COSMIC desktop only. Clicking one opens a small
window.

![The Due window](images/due.png)

- **Done** (Enter) completes the selected reminder.
- **Snooze 10 min** (S) and **Snooze…** (M) ask for it to come back later.
- **Close** (Esc) closes the window and changes nothing.

### Who shows alerts

COSMIC notifications show the alerts, without asking. To use Evolution's reminders window instead, open Settings
(Ctrl+,) and choose it under **Show alerts with**.

- Listastic starts Evolution's reminders at once. If they cannot be started, COSMIC notifications stay.
- Settings says whether alerts are on, with **Start** when Evolution's reminders are not running.

A line above quick add says so when nothing shows alerts. If the alerts package is missing, the line
shows while a reminder has a time, and closing it hides it for good.

## Keyboard reference

Ctrl+? lists these in the app.

| Where | Key | Does |
|---|---|---|
| Window | Ctrl+N | New reminder |
| Window | Ctrl+F | Search |
| Window | F9 | Show sidebar |
| Window | Ctrl+, | Settings |
| Window | Ctrl+? | Keyboard shortcuts |
| Window | Esc | Close what is open |
| Window | Ctrl+W, Ctrl+Q | Close, quit |
| List | ↑, ↓ | Select |
| List | Alt+↑, Alt+↓ | Move |
| List | Space | Check off or reopen |
| List | Enter, F2 | Edit the title |
| List | →, Ctrl+E | Go to the details |
| List | Ctrl+Z, Ctrl+Shift+Z | Undo, redo |
| Editing a title | Enter | Finish and start a new reminder |
| Editing a title | Tab, Shift+Tab | Make a subtask, take it back out |
| Quick add | Enter | Add |
| Quick add | Shift+Enter | New line |
| Quick add | Esc | Cancel |
| Due window | Enter, S, M, Esc | Done, snooze, later times, close |

## Command line

`cosmic-ext-listastic --add "call dentist tomorrow 9am"` adds a reminder without opening the window. `--preview`,
`--today` and `--done` are described in `man cosmic-ext-listastic`.

## Troubleshooting

**"Evolution Data Server can't be reached."** The app is showing files on this computer instead. Check that
Evolution Data Server is installed, then start Listastic again.

**A Microsoft account shows no lists.** Install `evolution-ews-core` (on Ubuntu 24.04: `evolution-ews`).

**"… needs you to sign in again".** The account's sign-in ran out, or the system lost it. Until you sign in, its
tasks are missing or show the last saved copy. Press **Sign in…**: in Online Accounts, pick the account, then **Sign In**. Your browser
follows. For a Google account, Google asks for access for "GNOME", which is expected. **Close** hides
the bar; the sign in the sidebar stays, with its own **Sign in…** under the account's name.

**"This list could not be read."** Listastic keeps trying. Check the account's network connection.

**Accounts… says Online Accounts isn't installed.** Install `gnome-online-accounts-gtk`.

**No notification.** Check that **Notify** is set on the reminder, and that the window shows no line saying
alerts are unavailable.

**"Could not snooze".** The reminder was finished, deleted or moved since it alerted, or its list did not
answer.

**A time or priority is missing on your phone.** The account cannot store it. See
[Online accounts](#online-accounts).
