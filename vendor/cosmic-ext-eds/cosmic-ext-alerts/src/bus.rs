//! The session bus: the service's own name, the notification daemon, and evolution-alarm-notify.
//!
//! COSMIC's notification daemon numbers cards from the start each time it starts, so card signals
//! count only from the daemon that currently owns `org.freedesktop.Notifications`. A click on a card
//! sends the `default` action and then closes the card with reason 2; a card posted with expire -1
//! stays about three seconds, then sits in the daemon's history, still clickable.

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use zbus::blocking::{Connection, MessageIterator, fdo::DBusProxy};
use zbus::message::Type as MessageType;
use zbus::names::BusName;
use zbus::zvariant::Value;
use zbus::{MatchRule, fdo::RequestNameFlags, fdo::RequestNameReply};

use crate::cards::Spec;
use crate::handoff::{EAN_NAME, is_ean};
use crate::settings::APP_ID;

pub const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";
const CALL_TIMEOUT: Duration = Duration::from_secs(10);
/// How long an app's call waits for the held reminders to be read. The apps give up after 5 s.
const ANSWER_WITHIN: Duration = Duration::from_secs(4);

/// Something that happened on the bus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    Action {
        sender: String,
        id: u32,
        key: String,
    },
    Closed {
        sender: String,
        id: u32,
        reason: u32,
    },
    /// The owner of the notification service or of evolution-alarm-notify's name changed.
    Owner { name: String, owner: Option<String> },
}

pub const PATH: &str = "/io/github/prestonbrown/cosmic_ext_alerts";

/// What an app asked for through the service's own interface.
pub struct Call {
    /// Tasks as (source UID, task UID).
    pub tasks: Vec<(String, String)>,
    /// Snooze until this time in Unix seconds; none dismisses.
    pub until: Option<i64>,
    /// Takes the number of reminders matched; none when they could not be read by `answer_by`.
    pub reply: async_channel::Sender<Option<u32>>,
    pub answer_by: Instant,
}

struct Apps(Sender<Call>);

impl Apps {
    /// Hands the call on and waits for the count without holding up the connection.
    async fn ask(
        &self,
        tasks: Vec<(String, String)>,
        until: Option<i64>,
    ) -> zbus::fdo::Result<u32> {
        let (reply, count) = async_channel::bounded(1);
        let gone = || zbus::fdo::Error::Failed("the service is stopping".into());
        self.0
            .send(Call {
                tasks,
                until,
                reply,
                answer_by: Instant::now() + ANSWER_WITHIN,
            })
            .map_err(|_| gone())?;
        count
            .recv()
            .await
            .map_err(|_| gone())?
            .ok_or_else(|| zbus::fdo::Error::Failed("the reminders are not read yet".into()))
    }
}

#[zbus::interface(name = "io.github.prestonbrown.CosmicExtAlerts1")]
impl Apps {
    async fn snooze(&self, tasks: Vec<(String, String)>, until: i64) -> zbus::fdo::Result<u32> {
        self.ask(tasks, Some(until)).await
    }

    async fn dismiss(&self, tasks: Vec<(String, String)>) -> zbus::fdo::Result<u32> {
        self.ask(tasks, None).await
    }
}

/// A short word for the log; the error's own text can carry the bus address.
pub fn error_code(e: &zbus::Error) -> String {
    match e {
        zbus::Error::InputOutput(io) => format!("io {:?}", io.kind()),
        zbus::Error::Address(_) => "bad bus address".into(),
        zbus::Error::MethodError(name, _, _) => format!("method error {}", name.as_str()),
        zbus::Error::FDO(e) => format!("fdo {}", fdo_name(e)),
        zbus::Error::Failure(_) => "failure".into(),
        _ => "other".into(),
    }
}

fn fdo_name(e: &zbus::fdo::Error) -> &'static str {
    match e {
        zbus::fdo::Error::ServiceUnknown(_) => "service unknown",
        zbus::fdo::Error::NameHasNoOwner(_) => "no owner",
        zbus::fdo::Error::NoReply(_) => "no reply",
        zbus::fdo::Error::Timeout(_) => "timeout",
        _ => "other",
    }
}

pub struct Bus {
    conn: Connection,
}

impl Bus {
    /// The session bus named by `DBUS_SESSION_BUS_ADDRESS`, with Snooze and Dismiss offered to the apps; each
    /// call goes to `calls`. They are part of the builder because a call that started the service is delivered as
    /// soon as `claim` takes the name: `object_server().at()` returns before zbus reads calls, and one that comes
    /// in between is never answered.
    pub fn session(calls: Sender<Call>) -> zbus::Result<Bus> {
        let conn = zbus::blocking::connection::Builder::session()?
            .method_timeout(CALL_TIMEOUT)
            .serve_at(PATH, Apps(calls))?
            .build()?;
        Ok(Bus { conn })
    }

