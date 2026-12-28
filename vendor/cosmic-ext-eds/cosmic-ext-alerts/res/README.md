Install locations (`just install`):

| File | Installed as |
|---|---|
| `cosmic-ext-alerts.service` | `/usr/lib/systemd/user/cosmic-ext-alerts.service` |
| `dev.kuiperbelt.Alerts.service` | `/usr/share/dbus-1/services/` |
| `io.github.prestonbrown.cosmic_ext_alerts.service` | `/usr/share/dbus-1/services/`, for apps of the releases before |
| `dev.kuiperbelt.Alerts.desktop` | `/etc/xdg/autostart/` |
| `org.gnome.Evolution-alarm-notify.desktop` | not installed: the service writes it to `~/.config/autostart/` itself (see docs/ALERTS.md) |

Runtime libraries: libecal-2.0-3, libedataserver-1.2-27, libglib2.0-0.
