# Listastic changelog

## 0.4.0 (2027-01-01)

- Connect Google Drive, Nextcloud or another WebDAV server in Settings, and times, repeats, flags and sections of
  reminders in Google and Microsoft lists are the same on all your computers. A line at the foot of the sidebar
  shows when it syncs.

## 0.3.1 (2026-12-31)

- Checking off a reminder draws its check mark, which now shows clearly, and its row folds away.

## 0.3.0 (2026-12-30)

- A search elsewhere on the desktop can show your open reminders, also while Listastic is closed. Picking one opens it.
- A reminder made in a Google list while offline keeps its time and repeat after reconnecting.
- In a Google list, a time or repeat changed in another app shows in the open window within seconds, and
  editing or checking off the reminder keeps it.
- A reminder in a Google list that repeats monthly on the 31st returns to the 31st after a shorter month.
- The words of the notifications are ready for translation. English is the only language so far.

## 0.2.0 (2026-12-30)

- Security: a reminder in a shared list could make the calendar service send a file of your computer to the server
  when you changed it (CVE-2026-110777 in Evolution Data Server). Listastic leaves such attachments out.
- Buttons and spacing follow the density set in COSMIC.
- The search button at the top of a narrow window is shown whole.
- Today, Tomorrow, Next week and Undo after a repeating reminder are buttons.
- Drag a reminder into a Jotmark note, or copy it (Ctrl+C) and paste it there: it becomes a live card, with a check box and due date
  that work while Listastic is open.
- Other apps can list your reminders and add one. A message says so, with Undo.
- A shared reminder with a senseless repeat rule no longer stops the app when you check it off.
- + Section and Sign in in the sidebar are buttons.

## 0.1.3 (2026-12-28)

- **+ New** is at the top of the list now.

## 0.1.2 (2026-12-28)

- A new application ID, `dev.kuiperbelt.Listastic`, and a new icon. Your lists, settings and pin stay.
- Checking off a Google task asks whether it repeats, when earlier copies show a rhythm, or offers Repeat.
- Scheduled lists overdue reminders together at the top, and shows the year for dates in other years.
- An alert has one snooze button, 10 minutes, instead of three.
- Settings, keyboard shortcuts, About and a list's details open beside the reminders where the window has room.
- Recently deleted: what you delete can be brought back for 30 days.
- A new sidebar, with a button and F9 to show or hide it.
- Drag a list in the sidebar to change the order of an account's lists.
- Search is in the Edit menu, and a narrow window has a magnifier for it. New is in the header at every width.
- The menus show check marks for the sidebar and completed reminders.
- Delete buttons are gray with a trash icon.
- Empty views have an icon and, where it helps, a button.
- Copy a reminder (Ctrl+C) and paste it as text.
- About has a link to send feedback.
- A checked reminder stays in view for a second before it leaves.
- Notices with Undo stay 15 seconds, the others 5.
- Moving a reminder to a list out of view closes its details.
- The question about a repeat no longer touches the notices under it.
- Quick add stays open after Enter for the next reminder, and Escape keeps a line not yet added.
- A reminder a server does not take comes back into quick add, and its list gets a warning sign.
- A new reminder goes to the list used last, before that to a list of an online account. A default list you chose stays.
- A typed time sets an alert in Google lists too. This computer shows it; a phone does not.
- A reminder written in Today is due today.
- A # word that names no list stays in the title.
- Quick add always shows the due date, says when it cannot read one, and reads "in two weeks" and "2027-04-15".
- "at 3 stores" and "Sunday school" are no longer taken as a time and a date.
- Undo and Redo, in the Edit menu and on Ctrl+Z, for checking off, moving, deleting and date changes.
- Checking off a reminder checks off its subtasks, and Undo brings them all back.
- The button that closes the due window is called Close.
- Search ignores accents and finds the words in any order.
- A list is only said to be deleted once it is. Delete list is grayed out where it cannot be done.
- A held Delete or space key, or a double click on a circle or Delete, takes one reminder.
- In a window about 920 wide the sidebar folds away while a reminder's details are open, so the list can be read.
- Deleting a reminder selects the next one.
- Quick add's List line has one dot, the list's color.
- → or Ctrl+E goes from a reminder to its details, Tab passes the list in one step, and an open dropdown keeps the keys.
- Quick add reads "tomorow", "this weekend", "3p" and "every last friday". A click on a colored word turns it back into text.
- A reminder with a date and no time can notify at 9:00 on the day or the day before.
- In Today, reminders with no time are listed first, under Any time.
- Overdue can be folded away, and stays so.
- Edit list has no Save button: changes act at once.
- Search lists open reminders first, and Down or Enter goes to the first one.
- A snoozed reminder says until when.
- Pale list colors and the icons on dark ones can be read.
- Long list names end in "…" in reminder rows and dropdowns.
- A note has its own icon, and the subtask count no longer looks like a fold arrow.
- Toasts no longer cover New or quick add, and copying a reminder says "Copied".
- The heading counts open reminders, as the sidebar does.
- The line naming the list at the bottom of the details is gone.
- Right-click a reminder to check it off, flag, move, copy or delete it, and a list to edit or delete it. The menus have New list, Edit list and Delete list.
- On Fedora, the command offered for installing Online Accounts uses dnf, not apt.
- Messages in plain words.

## 0.1.1 (2026-12-26)

- Undo after deleting a repeating reminder or its list, and moving one to another list, keep the dates you had changed.

## 0.1.0 (2026-12-26)

- To-do lists with due dates, repeats, priorities, flags, notes, sections and one level of subtasks.
- Today, Scheduled, All, Flagged and Completed views, and search over titles and notes.
- Lists on this computer and in online accounts, through Evolution Data Server.
- A change to a reminder keeps what another device or program just changed on it, and says so when both changed the same thing.
- Quick add: a reminder from one typed line.
- Alerts as COSMIC notifications, with the `cosmic-ext-alerts` package, or in Evolution's reminders window.
- A window for a due reminder, with Done and Snooze.
- Warns when an online account needs you to sign in again or cannot sync.
- Commands to add, preview, list and complete reminders.
