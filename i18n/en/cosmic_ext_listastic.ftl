default-list = Reminders

menu-file = File
menu-edit = Edit
menu-view = View
menu-new = New reminder
menu-accounts = Accounts…
menu-close = Close window
menu-sidebar = Show sidebar
menu-quit = Quit
menu-copy = Copy reminder
menu-delete = Delete reminder
menu-find = Search…
menu-completed = Show completed
menu-settings = Settings…

loading = Loading
new-reminder = New
search-placeholder = Search reminders
search-tip = Search (Ctrl+F)
search-results = Search
# Under a reminder in the search results of another app.
search-description = { $list } · { $due }
empty-today = Nothing due today
empty-scheduled = No reminders have a date
empty-flagged = Nothing is flagged
empty-completed = Nothing completed yet
empty-all = No open reminders
empty-list = This list is empty
empty-first = No reminders yet
empty-no-lists = No task lists
empty-search = No results
empty-unread = This list could not be read
empty-unread-body = { $app } is trying again.
show-lists = Lists
eds-unreachable = Can’t open the lists of your accounts. Showing only those on this computer. Restart { $app } to try again.

smart-today = Today
smart-scheduled = Scheduled
smart-all = All
smart-flagged = Flagged
smart-completed = Completed

section-overdue = Overdue
section-morning = Morning
section-afternoon = Afternoon
section-any-time = Any time
section-tonight = Tonight

show-completed = Show completed ({ $count })
hide-completed = Hide completed
due-today = Today
untitled = Untitled
subtask-progress = { $done } of { $total } done
flagged = Flagged

shortcut-new = Ctrl+N
quick-placeholder = Call dentist tomorrow { $time } every month !! #personal *
quick-no-title = (no title)
quick-subtasks = { $count } subtasks
quick-cannot-store = { $count ->
    [one] { $fields } stays on this computer
   *[other] { $fields } stay on this computer
}
quick-not-saved = Not saved.
quick-no-answer = Not saved. The server for { $name } does not answer.
list-unreached = The server does not answer
quick-keys = Enter adds, Shift+Enter new line, Esc cancels

title-placeholder = Title
notes-placeholder = Notes
detail-date = Date
detail-time = Time
detail-notify = Notify
detail-repeat = Repeat
detail-flag = Flag
detail-priority = Priority
detail-list = List
detail-section = Section
detail-subtasks = Subtasks
detail-subtasks-count = Subtasks, { $done } of { $total }
detail-delete = Delete reminder
preset-today = Today
preset-tomorrow = Tomorrow
preset-next-week = Next week
date-placeholder = None
date-unreadable = Can’t read this date
time-unreadable = Can’t read this time
time-placeholder = None
section-placeholder = None
subtask-placeholder = Add a subtask
priority-none = None
priority-low = Low
priority-medium = Medium
priority-high = High

notify-none = None
notify-at = At due time
notify-5 = 5 minutes before
notify-15 = 15 minutes before
notify-30 = 30 minutes before
notify-60 = 1 hour before
notify-1440 = 1 day before
notify-on-day = On the day at { $time }
notify-day-before = The day before at { $time }

repeat-never = Never
repeat-daily = Daily
repeat-weekdays = Weekdays
repeat-weekly = Weekly on { $day }
repeat-monthly = Monthly
repeat-yearly = Yearly
repeat-custom = Custom
repeat-short-weekly = Weekly
repeat-every-days = Every { $count } days
repeat-every-weeks = Every { $count } weeks on { $days }
repeat-every-months = Every { $count } months
repeat-month-day = Monthly on day { $day }
repeat-every-months-day = Every { $count } months on day { $day }
repeat-month-last = Monthly on the last day
repeat-every-months-last = Every { $count } months on the last day
repeat-month-nth = Monthly on the { $nth } { $day }
repeat-every-months-nth = Every { $count } months on the { $nth } { $day }
repeat-every-years = Every { $count } years
repeat-first = first
repeat-second = second
repeat-third = third
repeat-fourth = fourth
repeat-fifth = fifth
repeat-last = last
repeat-until = { $rule } until { $date }
repeat-times = { $count ->
    [one] { $rule }, once
   *[other] { $rule }, { $count } times
}

