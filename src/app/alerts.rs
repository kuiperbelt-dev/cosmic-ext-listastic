//! Who shows alerts, as the window knows it: the shared alert service, the choice in Settings and whether
//! Evolution's notifier runs.

use std::path::PathBuf;
use std::time::Duration;

use cosmic::app::Task;
use eds_calendar::alerts::{self, Alerter, Chosen, Files, Service, Status};

use super::{App, Message, log};
use crate::fl;

/// How long Evolution's notifier may take to appear on the bus.
pub(super) const START_WAIT: Duration = Duration::from_secs(10);

/// What the window knows about alerts.
pub struct Alerts {
    /// None until the bus has answered, and with a store that raises no alerts.
    pub service: Option<Service>,
    pub alerter: Alerter,
    /// Whether Evolution's notifier is on the bus.
    pub running: bool,
    /// None until the bus has been asked.
    pub status: Option<Status>,
    /// Evolution's notifier is being started.
    pub starting: bool,
    /// What the last choice in Settings could not do.
    pub note: Option<String>,
    files: Option<Files>,
}

/// Why the window says that alerts are missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Silence {
    /// Evolution is chosen and its notifier does not run.
    Off,
    /// On COSMIC without the service.
    Missing,
    /// Not on COSMIC, where the service does not run.
    OtherDesktop,
}

impl Alerts {
    pub fn load() -> Alerts {
        let files = Files::from_env();
        Alerts {
            service: None,
            alerter: files.as_ref().map(Files::alerter).unwrap_or_default(),
            running: false,
            status: None,
            starting: false,
            note: None,
            files,
        }
    }

    /// Whether nothing shows alerts, and why.
    pub fn silence(&self) -> Option<Silence> {
        match self.service? {
            Service::NotCosmic => (!self.running).then_some(Silence::OtherDesktop),
            _ if self.starting => None,
            _ if self.status == Some(Status::EvolutionOff) => Some(Silence::Off),
            Service::Missing => (!self.running).then_some(Silence::Missing),
            Service::Running => None,
        }
    }

    /// Takes in what the bus says.
    fn checked(&mut self, service: Service, running: bool) {
        if self.starting {
            return;
        }
        self.service = Some(service);
        self.running = running;
        if let Some(files) = &self.files {
            let status = alerts::status(files, running);
            if self.status != Some(status) {
                log(&format!("alerts: {status:?}, service {service:?}"));
            }
            self.status = Some(status);
            self.alerter = files.alerter();
        }
    }
}

/// What the line in the window says: the line about the missing service only while some open reminder has
/// a time, and never again once closed.
pub fn window_line(silence: Option<Silence>, timed: bool, closed: bool) -> Option<Silence> {
    silence.filter(|s| *s != Silence::Missing || (timed && !closed))
}

/// Evolution's notifier; `LISTASTIC_EVOLUTION_NOTIFY` names a stand-in for the check scripts.
fn program() -> PathBuf {
    std::env::var_os("LISTASTIC_EVOLUTION_NOTIFY")
        .map(PathBuf::from)
        .unwrap_or_else(|| alerts::EVOLUTION_PROGRAM.into())
}

/// Starts the service off the window's thread.
pub(super) fn start() -> Task<Message> {
    cosmic::task::future(async { Message::AlertsStarted(crate::alerts::start().await) })
}

async fn evolution_running() -> bool {
    tokio::task::spawn_blocking(|| alerts::evolution_running(None))
        .await
        .unwrap_or(false)
}

impl App {
    pub(super) fn alerts_started(&mut self, service: Service) -> Task<Message> {
        log(&format!("alert service: {service:?}"));
        cosmic::task::future(
            async move { Message::AlertsChecked(service, evolution_running().await) },
        )
    }

    /// Asks, off the window's thread, whether alerts work: that the service is on the bus, starting it if
    /// it is not, and whether Evolution's notifier runs.
    pub(super) fn check_alerts(&self) -> Task<Message> {
        if self.alerts.service.is_none() {
            return Task::none();
        }
        cosmic::task::future(async {
            let service = crate::alerts::start().await;
            Message::AlertsChecked(service, evolution_running().await)
        })
    }

