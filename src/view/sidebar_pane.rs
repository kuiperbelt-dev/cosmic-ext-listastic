//! Sidebar of the window.

use super::*;

fn tile<'a>(s: SmartList, count: Option<usize>, selected: bool) -> Element<'a, Message> {
    let sp = theme::spacing();
    let top = row::with_capacity(3)
        .align_y(Alignment::Center)
        .push(disc(
            smart_color(s),
            28.0,
            Some(icon::from_name(smart_icon(s)).size(16).into()),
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
pub(super) fn sidebar(app: &App, alone: bool) -> Element<'_, Message> {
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

    let mut lists = column::with_capacity(8).spacing(sp.space_xxxs);
    // Shown alone, the sidebar has no bar beside it.
    let bars = if alone {
        Vec::new()
    } else {
        app.sign_in_bars()
    };
    // The account's UID tells two accounts of one name apart.
    let mut account: Option<(&str, &str)> = None;
    for l in &app.lists {
        // This computer is one heading, also with a list in it that has a password of its own.
        let uid = if l.account == reminders_core::store::LOCAL_ACCOUNT {
            ""
        } else {
            app.list_accounts.get(&l.id).map_or("", String::as_str)
        };
        if account != Some((l.account.as_str(), uid)) {
            account = Some((l.account.as_str(), uid));
            lists = lists.push(
                container(crate::accounts_view::heading(
                    l.account.clone(),
                    app.sign_ins.trouble(uid),
                    app.sign_ins.link(uid, &bars),
                ))
                .padding([sp.space_s, sp.space_xs, sp.space_xxxs, sp.space_xs]),
            );
        }
        let selected = app.search.is_empty() && app.nav == Nav::List(l.id.clone());
        let r = row::with_capacity(3)
            .spacing(sp.space_xs)
            .align_y(Alignment::Center)
            .push(disc(
                list_color(Some(l)),
                24.0,
                Some(icon::from_name("view-list-symbolic").size(14).into()),
            ))
            .push(one_line(text::body(l.name.clone())).width(Length::Fill))
            .push(text::caption(
                smart::open_count(&app.tasks, &l.id).to_string(),
            ));
        // A reminder dragged over the row would be dropped into this list.
        let target = app.drop_list() == Some(l.id.as_str());
        let item = button::custom(r)
            .padding([sp.space_xxs, sp.space_xs])
            .width(Length::Fill)
            .class(row_button(selected || target))
            .on_press(Message::Nav(Nav::List(l.id.clone())));
        lists = lists.push(
            widget::mouse_area(item)
                .on_enter(Message::DragList(l.id.clone()))
                .on_exit(Message::DragListLeave(l.id.clone())),
        );
    }
    let link = |name: &'static str, label: String, on_press: Message| {
        button::custom(
            row::with_capacity(2)
                .spacing(sp.space_xs)
                .align_y(Alignment::Center)
                .push(icon::from_name(name).size(16))
                .push(text::body(label).class(theme::Text::Custom(accent_text))),
        )
        .padding([sp.space_xxs, sp.space_xs])
        .class(row_button(false))
        .on_press(on_press)
    };
    column::with_capacity(3)
        .width(if alone {
            Length::Fill
        } else {
            Length::Fixed(SIDEBAR_W)
        })
        .spacing(sp.space_xs)
        .push(tiles)
        .push(widget::scrollable(lists).height(Length::Fill))
        .push(
            widget::flex_row(vec![
                link("list-add-symbolic", fl!("list-add"), Message::ListNew).into(),
                link(
                    "system-users-symbolic",
                    fl!("menu-accounts"),
                    Message::Menu(MenuAction::Accounts),
                )
                .into(),
            ])
            .spacing(sp.space_xxs),
        )
        .into()
}
