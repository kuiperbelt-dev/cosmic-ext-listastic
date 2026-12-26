# Listastic

The to-do list you miss from your Mac or Windows PC. Type "call the dentist friday 9am", get reminded when it's
time, on this computer or in your online accounts.

Listastic is made for the COSMIC desktop. It works with the task lists of Evolution Data Server, the part of the
system that keeps calendars and tasks and syncs them with your accounts.

![The Today view](docs/images/today.png)

The [manual](docs/MANUAL.md) covers using it.

## What it does

- Smart lists: Today, Scheduled, All, Flagged, Completed.
- Lists by account, with colors and sections.
- Due dates and times, repeats, priorities, flags, notes and one level of subtasks.
- Quick add: one line such as `call dentist tomorrow 9am every 6 months !! #personal *`.
- Alerts, and a small window for a due reminder, with Done and Snooze.
- Commands for other programs to add, preview, list and complete reminders (`man cosmic-ext-listastic`).

## Install

Download `cosmic-ext-listastic_0.1.0_amd64.deb` and `cosmic-ext-alerts_0.1.0_amd64.deb` from the
[releases page](https://github.com/prestonbrown/cosmic-ext-listastic/releases), then:

```sh
sudo apt install ./cosmic-ext-listastic_0.1.0_amd64.deb ./cosmic-ext-alerts_0.1.0_amd64.deb
```

The packages are built for x86_64 on Ubuntu 24.04, and also install on Debian 13. `cosmic-ext-alerts` shows the
alerts.

`apt` also installs what Listastic recommends:

| For | Package |
|---|---|
| Lists on this computer and in accounts | `evolution-data-server` |
| Adding online accounts | `gnome-online-accounts-gtk` |
| Microsoft 365 task lists | `evolution-ews-core` (on Ubuntu 24.04: `evolution-ews`) |

## Keys

| Key | Does |
|---|---|
| Ctrl+N | New reminder |
| Ctrl+F | Search |
| Ctrl+, | Settings |
| Up, Down | Select a reminder |
| Space | Check it off |
| Enter, F2 | Edit its title |
| Alt+Up, Alt+Down | Move it |
| Ctrl+? | All shortcuts |

## Where data is stored

Reminders are stored by Evolution Data Server, which also syncs online accounts. Listastic keeps:

| Where | What |
|---|---|
| `~/.local/share/io.github.prestonbrown.cosmic_ext_listastic/` | `settings.txt`, `eds-extras.txt` (fields an account cannot store) and `lists/` (files, used without Evolution Data Server) |
| `~/.cache/io.github.prestonbrown.cosmic_ext_listastic/` | A copy of the open reminders, titles and notes included, so the window has something to show at once. Only you can read it. |

The alert service keeps what it has shown and snoozed in `~/.local/state/cosmic-ext-alerts/`.

Log lines hold counts, times and error codes, never titles, notes or account names.

## What it connects to

Evolution Data Server, Online Accounts and the alert service, on this computer. Listastic opens no network
connections of its own and has no sign-in of its own: Evolution Data Server talks to your accounts.

## Known limits

- Tried with made-up lists and test servers, not yet with a real Google, Microsoft or Nextcloud account. Keep a copy
  of lists that matter.
- Alerts as COSMIC notifications need the COSMIC desktop. Elsewhere, Evolution's reminders show them.
- Lists kept as files, used when Evolution Data Server cannot be reached, raise no alerts.
- Google Tasks stores only the title, notes, date and completion. Other fields stay on this computer.
- Microsoft To Do does not store priority, subtasks, flags or sections. They stay on this computer.
- Sections are not shown by other apps.
- One level of subtasks.
- A repeating task with a changed single occurrence shows only the series.
- Quick add reads English words only.
- English only.

## Building

Needs Rust (edition 2024), `just`, `pkg-config` and `libxkbcommon-dev`. The alert service also needs
`libglib2.0-dev` and the runtime libraries `libecal-2.0` and `libedataserver-1.2`.

```sh
just build-release
just test
sudo just install

# the alert service
(cd vendor/cosmic-ext-eds && just build-release && sudo just install)
```

`vendor/cosmic-ext-eds` is a copy of [cosmic-ext-eds](https://github.com/prestonbrown/cosmic-ext-eds), made by
`tools/sync-shared.sh`.

`tools/test-eds.sh` runs the store tests against a private Evolution Data Server. `tools/screenshots.sh OUTDIR` and
the `tools/*-check.py` scripts drive the window in a virtual desktop (`vdesk`, not part of this repository).

## License

GPL-3.0-or-later.