    /// [`Self::check_alerts`] on the clock's tick, when the shared rule asks for it.
    pub(super) fn check_alerts_again(&self, settings_shown: bool) -> Task<Message> {
        let due = (self.alerts.files.as_ref())
            .is_some_and(|f| f.keeps_checking(settings_shown, self.alerts.status));
        match due {
            true => self.check_alerts(),
            false => Task::none(),
        }
    }

    pub(super) fn alerts_checked(&mut self, service: Service, running: bool) {
        self.alerts.checked(service, running);
    }

    pub(super) fn choose_alerter(&mut self, alerter: Alerter) -> Task<Message> {
        let Some(files) = self.alerts.files.clone() else {
            return Task::none();
        };
        if self.alerts.starting {
            return Task::none();
        }
        self.alerts.starting = true;
        self.alerts.note = None;
        self.alerts.alerter = alerter;
        cosmic::task::future(async move {
            let chosen = tokio::task::spawn_blocking(move || {
                alerts::choose(&files, alerter, || {
                    alerts::start_evolution(None, &program(), START_WAIT)
                })
                .map_err(|e| e.kind())
            })
            .await
            .unwrap_or(Err(std::io::ErrorKind::Other));
            Message::AlerterChosen(chosen)
        })
    }

    /// What the choice came to. Settings shows the choice and who alerts; this adds what went wrong. A
    /// window that was closed while the choice was open ends now.
    pub(super) fn alerter_chosen(
        &mut self,
        chosen: Result<Chosen, std::io::ErrorKind>,
    ) -> Task<Message> {
        self.alerts.starting = false;
        if self.quitting {
            return self.quit();
        }
        if let Some(f) = &self.alerts.files {
            self.alerts.alerter = f.alerter();
        }
        match chosen {
            Err(e) => {
                log(&format!("alert choice not saved: {e:?}"));
                self.deferred_toast(fl!("alerts-not-saved"));
            }
            Ok(Chosen::NotStarted { kept }) => {
                log("Evolution's notifier did not start");
                self.alerts.note = Some(match kept {
                    Alerter::Cosmic => fl!("alerts-not-started"),
                    Alerter::Evolution => fl!("alerts-not-started-off"),
                });
            }
            Ok(Chosen::Saved) => {}
        }
        self.check_alerts()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_for_the_missing_service_needs_a_time_and_stays_closed() {
        let missing = Some(Silence::Missing);
        assert_eq!(window_line(missing, true, false), missing);
        assert_eq!(window_line(missing, false, false), None);
        assert_eq!(window_line(missing, true, true), None);
        let off = Some(Silence::Off);
        assert_eq!(window_line(off, false, true), off);
        assert_eq!(window_line(None, true, false), None);
    }

    #[test]
    fn a_line_is_shown_only_when_nothing_shows_alerts() {
        let said = |service, running, status| {
            let mut a = Alerts::load();
            a.service = service;
            a.running = running;
            a.status = status;
            a.silence()
        };
        let off = Some(Status::EvolutionOff);
        let cosmic = Some(Status::Cosmic);
        assert_eq!(said(None, false, None), None);
        assert_eq!(said(Some(Service::Running), false, cosmic), None);
        assert_eq!(said(Some(Service::Running), false, off), Some(Silence::Off));
        assert_eq!(said(Some(Service::Missing), false, off), Some(Silence::Off));
        assert_eq!(
            said(Some(Service::Missing), false, cosmic),
            Some(Silence::Missing)
        );
        assert_eq!(said(Some(Service::Missing), true, cosmic), None);
        assert_eq!(
            said(Some(Service::NotCosmic), false, off),
            Some(Silence::OtherDesktop)
        );
        assert_eq!(said(Some(Service::NotCosmic), true, cosmic), None);
    }
}
