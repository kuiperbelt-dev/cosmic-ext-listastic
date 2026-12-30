# The app name on the calendar's notifications.
app-calendar = Calendar

# A reminder's notification
card-event = Event
card-reminder = Reminder
card-due = Due { $when }
# The last line of a notification that names only the first few reminders.
card-more = and { $count } more
card-reminders-due =
    { $count ->
        [one] { $count } reminder due
       *[other] { $count } reminders due
    }

# When it is
card-today = Today
card-time-range = { $start } – { $end }
card-day-time = { $day }, { $time }
card-day-time-range = { $day }, { $start } – { $end }

# Buttons
card-open-calendar = Open in Calendar
card-open-listastic = Open in Listastic
card-snooze = Snooze { $minutes } min
card-dismiss = Dismiss

# An online account that is signed out
signin-again = { $account } needs you to sign in again
signin-again-body = Its calendars and tasks are not being updated.
signin-password = { $account } needs its password again
signin-password-body =
    Its calendars and tasks are not being updated.
    Update the password in the app that added it.
signin-action = Sign in…
