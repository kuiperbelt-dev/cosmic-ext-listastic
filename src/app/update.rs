//! How the window answers each message.

use super::editing::FocusedId;
use super::list_order::ListDrag;
use super::*;

impl App {
    fn on_key(&mut self, key: Key, modifiers: Modifiers, captured: bool) -> Task<Message> {
        // A dialog takes every key: nothing behind it acts. Enter presses its main button, unless the
        // button that has the focus already took it.
        if self.dialog_kind().is_some() {
            if !captured && key == Key::Named(keyboard::key::Named::Enter) {
                return self.dialog_accept();
            }
            return Task::none();
        }
        if let Some(a) =
            crate::keys::command(crate::keys::Group::Window, modifiers, &key).and_then(menu_action)
        {
            return self.menu(a);
        }
        // `on_escape` does not hear of an Escape that a field took or that is pressed while a title is edited.
        if key == Key::Named(keyboard::key::Named::Escape)
            && (captured || self.editing.is_some())
            && self.menus.escape(captured)
        {
            return Task::none();
        }
        // A focused field takes Escape for itself; in the list drawer one press still closes the drawer.
        if captured && self.list_edit.is_some() && key == Key::Named(keyboard::key::Named::Escape) {
            self.list_drawer_close();
            return Task::none();
        }
        // The search box takes Escape for itself and lets go of the keyboard: the text goes with that press.
        if captured && key == Key::Named(keyboard::key::Named::Escape) && self.searching_alone() {
            self.search_back();
            return Task::none();
        }
        // Editing a title turns the toolkit's own keys off, and with them its Escape.
        if self.editing.is_some() && key == Key::Named(keyboard::key::Named::Escape) {
            self.edit_done();
            return Task::none();
        }
        if !captured || key == Key::Named(keyboard::key::Named::Tab) {
            return self.list_key_probe(key, modifiers);
        }
        // The search box keeps Enter to itself.
        if key == Key::Named(keyboard::key::Named::Enter) && !self.search.is_empty() {
            return cosmic::iced::runtime::task::widget(FocusedId(None))
                .map(|f| cosmic::Action::App(Message::SearchEnter(f)));
        }
        Task::none()
    }
}

impl App {
    /// A click on `uid` that was meant for the row just checked off or deleted: the second of a double click,
    /// landing on what moved into its place.
    fn slid_under_pointer(&self, uid: &str) -> bool {
        self.clicked_away.as_ref().is_some_and(|(gone, at)| {
            gone != uid
                && at.elapsed() < DOUBLE_CLICK
                && !self
                    .view_sections()
                    .0
                    .iter()
                    .flat_map(|s| &s.rows)
                    .any(|r| self.tasks[r.index].uid == *gone)
        })
    }

    /// The second click of a double click on the circle of a row that stays in view.
    fn clicked_twice(&self, uid: &str) -> bool {
        self.is_leaving(uid)
            && self
                .clicked_away
                .as_ref()
                .is_some_and(|(last, at)| last == uid && at.elapsed() < DOUBLE_CLICK)
    }

    /// A search is on, and nothing that could have taken a key stands over or beside it.
    fn searching_alone(&self) -> bool {
        (self.search_open || !self.search.is_empty())
            && self.drawer.is_none()
            && self.selected.is_none()
            && self.quick.is_none()
            && self.section_text.is_none()
            && self.section_edit.is_none()
            && self.editing.is_none()
    }
}

