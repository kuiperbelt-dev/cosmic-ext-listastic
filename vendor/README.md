# Code carried in this repository

Do not edit `cosmic-ext-eds/` here. It is a copy of code shared with other apps,
from https://github.com/prestonbrown/cosmic-ext-eds, made by `tools/sync-shared.sh`;
`tools/sync-shared.sh --check` fails when it differs from the source.

| Folder | What it is | Source commit | License |
|---|---|---|---|
| `cosmic-ext-eds/eds-calendar` | Evolution Data Server over D-Bus | cosmic-ext-eds bf04f5027ade20c336c5dffd9db351ba9eae8f7d | GPL-3.0-or-later |
| `cosmic-ext-eds/cosmic-ext-alerts` | the alerts package, with its packaging in `cosmic-ext-eds/debian` | the same | GPL-3.0-or-later |
| `cosmic-ext-eds/account-bar` | the warning bar and mark for an online account that is not working | the same | GPL-3.0-or-later |
| `cosmic-ext-eds/mini-month` | the small month of the sidebar and of the date picker | the same | GPL-3.0-or-later |
| `cosmic-ext-eds/anchored` | the card beside the thing it belongs to | the same | GPL-3.0-or-later |
| `iced_graphics/` | libcosmic's renderer crate with one change, see its `PATCH.md` | not synced | MIT |

The time zone table in `cosmic-ext-eds/eds-calendar/src/winzones.rs` comes from Unicode CLDR
(Unicode License v3).
