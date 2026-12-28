use super::*;

fn raw(uid: &str, data: &str, status: &str) -> RawSource {
    RawSource {
        uid: uid.into(),
        data: data.into(),
        status: status.into(),
    }
}

/// An Online Accounts account `acct` with a calendar `work` and a task list `tasks`, beside a local calendar.
fn sources(work_status: &str) -> Vec<RawSource> {
    vec![
        raw(
            "acct",
            "[Data Source]\nDisplayName=river@example.test\n[Collection]\nBackendName=google\n[GNOME Online Accounts]\nAccountId=g1\n",
            "",
        ),
        raw(
            "work",
            "[Data Source]\nDisplayName=Work\nParent=acct\n[Calendar]\nBackendName=caldav\n",
            work_status,
        ),
        raw(
            "tasks",
            "[Data Source]\nDisplayName=Chores\nParent=acct\n[Task List]\nBackendName=gtasks\n",
            "disconnected",
        ),
        raw(
            "local",
            "[Data Source]\nDisplayName=Personal\nParent=local-stub\n[Calendar]\nBackendName=local\n",
            "",
        ),
        raw(
            "local-stub",
            "[Data Source]\nDisplayName=On This Computer\n",
            "",
        ),
    ]
}

fn goa(attention: bool) -> Vec<Goa> {
    vec![Goa {
        id: "g1".into(),
        provider: "Google".into(),
        attention,
    }]
}

/// The start of a test's clock; `at(n)` is n seconds later.
struct Clock(Instant);

impl Clock {
    fn at(&self, seconds: u64) -> Instant {
        self.0 + Duration::from_secs(seconds)
    }
}

fn book() -> (Book, Clock) {
    let clock = Clock(Instant::now());
    let mut b = Book::default();
    b.set_sources(sources("disconnected"), clock.at(0));
    b.set_goa(goa(false));
    (b, clock)
}

/// The same sources in an account with its own password, which Online Accounts does not hold.
fn password_book(work_status: &str) -> (Book, Clock) {
    let clock = Clock(Instant::now());
    let mut all = sources(work_status);
    all[0].data = all[0]
        .data
        .replace("[GNOME Online Accounts]\nAccountId=g1\n", "");
    let mut b = Book::default();
    b.set_sources(all, clock.at(0));
    (b, clock)
}

fn state(b: &Book, now: Instant) -> State {
    b.accounts(now)[0].state.clone()
}

const NO_KEY: &str =
    "Failed to obtain an access token for \"river\": No credentials found in the keyring";
const REFUSED: &str = "org.gtk.GDBus.UnmappedGError.Quark._g_2dio_2derror_2dquark.Code39";
const OTHER: &str = "org.example.Error";

#[test]
fn attention_needed_means_signed_out_until_it_clears() {
    let (mut b, t) = book();
    b.error("work", NO_KEY, t.at(1));
    b.set_goa(goa(true));
    assert_eq!(state(&b, t.at(1)), State::NeedsSignIn);
    // Signing in again drops what was announced while signed out.
    b.set_goa(goa(false));
    assert_eq!(state(&b, t.at(2)), State::Fine);
}

#[test]
fn signing_in_drops_what_every_source_of_the_account_said_before() {
    let (mut b, t) = book();
    b.set_status("work", "awaiting-credentials", t.at(1));
    b.credentials_required("work", "rejected", OTHER, "Unauthorized", t.at(1));
    b.credentials_required("acct", "error", OTHER, NO_KEY, t.at(1));
    b.error("tasks", "Server said 500", t.at(1));
    b.set_goa(goa(true));
    b.set_goa(goa(false));
    // Only some sources reconnect.
    b.set_status("work", "connected", t.at(11));
    assert_eq!(state(&b, t.at(11)), State::Fine);
    assert_eq!(state(&b, t.at(10_000)), State::Fine);
    // What is still wrong is said again, and counts.
    b.credentials_required("acct", "error", OTHER, NO_KEY, t.at(10_001));
    assert_eq!(state(&b, t.at(10_001)), State::NeedsSignIn);
}

#[test]
fn a_rejected_password_needs_a_sign_in_and_a_later_error_does_not_hide_it() {
    let (mut b, t) = book();
    b.credentials_required("work", "rejected", "", "", t.at(1));
    b.error("work", "Authentication failed", t.at(1));
    assert_eq!(state(&b, t.at(1)), State::NeedsSignIn);
    // The next attempt has begun, and says nothing yet.
    b.set_status("work", "connecting", t.at(2));
    assert_eq!(state(&b, t.at(2)), State::NeedsSignIn);
}

#[test]
fn waiting_for_online_accounts_to_give_a_token_is_not_a_sign_out() {
    let (mut b, t) = book();
    b.set_status("work", "awaiting-credentials", t.at(1));
    assert_eq!(state(&b, t.at(300)), State::Fine);
}

#[test]
fn without_a_network_accounts_are_unreachable_but_a_known_sign_out_still_shows() {
    let (mut b, t) = book();
    b.set_online(false, t.at(1));
    assert_eq!(state(&b, t.at(1)), State::Unreachable);
    b.error("work", "Server said 500", t.at(1));
    assert_eq!(state(&b, t.at(1)), State::Unreachable);
    b.set_goa(goa(true));
    assert_eq!(state(&b, t.at(2)), State::NeedsSignIn);
    b.set_goa(goa(false));
    // What failed while offline is gone once the network is back.
    b.error("work", "Server said 500", t.at(3));
    b.set_online(true, t.at(4));
    assert_eq!(state(&b, t.at(4)), State::Fine);
}

#[test]
fn a_refused_connection_that_eds_calls_rejected_is_not_a_sign_out_in_any_language() {
    for (name, message) in [
        (OTHER, "Could not connect to 127.0.0.1: Connection refused"),
        (REFUSED, "Verbindungsaufbau abgelehnt"),
    ] {
        let (mut b, t) = password_book("awaiting-credentials");
        b.credentials_required("work", "rejected", name, message, t.at(1));
        assert_eq!(state(&b, t.at(1)), State::Unreachable);
        // Trying again, or the network coming back, does not turn it into one.
        b.forget(t.at(20));
        assert_eq!(state(&b, t.at(20)), State::Fine);
        assert_eq!(state(&b, t.at(90)), State::Unreachable);
        b.set_online(false, t.at(100));
        b.set_online(true, t.at(110));
        assert_eq!(state(&b, t.at(200)), State::Unreachable);
    }
}

#[test]
fn a_refresh_token_eds_reports_as_a_refused_connection_is_a_sign_out() {
    let (_, t) = password_book("");
    let mut all = sources("awaiting-credentials");
    all[0].data = all[0]
        .data
        .replace("[GNOME Online Accounts]\nAccountId=g1\n", "");
    all[1].data.push_str("[Authentication]\nMethod=Google\n");
    let mut b = Book::default();
    b.set_sources(all, t.at(0));
    let message = "Failed to refresh access token. Sign to the server again, please.";
    b.credentials_required("work", "rejected", REFUSED, message, t.at(1));
    assert_eq!(state(&b, t.at(1)), State::NeedsSignIn);
}