save-failed = A reminder could not be saved.
save-changed = Not saved. The reminder has changed since.
save-gone = Not saved. The reminder was deleted.
delete-changed = Not deleted. The reminder has changed since.
move-changed-dates = Not moved. That list can't keep the dates you changed.
undo-changed = Not undone. The reminder has changed since.
no-writable-list = There is no list to save to.
accounts-missing-title = Online Accounts isn't installed
accounts-missing-body = Copy this command, paste it into Terminal and press Enter. Then try again.
copy = Copy
close = Close

menu-new-list = New list…
menu-list-edit = Edit list…
row-check = Check off
row-snoozed = Snoozed until { $when }
copied = Copied
row-reopen = Reopen
row-unflag = Unflag
row-move = Move to
undo = Undo
redo = Redo
undo-what = Undo { $what }
redo-what = Redo { $what }
step-check = check off
step-reopen = reopen
step-move = move
step-delete = delete
step-date = date change
step-add = adding a reminder
list-built-in = This list can't be deleted
list-kept = This account does not allow deleting lists
undo-read-only = Not undone. The list can't be changed now.
reminder-completed = Completed { $name }
reminder-moved = Moved to { $name }
reminder-deleted = Reminder deleted
repeat-moved = Next: { $when }
repeat-ask-daily = Repeats every day?
repeat-ask-weekly = Repeats every week?
repeat-ask-weeks = Repeats every { $count } weeks?
repeat-ask-monthly = Repeats every month?
repeat-ask-yearly = Repeats every year?
repeat-ask-yes = Yes
repeat-ask-more = Repeat…
list-add = Add list
list-edit = Edit list
list-new-title = New list
list-edit-title = Edit list
list-name = Name
list-name-placeholder = List name
list-color = Color
list-add-new = Add
list-not-added = List not added
color-custom = Custom…
color-hex = Hex
color-rgb = RGB
color-recent = Recent colors
color-copied = Copied
color-use = Use
list-save = Save
list-delete = Delete list
list-deleted = Deleted list { $name }
list-delete-failed = The list could not be deleted.
list-read-only = This list is read only.
move-read-only = This list is read-only.
section-add = + Section
section-name-placeholder = Section name
section-fold = Show or hide this section
section-empty = No reminders
section-edit = Rename or delete section
section-delete = Delete section
cancel = Cancel
back = Back
quick-title = Title
quick-due = Due
quick-repeat = Repeat
quick-priority = Priority
quick-list = List
quick-adds-many = Adds { $count } reminders, one per line
priority-name-low = Low
priority-name-medium = Medium
priority-name-high = High
quick-flag = Flag

migrate-title = Use your lists in Calendar too?
migrate-body = {$lists ->
    [one] 1 list
   *[other] {$lists} lists
}, {$tasks ->
    [one] 1 reminder
   *[other] {$tasks} reminders
}
migrate-move = Move
migrate-later = Not now
migrate-never = Don't ask again
migrate-working = Moving your lists…
migrate-done = Moved {$lists ->
    [one] 1 list
   *[other] {$lists} lists
} and {$tasks ->
    [one] 1 reminder
   *[other] {$tasks} reminders
}
migrate-failed-title = The move did not finish
migrate-failed-body = Your files are unchanged.
migrate-retry = Try again
list-default = Default list

due-title = Reminder due
due-done = Done
due-snooze-10 = Snooze 10 min
due-snooze-more = Snooze…
due-later = Close
due-keys = Enter done, S snooze, M more times, Esc close
due-keys-menu = Tab to choose, Enter to snooze, Esc back
due-done-failed = The reminder could not be marked done.
due-snooze-failed = Could not snooze
due-gone-title = Nothing is due
due-gone-body = The reminder was finished or deleted.
due-open-app = Open { $app }
due-unreachable-title = Lists can't be read
due-unreachable-body = Your accounts did not answer. Try again.
snooze-hour = 1 hour
snooze-evening = This evening
snooze-tomorrow = Tomorrow morning
snooze-pick = Pick a time
snooze-pick-placeholder = friday { $time }
snooze-pick-help = Enter a time in the future.
snooze-until = Snooze until { $when }