    /// Takes the service's own name. False when another copy holds it: two copies would alert twice.
    pub fn claim(&self) -> zbus::Result<bool> {
        let reply = DBusProxy::new(&self.conn)?
            .request_name(APP_ID.try_into()?, RequestNameFlags::DoNotQueue.into())?;
        Ok(matches!(
            reply,
            RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner
        ))
    }

    pub fn owner(&self, name: &str) -> Option<String> {
        let bus = DBusProxy::new(&self.conn).ok()?;
        let name = BusName::try_from(name).ok()?;
        bus.get_name_owner(name).ok().map(|o| o.to_string())
    }

    /// Forwards card signals and owner changes to `tx`. Call before reading the current owners, so a
    /// change in between is not missed.
    pub fn listen(&self, tx: Sender<Signal>) -> zbus::Result<()> {
        let rule = MatchRule::builder()
            .msg_type(MessageType::Signal)
            .interface(NOTIFICATIONS)?
            .path(NOTIFICATIONS_PATH)?
            .build();
        let signals = MessageIterator::for_match_rule(rule, &self.conn, Some(64))?;
        let owners = DBusProxy::new(&self.conn)?.receive_name_owner_changed()?;
        let card_tx = tx.clone();
        std::thread::Builder::new()
            .name("cards".into())
            .spawn(move || {
                for msg in signals.flatten() {
                    let header = msg.header();
                    let Some(sender) = header.sender().map(|s| s.to_string()) else {
                        continue;
                    };
                    let signal = match header.member().map(|m| m.as_str()) {
                        Some("ActionInvoked") => msg
                            .body()
                            .deserialize::<(u32, String)>()
                            .ok()
                            .map(|(id, key)| Signal::Action { sender, id, key }),
                        Some("NotificationClosed") => msg
                            .body()
                            .deserialize::<(u32, u32)>()
                            .ok()
                            .map(|(id, reason)| Signal::Closed { sender, id, reason }),
                        _ => None,
                    };
                    if let Some(s) = signal
                        && card_tx.send(s).is_err()
                    {
                        return;
                    }
                }
            })
            .map_err(|e| zbus::Error::InputOutput(std::sync::Arc::new(e)))?;
        std::thread::Builder::new()
            .name("owners".into())
            .spawn(move || {
                for change in owners {
                    let Ok(args) = change.args() else { continue };
                    let name = args.name().as_str();
                    if name != NOTIFICATIONS && name != EAN_NAME {
                        continue;
                    }
                    let owner = args.new_owner().as_ref().map(|o| o.to_string());
                    if tx
                        .send(Signal::Owner {
                            name: name.to_string(),
                            owner,
                        })
                        .is_err()
                    {
                        return;
                    }
                }
            })
            .map_err(|e| zbus::Error::InputOutput(std::sync::Arc::new(e)))?;
        Ok(())
    }

    /// Posts or replaces a card; returns the daemon's id for it.
    pub fn notify(&self, replaces: u32, spec: &Spec) -> zbus::Result<u32> {
        let actions: Vec<&str> = spec
            .actions
            .iter()
            .flat_map(|(k, l)| [k.as_str(), l.as_str()])
            .collect();
        let mut hints: HashMap<&str, Value> = HashMap::new();
        hints.insert("desktop-entry", Value::from(spec.app));
        let app_name = if spec.app == crate::cards::CALENDAR_APP {
            "Calendar"
        } else {
            crate::cards::LISTASTIC_NAME
        };
        let reply = self.conn.call_method(
            Some(NOTIFICATIONS),
            NOTIFICATIONS_PATH,
            Some(NOTIFICATIONS),
            "Notify",
            &(
                app_name,
                replaces,
                spec.app,
                spec.summary.as_str(),
                spec.body.as_str(),
                actions,
                hints,
                -1i32,
            ),
        )?;
        reply.body().deserialize::<u32>()
    }

    /// Sends SIGTERM to the process that owns evolution-alarm-notify's name, if it is that program.
    pub fn stop_ean(&self) -> Result<u32, String> {
        let bus = DBusProxy::new(&self.conn).map_err(|e| error_code(&e))?;
        let name = BusName::try_from(EAN_NAME).map_err(|_| "bad name".to_string())?;
        let pid = bus
            .get_connection_unix_process_id(name)
            .map_err(|e| format!("pid: {}", fdo_name(&e)))?;
        let comm = std::fs::read_to_string(format!("/proc/{pid}/comm"))
            .map_err(|e| format!("comm: {:?}", e.kind()))?;
        if !is_ean(&comm) {
            return Err("the name's owner is another program".into());
        }
        // SAFETY: kill(2) with a pid read just now from the bus and checked against its name.
        let rc = unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
        if rc != 0 {
            return Err(format!(
                "kill: {:?}",
                std::io::Error::last_os_error().kind()
            ));
        }
        Ok(pid)
    }
}
