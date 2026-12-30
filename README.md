<img src="res/dev.kuiperbelt.Listastic.svg" alt="" width="96" align="right">

# Listastic

The to-do list you miss from your Mac or Windows PC. Type “call the dentist friday 9am”, get reminded when it's time, and keep the task lists you already have at Google, Microsoft or Nextcloud.

[Manual](docs/MANUAL.md) · [kuiperbelt.dev/listastic](https://kuiperbelt.dev/listastic/) · [What's new](CHANGELOG.md)

![The Today view with reminders grouped by time of day](docs/images/today.png)

You don't need an account. Lists can stay on this computer.

Copy a reminder and paste it into a [Jotmark](https://github.com/kuiperbelt-dev/cosmic-ext-jotmark) note: it stays live, so you can check it off there or here.

## Install

Add my package source once, and you get updates with the rest of your system:

```sh
curl -LO https://apt.kuiperbelt.dev/kuiperbelt-archive.deb
sudo apt install ./kuiperbelt-archive.deb
sudo apt update
sudo apt install cosmic-ext-listastic cosmic-ext-alerts
```

After that all my apps are in COSMIC Store too.

If you'd rather not add it, download both `.deb` files from the [releases page](https://github.com/kuiperbelt-dev/cosmic-ext-listastic/releases), open a terminal in the folder they're in, and run:

```sh
sudo apt install ./cosmic-ext-listastic_*_amd64.deb ./cosmic-ext-alerts_*_amd64.deb
```

On Fedora:

```sh
sudo curl -Lo /etc/yum.repos.d/kuiperbelt.repo \
  https://dnf.kuiperbelt.dev/kuiperbelt.repo
sudo dnf install cosmic-ext-listastic cosmic-ext-alerts
```

It's for Pop!_OS, Ubuntu 24.04 or newer, Debian 13, and Fedora 44 and 45, on 64-bit Intel and AMD processors. Listastic is made for COSMIC. `cosmic-ext-alerts` is what shows the notifications.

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
- Google Tasks stores only the title, notes, date and whether it's done. A time, a repeat and everything else stays on this computer, so your phone won't remind you at that time.
- Microsoft To Do doesn't store priority, subtasks, flags or sections. Those stay on this computer too.
- Other apps don't show sections.
- Subtasks go one level deep.
- Notifications need COSMIC. On other desktops, Evolution's reminders can show them.
- Quick add reads English words only, and the app is in English.

## Privacy and files

Listastic doesn't collect anything and makes no network connections of its own. Your reminders are kept and synced by Evolution Data Server, a part of the system that other apps use too, and it talks to your accounts. Listastic never sees your password.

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

`tools/build-deb.sh` makes both packages. Run it on Ubuntu 24.04 with Rust installed; it gets the rest with `apt`.

## Feedback and contributing

My apps don't phone home, so I only know what you tell me. What broke, what's missing, what gets on your nerves? [Send feedback](https://kuiperbelt.dev/feedback/) or open an [issue](https://github.com/kuiperbelt-dev/cosmic-ext-listastic/issues). Tell me if you like something, too.

If you like to tinker, it's all here. Take Listastic apart, build your own version, send me a pull request. [docs/DESIGN.md](docs/DESIGN.md) explains how it works inside.

## License

[GPL-3.0-or-later](LICENSE). The package includes some GPL-3.0-only code from COSMIC, so the package as a whole is GPL-3.0. [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md) lists everything built into it.

COSMIC is a trademark of System76, Inc. Listastic is an independent project and is not affiliated with or endorsed by System76.

This project was written with substantial help from AI coding tools, and reviewed and tested by a human.
