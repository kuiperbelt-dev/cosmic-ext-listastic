//! Programs and services of different releases, which know the service by different names.

use eds_calendar::alerts::{ADDRESSES, Service as Found, address, start};
use zbus::fdo::RequestNameFlags;

use super::*;

fn owner(conn: &Connection, name: &str) -> String {
    let reply = conn
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "GetNameOwner",
            &(name,),
        )
        .unwrap();
    reply.body().deserialize().unwrap()
}

#[test]
fn an_app_of_an_earlier_release_reaches_the_service_by_its_old_names() {
    let rig = Rig::start();
    let _service = Service::start(&rig);
    let conn = bus(&rig);
    assert_eq!(owner(&conn, OLD_SERVICE_NAME), owner(&conn, SERVICE_NAME));
    let none: &[(&str, &str)] = &[];
    let reply = conn
        .call_method(
            Some(OLD_SERVICE_NAME),
            "/io/github/prestonbrown/cosmic_ext_alerts",
            Some("io.github.prestonbrown.CosmicExtAlerts1"),
            "Dismiss",
            &(none,),
        )
        .unwrap();
    assert_eq!(reply.body().deserialize::<u32>().unwrap(), 0);
}

/// A service of an earlier release, which takes only the old name, is running.
#[test]
fn beside_a_service_of_an_earlier_release_this_one_ends_and_apps_call_the_old_one() {
    let rig = Rig::start();
    let earlier = bus(&rig);
    earlier
        .request_name_with_flags(OLD_SERVICE_NAME, RequestNameFlags::DoNotQueue.into())
        .unwrap();
    add_event(&rig, "late", "Missed sync", -120);
    let fake = Fake::start(&rig.bus);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cosmic-ext-alerts"));
    cmd.env_clear().envs(rig_env(&rig));
    cmd.env("XDG_CURRENT_DESKTOP", "COSMIC");
    let mut child = cmd.spawn().unwrap();
    let mut ended = None;
    wait_for("the second copy to end", Duration::from_secs(20), || {
        ended = child.try_wait().unwrap();
        ended.is_some()
    });
    assert!(ended.unwrap().success());
    fake.none_for(QUIET);
    assert!(!has_owner(&bus(&rig), SERVICE_NAME));
    assert_eq!(start(Some(&rig.bus), Some("COSMIC")), Found::Running);
    let asked = async_io::block_on(async {
        let conn = zbus::connection::Builder::address(rig.bus.as_str())?
            .build()
            .await?;
        Ok::<_, zbus::Error>(address(&conn).await)
    });
    assert_eq!(asked.unwrap(), ADDRESSES[1]);
}
