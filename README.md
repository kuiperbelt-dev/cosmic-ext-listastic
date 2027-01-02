<img src="https://raw.githubusercontent.com/kuiperbelt-dev/cosmic-ext-listastic/main/res/dev.kuiperbelt.Listastic.svg" alt="" width="96" align="right">

# Listastic

To-do lists and reminders. Works with your Google, Microsoft and Nextcloud task lists, or only on this computer, and understands dates as you type them.

[Manual](https://github.com/kuiperbelt-dev/cosmic-ext-listastic/blob/main/docs/MANUAL.md) · [kuiperbelt.dev/listastic](https://kuiperbelt.dev/listastic/) · [What's new](https://github.com/kuiperbelt-dev/cosmic-ext-listastic/blob/main/CHANGELOG.md)

![The Today view with reminders grouped by time of day](https://raw.githubusercontent.com/kuiperbelt-dev/cosmic-ext-listastic/main/docs/images/today.png)

Copy a reminder and paste it into a [Jotmark](https://github.com/kuiperbelt-dev/cosmic-ext-jotmark) note: it stays live, so you can check it off there or here.

## Install

For Pop!_OS, Ubuntu 24.04 or newer, Debian 13, and Fedora 44 and 45, on 64-bit Intel and AMD processors. Listastic is made for COSMIC. `cosmic-ext-alerts` is what shows the notifications.

On Pop!_OS, Ubuntu and Debian, add my package source once, and you get updates with the rest of your system:

```sh
wget https://apt.kuiperbelt.dev/kuiperbelt-archive.deb
sudo apt install ./kuiperbelt-archive.deb
sudo apt update
sudo apt install cosmic-ext-listastic cosmic-ext-alerts
```

After that all my apps are in COSMIC Store too.

On Fedora:

```sh
sudo curl -Lo /etc/yum.repos.d/kuiperbelt.repo \
  https://dnf.kuiperbelt.dev/kuiperbelt.repo
sudo dnf install cosmic-ext-listastic cosmic-ext-alerts
```

To install without the package source, download both `.deb` files from the [releases page](https://github.com/kuiperbelt-dev/cosmic-ext-listastic/releases), open a terminal in that folder and run `sudo apt install ./cosmic-ext-listastic_*_amd64.deb ./cosmic-ext-alerts_*_amd64.deb`. The Fedora `.rpm` is on the same page.

For Microsoft 365 lists on Ubuntu 24.04, also install `evolution-ews`.

## First steps

To see the lists you already have, click **Accounts…** in the sidebar and sign in to your account.

Press Ctrl+N and type a reminder on one line. You see what it understood before you press Enter.

| Type | Get |
|---|---|
| `tomorrow 9am`, `next friday`, `in 2 hours` | When it's due |
| `every 2 weeks`, `weekdays`, `on the 1st every month` | A repeat |
| `!`, `!!`, `!!!` | Low, medium or high priority |
| `#home` | The list it goes into |
| `*` | A flag |

| Key | Does |
|---|---|
| Space | Check it off |
| Enter | Change its title |
| Ctrl+E | Go to its details |
| Ctrl+F | Search |
| Ctrl+Z | Undo |
| Ctrl+? | All keys |

You can add and check off reminders from a script too; see `man cosmic-ext-listastic`.

## Known limits

- It's tested with Google. Real Microsoft and Nextcloud accounts haven't been tried yet. Keep a copy of lists that matter.
- Google Tasks stores only the title, notes, date and whether it's done. A time, a repeat and everything else stays on this computer, or goes to your other computers if you connect Google Drive, Nextcloud or another WebDAV server. Your phone won't remind you at that time.
- Microsoft To Do doesn't store priority, subtasks, flags or sections. Those are handled the same way.
- Other apps don't show sections.
- Subtasks go one level deep.
- Notifications need COSMIC. On other desktops, Evolution's reminders can show them.
- Quick add reads English words only, and the app is in English.

## Privacy and files

Listastic doesn't collect anything. Your reminders are kept and synced by Evolution Data Server, a part of the system that other apps use too, and it talks to your accounts. Listastic never sees your password.

Listastic itself connects to the network only if you connect Google Drive or your own server in its Settings, and then to that service, so that times, repeats, flags and sections are the same on your computers. The file it keeps there holds those, with section names and the titles of repeating reminders.

| Where | What |
|---|---|
| `~/.local/share/dev.kuiperbelt.Listastic/` | Settings, and what your account can't store |
| `~/.cache/dev.kuiperbelt.Listastic/` | A copy of the open reminders with titles and notes, so the window has something to show at once. Only you can read it |
| `~/.local/state/cosmic-ext-alerts/` | Which reminders were shown or snoozed |

## Build it yourself

You need a current stable [Rust](https://rustup.rs) and these packages:

```sh
sudo apt install build-essential just pkg-config libxkbcommon-dev libwayland-dev \
  libglib2.0-dev libecal-2.0-3 libedataserver-1.2-27t64
git clone https://github.com/kuiperbelt-dev/cosmic-ext-listastic
cd cosmic-ext-listastic
just build-release
sudo just install
(cd vendor/cosmic-ext-eds && just build-release && sudo just install)
```

The last line builds the notifications. They come from [cosmic-ext-eds](https://github.com/kuiperbelt-dev/cosmic-ext-eds), and `vendor/` has a copy, so change them there.

## Feedback and contributing

My apps don't phone home, so I only know what you tell me. What broke, what's missing, what gets on your nerves? [Send feedback](https://kuiperbelt.dev/feedback/) or open an [issue](https://github.com/kuiperbelt-dev/cosmic-ext-listastic/issues). Tell me if you like something, too.

If you like to tinker, it's all here. Take Listastic apart, build your own version, send me a pull request. [docs/DESIGN.md](https://github.com/kuiperbelt-dev/cosmic-ext-listastic/blob/main/docs/DESIGN.md) explains how it works inside.

## License

[GPL-3.0-or-later](https://github.com/kuiperbelt-dev/cosmic-ext-listastic/blob/main/LICENSE). The package includes some GPL-3.0-only code from COSMIC, so the package as a whole is GPL-3.0. [THIRD-PARTY-LICENSES.md](https://github.com/kuiperbelt-dev/cosmic-ext-listastic/blob/main/THIRD-PARTY-LICENSES.md) lists everything built into it.

COSMIC is a trademark of System76, Inc. Listastic is an independent project and is not affiliated with or endorsed by System76.

This project was written with substantial help from AI coding tools, and reviewed and tested by a human.