impl App {
    pub(super) fn update_inner(&mut self, message: Message) -> Task<Message> {
        // The detail pane's fields take nothing while the reminder's list is unread: what was typed there
        // would be thrown away.
        if message.edits_the_selected()
            && self
                .selected_task()
                .is_some_and(|t| self.stale.contains(&t.list))
        {
            return Task::none();
        }
        match message {
            Message::Nav(n) => {
                if self.list_drag.as_ref().is_some_and(|d| d.moved) {
                    return Task::none();
                }
                self.search.clear();
                self.search_open = false;
                self.sidebar_open = false;
                self.section_text = None;
                self.section_edit = None;
                self.nav = n;
                self.wanted = None;
                self.set_selected(None);
            }
            Message::Select(uid) => {
                self.wanted = None;
                if self.drag.as_ref().is_some_and(|d| d.moved) {
                    return Task::none();
                }
                let now = std::time::Instant::now();
                let twice = self
                    .last_click
                    .take()
                    .is_some_and(|(u, at)| u == uid && now.duration_since(at) < DOUBLE_CLICK);
                if twice {
                    return self.edit_start(&uid);
                }
                self.last_click = Some((uid.clone(), now));
                let same = self.selected.as_deref() == Some(&uid);
                self.set_selected(if same { None } else { Some(uid) });
            }
            Message::ContextRow(uid) => self.context.row = Some(uid),
            Message::ContextList(id) => self.context.list = Some(id),
            Message::ContextOpen(open) => self.context.open = open,
            Message::Check(uid) => {
                if !self.slid_under_pointer(&uid) && !self.clicked_twice(&uid) {
                    self.check(&uid);
                    self.clicked_away = Some((uid, std::time::Instant::now()));
                }
            }
            Message::Search(s) => self.search = s,
            // The cross of a narrow window's box closes it when there is nothing to clear.
            Message::SearchClear => self.search_back(),
            Message::FocusSearch => return widget::text_input::focus(self.search_id.clone()),
            Message::QuickOpen => return self.menu(MenuAction::NewReminder),
            Message::QuickAction(a) => self.quick_action(a),
            Message::QuickSubmit => return self.quick_submit(),
            Message::QuickClose => self.quick_close(),
            Message::ToggleCompleted => return self.menu(MenuAction::ToggleCompleted),
            Message::Title(s) => {
                if let Some(uid) = self.selected.clone() {
                    return self.edit_text(&uid, |t| t.title = s);
                }
            }
            Message::NotesAction(action) => return self.notes_action(action),
            Message::Flag(on) => {
                if let Some(uid) = self.selected.clone() {
                    self.edit(&uid, |t| t.flagged = on);
                }
            }
            Message::Priority(p) => {
                if let Some(uid) = self.selected.clone() {
                    self.edit(&uid, |t| t.priority = p);
                }
            }
            Message::DatePreset(p) => {
                let today = self.now.date();
                let date = match p {
                    DatePreset::Today => today,
                    DatePreset::Tomorrow => today + chrono::Duration::days(1),
                    DatePreset::NextWeek => {
                        use chrono::Datelike;
                        today
                            + chrono::Duration::days(
                                7 - today.weekday().num_days_from_monday() as i64,
                            )
                    }
                };
                self.apply_date(date);
                return self.close_picker();
            }
            Message::DueInput(field, s) => return self.due_input(field, s),
            Message::DueRead(field, seq) => {
                if seq == self.read_seq {
                    self.due_read(field, false);
                }
            }
            Message::DueSubmit(field) => self.due_read(field, true),
            Message::DueLeft(field) => self.due_left(field),
            Message::DateClear => self.set_due(None),
            Message::TimeClear => {
                if let Some(date) = self.selected_task().and_then(|t| t.due).map(|d| d.date()) {
                    self.set_due(Some(Due::Date(date)));
                }
            }
            Message::PickerToggle => return self.toggle_picker(),
            Message::PickerStep(months) => {
                self.picker = self.picker.map(|d| mini_month::months_later(d, months));
            }
            Message::PickerKey(action) => return self.picker_key(action),
            Message::PickerSelect(date) => {
                self.apply_date(date);
                return self.close_picker();
            }
            Message::Notify(minutes) => {
                if let Some(uid) = self.selected.clone() {
                    self.edit(&uid, |t| t.choose_notify(minutes));
                }
            }
            Message::Repeat(i) => {
                if let Some(uid) = self.selected.clone()
                    && let Some(rows) = self.repeat_rows()
                    // The row already shown keeps the rule as it is stored.
                    && i != rows.selected
                    && let Some(choice) = repeat_choices().into_iter().nth(i)
                {
                    // A repeat counts from a date; without one it would never come round.
                    // A finished reminder keeps its dates; its series starts from today.
                    if choice.is_some()
                        && self
                            .selected_task()
                            .is_some_and(|t| t.due.is_none() && !t.done)
                    {
                        self.apply_date(self.now.date());
                    }
                    self.edit(&uid, |t| t.repeat = choice);
                }
            }
            Message::MoveToList(i) => {
                let target = self
                    .lists
                    .iter()
                    .filter(|l| l.caps.writable)
                    .nth(i)
                    .map(|l| l.id.clone());
                if let (Some(target), Some(uid)) = (target, self.selected.clone()) {
                    self.move_to_list(&uid, &target);
                }
            }
            Message::Section(s) => {
                if let Some(uid) = self.selected.clone() {
                    let s = s.trim_start().to_string();
                    return self.edit_text(&uid, |t| t.section = Some(s).filter(|s| !s.is_empty()));
                }
            }
            Message::SubtaskInput(s) => self.subtask_text = s,
            Message::SubtaskAdd => self.add_subtask(),
            Message::DetailClose => self.set_selected(None),
            Message::Leave(wait) => self.leave(wait),
            Message::Left(wait) => self.left(wait),
            Message::Delete => {
                if let Some(uid) = self.selected.clone()
                    && !self.slid_under_pointer(&uid)
                {
                    self.delete_selected();
                    self.clicked_away = Some((uid, std::time::Instant::now()));
                }
            }
            Message::Flush(seq) => {
                if seq == self.save_seq {
                    self.flush();
                }
            }
            // Drawing is all it asks for.
            Message::SignDue => {}
            Message::Focused => {
                self.set_clock(eds_calendar::clock::from_env());
                self.syncing.focused();
            }
            Message::Sync(msg) => return self.sync_message(msg),
            Message::Tick => {
                self.now = crate::now();
                let settings = self.drawer == Some(Drawer::Settings);
                return Task::batch([self.check_alerts_again(settings), self.ask_snoozed()]);
            }
            Message::AlertsStarted(service) => return self.alerts_started(service),
            Message::CloseAlertsLine => self.close_alerts_line(),
            Message::AlertsChecked(service, running) => {
                self.alerts_checked(service, running);
                return self.ask_snoozed();
            }
            Message::Snoozes(all) => self.snoozed = all.into_iter().collect(),
            Message::AlertsFrom(who) => return self.choose_alerter(who),
            Message::AlerterChosen(chosen) => return self.alerter_chosen(chosen),
            Message::QuitNow => self.end(),
            Message::SettingsList(i) => {
                if let Some(id) = self
                    .lists
                    .iter()
                    .filter(|l| l.caps.writable)
                    .nth(i)
                    .map(|l| l.id.clone())
                {
                    self.settings.default_list = Some(id);
                    self.save_settings();
                }
            }
            Message::StoreChanged => {
                self.flush();
                self.worker.reload();
            }
            Message::Accounts(list) => {
                if self.sign_ins.set(list) {
                    cosmic_ext_log::debug!("account-back", "an account works again");
                    self.read_again();
                }
            }
            Message::CloseSignIn(uid) => self.sign_ins.close(&uid),
            Message::Stored(done) => return self.stored(*done),
            Message::MigrateStart => self.migrate_start(),
            Message::MigrateRetry => {
                self.migrate = migrate::pending_offer(&crate::data_dir()).map(MigrateState::Offer);
                self.migrate_start();
            }
            Message::MigrateLater | Message::MigrateClose => {
                self.migrate = None;
                return self.dialog_closed();
            }
            Message::MigrateNever => {
                self.migrate_never();
                return self.dialog_closed();
            }
            Message::ListDefault(on) => {
                // Quick add always has a default list: choosing another one is how this one stops being it.
                let current = self.default_list().map(|l| l.id.clone());
                if let Some(e) = self.list_edit.as_mut()
                    && (on || e.id != current)
                {
                    e.default = on;
                }
                self.save_list_edit();
            }
            Message::AccountsDialogClose => {
                self.accounts_missing = false;
                return self.dialog_closed();
            }
            Message::DialogFrom(focused) => return self.dialog_from(focused),
            Message::ColorCustom => return self.color_custom(),
            Message::ColorMix(u) => return self.color_mix(u),
            Message::ColorUse => return self.color_use(),
            Message::ColorCancel => {
                self.mixing = None;
                return self.dialog_closed();
            }
            Message::Copy(text) => return cosmic::iced::clipboard::write(text),
            Message::Menu(a) => return self.menu(a),
            Message::Sidebar(open) => self.sidebar_open = open,
            Message::DrawerClose => self.close_drawer(),
            Message::OpenUrl(url) => {
                if let Err(e) = std::process::Command::new("xdg-open").arg(url).spawn() {
                    cosmic_ext_log::error!(
                        "open-failed",
                        "The link could not be opened: {:?}",
                        e.kind()
                    );
                }
            }
            Message::Key {
                key,
                modifiers,
                captured,
            } => return self.on_key(key, modifiers, captured),
            Message::ListKey {
                key,
                modifiers,
                focused,
            } => return self.list_key(key, modifiers, focused),
            Message::EditEnter => return self.edit_enter(),
            Message::EditDone => self.edit_done(),
            Message::DragStart(uid) => self.drag = Some(editing::Drag::new(uid)),
            Message::DragOver(uid) => self.drag_over(&uid),
            Message::DragEnd => {
                self.drag_end();
                self.list_drag_end();
            }
            Message::DragOut => self.drag_left(),
            Message::ListPress(id) => self.list_drag = Some(ListDrag { id, moved: false }),
            Message::DragSection(name) => self.drag_into_section(&name),
            Message::DragList(id, slot) => {
                self.drag_list_to(slot);
                if let Some(d) = self.drag.as_mut() {
                    d.list = Some(id);
                }
            }
            Message::DragListLeave(id) => {
                if let Some(d) = self.drag.as_mut()
                    && d.list.as_ref() == Some(&id)
                {
                    d.list = None;
                }
            }
            Message::SectionFold(name) => self.section_fold(name),
            Message::OverdueFold => self.overdue_fold(),
            Message::SearchEnter(focused) => {
                if focused.as_ref() == Some(&self.search_id) {
                    return self.search_first();
                }
            }
            Message::SectionEditOpen(name) => return self.section_edit_open(name),
            Message::SectionEditInput(s) => {
                if let Some(e) = self.section_edit.as_mut() {
                    e.text = s;
                }
            }
            Message::SectionEditSave => self.section_rename(),
            Message::SectionEditClose => self.section_edit = None,
            Message::SectionDelete => self.section_delete(),
            Message::SectionNew(open) => {
                self.section_text = open.then(String::new);
                if open {
                    return widget::text_input::focus(self.section_id.clone());
                }
            }
            Message::SectionInput(s) => self.section_text = Some(s),
            Message::SectionAdd => self.section_add(),
            Message::ListNew => return self.list_new(),
            Message::ListOpen(id) => return self.list_open(&id),
            Message::ListName(s) => {
                if let Some(e) = self.list_edit.as_mut() {
                    e.name = s;
                }
                self.list_name_seq += 1;
                let seq = self.list_name_seq;
                return cosmic::task::future(async move {
                    tokio::time::sleep(SAVE_AFTER).await;
                    Message::ListFlush(seq)
                });
            }
            Message::ListFlush(seq) => {
                if seq == self.list_name_seq {
                    self.save_list_edit();
                }
            }
            Message::ListColor(c) => {
                if let Some(e) = self.list_edit.as_mut() {
                    e.color = Some(c);
                }
                self.save_list_edit();
            }
            Message::ListSave => return self.list_save(),
            Message::ListDelete => return self.list_delete(),
            Message::ListUndo(id, n) => {
                self.close_toast(id);
                return self.list_undo(n);
            }
            Message::ListReopen(id, n) => {
                self.close_toast(id);
                return self.list_reopen(n);
            }
            Message::Undo(id, n) => {
                self.close_toast(id);
                self.undo(Some(n));
            }
            Message::ListDrawerClose => self.list_drawer_close(),
            Message::Restore(id) => self.restore(&id),
            Message::PurgeAsk(which) => return self.purge_ask(which),
            Message::Purge => return self.purge(),
            Message::PurgeKeep => {
                self.purge_ask = None;
                return self.dialog_closed();
            }
            Message::RepeatYes(n) => self.repeat_yes(n),
            Message::RepeatOpen(n) => return self.repeat_open(n),
            Message::RepeatUndo(n) => self.repeat_undo(n),
            Message::RepeatClose(n) => self.repeat_close(n),
            Message::CloseToast(id) => self.close_toast(id),
            Message::Scrap(msg) => return self.scrap_message(msg),
            Message::Surface(a) => self.menus.send(a),
        }
        Task::none()
    }
}
