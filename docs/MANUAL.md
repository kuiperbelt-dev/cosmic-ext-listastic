# Listastic manual

Listastic keeps your to-do lists and reminds you of what is due. For installing and building, see the [README](../README.md).

## Contents

- [The window](#the-window)
- [Adding reminders](#adding-reminders)
- [Changing reminders](#changing-reminders)
- [Lists and sections](#lists-and-sections)
- [Online accounts](#online-accounts)
- [When something is due](#when-something-is-due)
- [Keyboard reference](#keyboard-reference)
- [Command line](#command-line)
- [Troubleshooting](#troubleshooting)

## The window

![The Today view](images/today.png)

The sidebar holds five smart lists and, under them, your lists grouped by account.

- **Today**: what is due today, with overdue reminders at the top.
- **Scheduled**: everything with a date, one group per day.
- **All**, **Flagged**, **Completed**.

The **View** menu ends with Settings, Keyboard shortcuts and About.

Search looks at titles and notes in every list. In a small window the sidebar and the list take turns; **Lists**
goes back to the sidebar.

## Adding reminders

Press Ctrl+N, or click **New**. Type one line and press Enter.

![Quick add](images/quick-add.png)

Recognized words are colored, and a preview shows what will be saved and in which list.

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
- In a smart list or in search results, it goes into the default list.
- `#list` in the text always wins.
- Set the default list in Settings (Ctrl+,), or with **Default list** in a list's edit panel.
- A month without the day you named uses its last day.
- A single day name is a date. Two or more in a row repeat weekly.
- What is not recognized stays in the title as you typed it.
- A time sets **Notify** to **At due time**. A date without a time does not.
- Shift+Enter starts a new line. A pasted list adds one reminder per line.
- Lines that start with `-` under the first become its subtasks.

## Changing reminders

- Check the circle to complete a reminder. A repeating one moves to its next date;
  **Undo** takes that back for a few seconds.
- Click a reminder to open its details: date, time, notification, repeat, flag, priority, list, section,
  subtasks and notes.
- Notes take as many lines as you like; the box scrolls.
- Click twice to edit the title in place. Enter starts another below it. Tab makes it a subtask, Shift+Tab
  takes it back out.
- Drag a row to move it. Drop it on a section to file it there, or on a list in the sidebar to move it to that
  list.
- Google Tasks keeps no repeat. Set one on any of its tasks, also a finished one, and it is kept on this
  computer: the next one shows on its day, and checking off a copy in Google moves it on.
- A time and notify set on such a task stay with it from one date to the next.
- **Show completed**, under a list's name, brings back what you have checked off.
- To delete one, open it and choose **Delete reminder**. **Undo** brings it back for a few seconds.

![A list with details open](images/list-detail.png)

## Lists and sections

- **Add list** at the bottom of the sidebar makes a new list.
- The pencil beside a list's name renames it, changes its color or deletes it. A deleted list can be brought
  back with **Undo** for a few seconds.
- **+ Section** adds a section to the open list.
- The pencil beside a section renames or deletes it. Deleting a section keeps its reminders.
- The arrow beside a section folds it. It stays folded the next time.

## Online accounts

Choose **Accounts…** in the sidebar or the File menu. It opens the Online Accounts program, where you add
Google, Microsoft 365, Nextcloud and other accounts. Their task lists appear in the sidebar.

Some accounts cannot store every field. Listastic keeps those fields on this computer and says so under the
reminder. Your phone and the web will not show them.

A warning sign beside an account's name in the sidebar means it is not working. Hold the pointer over it for the
reason.

## When something is due

A reminder notifies you if **Notify** is set on it. Giving a reminder a time for the first time sets it to
**At due time**. Set it to **None** and it stays that way.

Google Tasks cannot store a notification, so a time does not set one there. Choose one under **Notify** and it is
kept on this computer. Evolution's reminders window does not show those.

Notifications come from `cosmic-ext-alerts`, a second package that Listastic starts when it opens. It works
on the COSMIC desktop only. Clicking one opens a small
window.

![The Due window](images/due.png)

- **Done** (Enter) completes the selected reminder.
- **Snooze 10 min** (S) and **Snooze…** (M) ask for it to come back later.
- **Later** (Esc) closes the window and changes nothing.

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
| Window | Ctrl+, | Settings |
| Window | Ctrl+? | Keyboard shortcuts |
| Window | Esc | Close what is open |
| Window | Ctrl+W, Ctrl+Q | Close, quit |
| List | Up, Down | Select |
| List | Alt+Up, Alt+Down | Move |
| List | Space | Check off or reopen |
| List | Enter, F2 | Edit the title |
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
