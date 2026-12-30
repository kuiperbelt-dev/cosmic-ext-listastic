//! The alert service (`cosmic-ext-alerts`): starting it, and telling it that a reminder was snoozed or dealt
//! with. The service owns the snooze and dismiss state EDS shares with other programs. Starting it and the
//! choice of who alerts are `eds_calendar::alerts`, shared with Calendar.

use std::time::Duration;

use eds_calendar::alerts::{Service, address};

use cosmic_ext_log::warning;

const TIMEOUT: Duration = Duration::from_secs(5);
/// Starting a systemd unit can take a while.
const START_TIMEOUT: Duration = Duration::from_secs(20);

/// Starts the service if it is not running; outside COSMIC nothing is started. A service that runs has
/// decided who alerts by the time this answers.
pub async fn start() -> Service {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").ok();
    let service =
        tokio::task::spawn_blocking(move || eds_calendar::alerts::start(None, desktop.as_deref()));
    let service = match tokio::time::timeout(START_TIMEOUT, service).await {
        Ok(Ok(service)) => service,
        _ => {
            warning!("alerts-missing", "The alert service did not start in time");
            Service::Missing
        }
    };
    match service {
        Service::Running => {
            // Answered once the service has decided.
            let _ = dismiss(Vec::new()).await;
        }
        Service::Missing => warning!("alerts-missing", "The alert service could not be started"),
        Service::NotCosmic => {}
    }
    service
}

/// A reminder as the service knows it: the list's source UID and the task's UID.
pub type Target = (String, String);

async fn call<B>(method: &str, body: &B) -> Result<(), String>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    let go = async {
        let bus = zbus::Connection::session().await?;
        let at = address(&bus).await;
        let reply = bus
            .call_method(Some(at.name), at.path, Some(at.interface), method, body)
            .await?;
        reply.body().deserialize::<u32>()
    };
    match tokio::time::timeout(TIMEOUT, go).await {
        Ok(Ok(0)) => Err("the service holds no such reminder".into()),
        Ok(Ok(_)) => Ok(()),
        Ok(Err(zbus::Error::MethodError(name, _, _))) => Err(name.to_string()),
        Ok(Err(_)) => Err("the service could not be called".into()),
        Err(_) => Err("the service did not answer in time".into()),
    }
}

/// The snoozed tasks, each with when it returns (Unix seconds). Nothing when the service is not running, which
/// this does not start, or is too old to say.
pub async fn snoozed() -> Vec<(Target, i64)> {
    let go = async {
        let bus = zbus::Connection::session().await?;
        let at = address(&bus).await;
        let service = zbus::Proxy::new(&bus, at.name, at.path, at.interface).await?;
        service
            .call_with_flags::<_, _, Vec<(String, String, i64)>>(
                "Snoozed",
                zbus::proxy::MethodFlags::NoAutoStart.into(),
                &(),
            )
            .await
    };
    match tokio::time::timeout(TIMEOUT, go).await {
        Ok(Ok(Some(all))) => all
            .into_iter()
            .map(|(list, uid, until)| ((list, uid), until))
            .collect(),
        _ => Vec::new(),
    }
}

/// Brings the reminders back at `until` (Unix seconds).
pub async fn snooze(targets: Vec<Target>, until: i64) -> Result<(), String> {
    call("Snooze", &(targets, until)).await
}

/// Forgets the reminders, so they do not return.
pub async fn dismiss(targets: Vec<Target>) -> Result<(), String> {
    call("Dismiss", &(targets,)).await
}