menu-shortcuts-item = Keyboard shortcuts…
menu-shortcuts = Keyboard shortcuts
menu-about = About { $name }…
about-repository = Source code
keys-window = Window
keys-list = List
keys-row = Editing a title
keys-quick = Quick add
key-back = Close what is open
key-select-up = Select the reminder above
key-select-down = Select the reminder below
key-move-up = Move up
key-move-down = Move down
key-toggle = Check off or reopen
key-edit-title = Edit the title
key-details = Go to the details
key-next-row = Finish and start a new reminder
key-indent = Make a subtask
key-outdent = Stop being a subtask
key-add = Add the reminder
key-new-line = New line
key-done = Mark done
key-snooze-more = Later snooze times
sign-in = Sign in…
account-signed-out = Sign in to { $name } again.
account-password = { $name } needs a password.
password-next = Update it in the app that added this account.
sign-in-next = Select the account in Online Accounts and choose Sign In.
sign-in-google = Google shows this app as “GNOME”.
account-stale-tasks = Showing saved tasks.
account-tasks-missing = Tasks are not available.
account-needs-sign-in = Sign-in needed
account-unreachable = Can’t connect. Showing saved tasks.
account-error = Could not update this account. Try again later, or sign in again.
account-error-full = Could not update this account. Its storage is full.
account-error-denied = Could not update this account. You don’t have permission on the server.
account-error-gone = A list is not on the server anymore. It was deleted, or is no longer shared with you.

settings-title = Settings
settings-new = New reminders
settings-default-list = Default list
alerts-cosmic-long = COSMIC notifications
alerts-evolution-long = Evolution's reminders window
settings-alerts = Alerts
settings-alerts-from = Show alerts with
alerts-missing = Alerts need one more part. Install the “{ $package }” package.
alerts-not-cosmic = Alerts use the reminders of Evolution (GNOME’s mail and calendar app) on this desktop.
alerts-starting = Starting…
alerts-on-cosmic = Alerts also appear when Listastic is closed.
alerts-on-evolution = Alerts open in the reminders window of Evolution, GNOME’s mail and calendar app.
alerts-on-now-only = Evolution’s reminders are turned off in your startup applications. Alerts stop when you log out.
alerts-off = Alerts are off. Evolution’s reminders are not running.
alerts-off-here = Evolution’s reminders are not running.
alerts-instead = Evolution’s reminders are running and show the alerts.
alerts-start = Start
alerts-not-started = Evolution’s reminders could not be started. Using COSMIC.
alerts-not-started-off = Evolution’s reminders could not be started.
alerts-other-desktop = Alerts need the COSMIC desktop.
alerts-not-saved = The choice could not be saved.
app-summary = Reminders and to-do app for the COSMIC™ desktop
about-feedback = Send feedback

# A reminder as another app shows it
scrap-untitled = Untitled reminder
scrap-done = Done
scrap-due = Due
scrap-list = List
scrap-not-read = This list has not been read yet.
scrap-moved = Date changed to { $when }
scrap-added = Added { $title }
scrap-nothing = There is no reminder in this.
scrap-event = This is a calendar event, not a reminder.
scrap-one-only = Only one reminder can be added at a time.
scrap-too-big = This is too long for a reminder.

recently-deleted = Recently deleted
trash-empty = Empty…
trash-none = Nothing deleted
trash-kept = Reminders are kept here for { $days } days.
trash-here = Only those deleted on this computer are here.
restore = Restore
delete-forever = Delete forever
deleted-line = { $list } · { $when }
deleted-subtasks = { $line } · { $count ->
    [one] 1 subtask
   *[other] { $count } subtasks
}
restored-to = Restored to { $list }
restore-failed = Not restored.
restore-loading = Not restored. The list has not been read yet.
delete-not-kept = Not deleted. Recently deleted could not be written.
purge-failed = Not deleted. Recently deleted could not be written.
purge-one = Delete “{ $name }” forever?
purge-all = { $count ->
    [one] Delete 1 reminder forever?
   *[other] Delete { $count } reminders forever?
}
sync-about = Same times and repeats on all computers
sync-update = Update Listastic
sync-unreadable = The synced file cannot be read
