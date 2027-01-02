//! Sidebar of the window.

use super::*;
use crate::app::sync::paused;
use std::collections::HashMap;

fn tile<'a>(s: SmartList, count: Option<usize>, selected: bool) -> Element<'a, Message> {
    let sp = theme::spacing();
    let top = row::with_capacity(3)
        .align_y(Alignment::Center)
        .push(disc(
            smart_color(s),
            28.0,
            Some(mark(smart_icon(s), 16, smart_color(s))),
        ))
        .push(widget::space::horizontal().width(Length::Fill))
        .push_maybe(count.map(|n| text::title3(n.to_string())));
    button::custom(
        column::with_capacity(2)
            .spacing(sp.space_xxs)
            .push(top)
            .push(text::caption_heading(smart_name(s)).class(theme::Text::Custom(muted))),
    )
    .padding(sp.space_xs)
    .width(Length::Fill)
    .class(button_class(selected, true))
    .on_press(Message::Nav(Nav::Smart(s)))
    .into()
}

/// `alone` when it has the window to itself.
pub(super) fn side_pane(app: &App, alone: bool) -> Element<'_, Message> {
    let sp = theme::spacing();
    let c = smart::counts(&app.tasks, app.now);
    let sel = |s: SmartList| app.search.is_empty() && app.nav == Nav::Smart(s);
    let tiles = column::with_capacity(3)
        .spacing(sp.space_xs)
        .push(
            row::with_capacity(2)
                .spacing(sp.space_xs)
                .push(tile(SmartList::Today, Some(c.today), sel(SmartList::Today)))
                .push(tile(
                    SmartList::Scheduled,
                    Some(c.scheduled),
                    sel(SmartList::Scheduled),
                )),
        )
        .push(
            row::with_capacity(2)
                .spacing(sp.space_xs)
                .push(tile(SmartList::All, Some(c.all), sel(SmartList::All)))
                .push(tile(
                    SmartList::Flagged,
                    Some(c.flagged),
                    sel(SmartList::Flagged),
                )),
        )
        .push(tile(SmartList::Completed, None, sel(SmartList::Completed)));

    // The panel's scroll bar lies over its right edge.
    let tiles = container(tiles).padding([0, sp.space_xxs, 0, 0]);
    let mut rows: Vec<Element<'_, Message>> = vec![tiles.into()];
    // Shown alone, the sidebar has no bar beside it.
    let bars = if alone {
        Vec::new()
    } else {
        app.sign_in_bars()
    };
    // The account's UID tells two accounts of one name apart.
    let mut account: Option<(&str, &str)> = None;
    for (slot, l) in app.lists.iter().enumerate() {
        let (name, uid) = app.list_group(l);
        if account != Some((name, uid)) {
            account = Some((name, uid));
            rows.push(
                container(crate::accounts_view::heading(
                    l.account.clone(),
                    app.sign_ins.trouble(uid),
                    app.sign_ins.link(uid, &bars),
                ))
                .padding([sp.space_xxs, sp.space_s, 0, sp.space_s])
                .into(),
            );
        }
        let selected = app.search.is_empty() && app.nav == Nav::List(l.id.clone());
        // A reminder dragged over the row would be dropped into this list.
        let target = app.drop_list() == Some(l.id.as_str());
        let dragged = app
            .list_drag
            .as_ref()
            .is_some_and(|d| d.moved && d.id == l.id);
        let row = sidebar::row(l.name.clone(), Message::Nav(Nav::List(l.id.clone())))
            .lead(disc(
                list_color(Some(l)),
                20.0,
                Some(mark("view-list-symbolic", 12, list_color(Some(l)))),
            ))
            .count(smart::open_count(&app.tasks, &l.id))
            .open(selected || target || dragged)
            .on_press_down(Message::ListPress(l.id.clone()))
            .id(widget::Id::from(format!("list-{}", l.id)));
        let row = match app.unreached.contains(&l.id) {
            true => row.trail(widget::tooltip(
                icon::from_name("dialog-warning-symbolic").size(16),
                text::body(fl!("list-unreached")),
                widget::tooltip::Position::Bottom,
            )),
            false => row,
        };
        let area = widget::mouse_area(row)
            .on_enter(Message::DragList(l.id.clone(), slot))
            .on_exit(Message::DragListLeave(l.id.clone()))
            .on_right_press(Message::ContextList(l.id.clone()));
        let delete = match app.deletable(&l.id) {
            true => Item::Button(fl!("list-delete"), None, MenuAction::DeleteRowList),
            false => Item::ButtonDisabled(fl!("list-delete"), None, MenuAction::DeleteRowList),
        };
        let menu = vec![
            Item::Button(fl!("menu-list-edit"), None, MenuAction::EditRowList),
            delete,
        ];
        rows.push(
            widget::context_menu(area, Some(widget::menu::items(&HashMap::new(), menu)))
                .on_surface_action(Message::Surface)
                .into(),
        );
    }
    // At the foot, since it belongs to no account, and only while there is something in it or it is open.
    let deleted = (!app.deleted.is_empty() || app.nav == Nav::Deleted).then(|| {
        sidebar::row(fl!("recently-deleted"), Message::Nav(Nav::Deleted))
            .icon("edit-delete-symbolic")
            .count(app.deleted.len())
            .open(app.search.is_empty() && app.nav == Nav::Deleted)
    });
    let foot = column::with_capacity(4)
        .spacing(sp.space_xxs)
        .push_maybe(deleted)
        .push(sidebar::row(fl!("list-add"), Message::ListNew).icon("list-add-symbolic"))
        .push(
            sidebar::row(fl!("menu-accounts"), Message::Menu(MenuAction::Accounts))
                .icon("system-users-symbolic"),
        )
        .push_maybe(app.syncing.lined().then_some(()).and_then(|()| {
            let settings = Message::Menu(MenuAction::Settings);
            app.syncing.panel.status_row(&paused, settings)
        }));
    let width = if alone {
        Length::Fill
    } else {
        Length::Fixed(SIDEBAR_W)
    };
    sidebar::panel(rows, Some(foot.into()), width, false)
}
