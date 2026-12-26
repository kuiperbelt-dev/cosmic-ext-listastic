//! One card when an online account is signed out. It is posted once per sign-out: the accounts already
//! told about are kept on disk, so a restart does not repeat it.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eds_calendar::health::{Account, State, label};

use crate::cards::{CALENDAR_APP, OPEN, Spec};

/// How long an account has to stay signed out before a card says so: EDS passes through a waiting state
/// while it connects.
pub const SETTLE: Duration = Duration::from_secs(10);
/// How long an account has to work before a later sign-out is a new one. Online Accounts calls every account
/// fine when it starts, at each login, until it has checked them.
pub const FORGET: Duration = Duration::from_secs(120);
/// The program that signs an account in again.
const ACCOUNTS_PROGRAM: &str = "gnome-online-accounts-gtk";

pub struct SignIns {
    path: PathBuf,
    told: BTreeSet<String>,
    /// Signed-out accounts not yet told about: since when, the name the card gives, and whether Online
    /// Accounts holds them.
    waiting: HashMap<String, (Instant, String, bool)>,
    /// Accounts told about that work again, or are gone: since when.
    well: HashMap<String, Instant>,
}

impl SignIns {
    pub fn load(state_home: &Path) -> SignIns {
        let path = state_home.join("cosmic-ext-alerts").join("signed-out");
        let told = std::fs::read_to_string(&path)
            .map(|t| t.lines().map(str::to_string).collect())
            .unwrap_or_default();
        SignIns {
            path,
            told,
            waiting: HashMap::new(),
            well: HashMap::new(),
        }
    }

    /// Takes in how the accounts are. Only an account that has worked for a while can be told about anew.
    pub fn update(&mut self, accounts: &[Account], now: Instant) {
        for a in accounts {
            match a.state {
                State::NeedsSignIn if !self.told.contains(&a.uid) => {
                    let name = label(a, accounts);
                    let held = !a.provider.is_empty();
                    self.waiting
                        .entry(a.uid.clone())
                        .or_insert((now, name, held));
                }
                State::NeedsSignIn => {}
                State::Fine | State::Unreachable | State::Error(_) => {
                    self.waiting.remove(&a.uid);
                }
            }
        }
        self.waiting
            .retain(|uid, _| accounts.iter().any(|a| a.uid == *uid));
        for uid in &self.told {
            let state = accounts.iter().find(|a| a.uid == *uid).map(|a| &a.state);
            if state.is_none_or(|s| *s == State::Fine) {
                self.well.entry(uid.clone()).or_insert(now);
            } else {
                self.well.remove(uid);
            }
        }
    }

    /// When [`SignIns::due`] next has something to do.
    pub fn next(&self) -> Option<Instant> {
        let waiting = self.waiting.values().map(|(since, _, _)| *since + SETTLE);
        let well = self.well.values().map(|since| *since + FORGET);
        waiting.chain(well).min()
    }

    /// The cards to post now. Accounts that have worked for long enough are forgotten.
    pub fn due(&mut self, now: Instant) -> (Vec<Spec>, std::io::Result<()>) {
        let due: Vec<String> = self
            .waiting
            .iter()
            .filter(|(_, (since, _, _))| now.duration_since(*since) >= SETTLE)
            .map(|(uid, _)| uid.clone())
            .collect();
        let mut cards = Vec::new();
        for uid in due {
            if let Some((_, name, held)) = self.waiting.remove(&uid) {
                cards.push(card(&name, held));
                self.told.insert(uid);
            }
        }
        let mut forgot = false;
        self.well.retain(|uid, since| {
            let keep = now.duration_since(*since) < FORGET;
            if !keep {
                forgot |= self.told.remove(uid);
            }
            keep
        });
        let saved = if cards.is_empty() && !forgot {
            Ok(())
        } else {
            self.save()
        };
        (cards, saved)
    }

    fn save(&self) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text: String = self.told.iter().map(|u| format!("{u}\n")).collect();
        std::fs::write(&self.path, text)
    }
}

/// An account with a password of its own has nowhere the card could open.
fn card(name: &str, held: bool) -> Spec {
    let (summary, body) = if held {
        (
            format!("{name} needs you to sign in again"),
            "Its calendars and tasks are not being updated.\nClick to open Online Accounts.",
        )
    } else {
        (
            format!("{name} needs its password again"),
            "Its calendars and tasks are not being updated.\nUpdate the password in the app that added it.",
        )
    };
    Spec {
        members: Vec::new(),
        summary,
        body: body.to_string(),
        actions: held
            .then(|| (OPEN.to_string(), "Sign in…".to_string()))
            .into_iter()
            .collect(),
        app: CALENDAR_APP,
        open: held
            .then(|| ACCOUNTS_PROGRAM.to_string())
            .into_iter()
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(uid: &str, state: State) -> Account {
        Account {
            uid: uid.into(),
            name: "river@example.test".into(),
            provider: "Google".into(),
            state,
        }
    }

    fn cards(s: &mut SignIns, now: Instant) -> Vec<String> {
        let (cards, saved) = s.due(now);
        saved.unwrap();
        cards.into_iter().map(|c| c.summary).collect()
    }

    #[test]
    fn a_sign_out_is_told_once_after_it_settles_and_not_again_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let t = Instant::now();
        let out = [account("a", State::NeedsSignIn)];
        let mut s = SignIns::load(dir.path());
        s.update(&out, t);
        assert_eq!(cards(&mut s, t + Duration::from_secs(9)), [""; 0]);
        s.update(&out, t + Duration::from_secs(9));
        assert_eq!(
            cards(&mut s, t + Duration::from_secs(10)),
            ["Google needs you to sign in again"]
        );
        s.update(&out, t + Duration::from_secs(60));
        assert_eq!(cards(&mut s, t + Duration::from_secs(90)), [""; 0]);

        let mut again = SignIns::load(dir.path());
        again.update(&out, t);
        assert_eq!(cards(&mut again, t + Duration::from_secs(90)), [""; 0]);
    }

    #[test]
    fn only_working_for_two_minutes_lets_a_sign_out_be_told_anew() {
        let dir = tempfile::tempdir().unwrap();
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let mut s = SignIns::load(dir.path());
        let out = [account("a", State::NeedsSignIn)];
        s.update(&out, at(0));
        assert_eq!(cards(&mut s, at(20)).len(), 1);
        s.update(&[account("a", State::Unreachable)], at(20));
        assert_eq!(cards(&mut s, at(500)).len(), 0);
        s.update(&out, at(500));
        assert_eq!(cards(&mut s, at(510)).len(), 0);
        // Fine for 119 seconds, as at a login until the account has been checked.
        s.update(&[account("a", State::Fine)], at(600));
        assert_eq!(cards(&mut s, at(719)).len(), 0);
        s.update(&out, at(719));
        assert_eq!(cards(&mut s, at(800)).len(), 0);
        s.update(&[account("a", State::Fine)], at(1000));
        assert_eq!(s.next(), Some(at(1120)));
        assert_eq!(cards(&mut s, at(1120)).len(), 0);
        s.update(&out, at(1121));
        assert_eq!(s.next(), Some(at(1131)));
        assert_eq!(cards(&mut s, at(1131)).len(), 1);
        assert_eq!(s.next(), None);
    }

    #[test]
    fn a_login_that_starts_with_every_account_fine_does_not_repeat_the_card() {
        let dir = tempfile::tempdir().unwrap();
        let t = Instant::now();
        let mut s = SignIns::load(dir.path());
        s.update(&[account("a", State::NeedsSignIn)], t);
        assert_eq!(cards(&mut s, t + Duration::from_secs(10)).len(), 1);

        let mut s = SignIns::load(dir.path());
        s.update(&[account("a", State::Fine)], t);
        s.update(
            &[account("a", State::NeedsSignIn)],
            t + Duration::from_secs(40),
        );
        assert_eq!(cards(&mut s, t + Duration::from_secs(90)).len(), 0);
    }

    #[test]
    fn a_removed_account_is_forgotten_on_disk_too() {
        let dir = tempfile::tempdir().unwrap();
        let t = Instant::now();
        let file = dir.path().join("cosmic-ext-alerts/signed-out");
        let mut s = SignIns::load(dir.path());
        s.update(&[account("a", State::NeedsSignIn)], t);
        assert_eq!(cards(&mut s, t + Duration::from_secs(10)).len(), 1);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "a\n");
        s.update(&[], t + Duration::from_secs(20));
        assert_eq!(cards(&mut s, t + Duration::from_secs(140)).len(), 0);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "");
    }

    #[test]
    fn a_state_that_passes_before_it_settles_is_not_told() {
        let dir = tempfile::tempdir().unwrap();
        let t = Instant::now();
        let mut s = SignIns::load(dir.path());
        s.update(&[account("a", State::NeedsSignIn)], t);
        s.update(&[account("a", State::Fine)], t + Duration::from_secs(2));
        assert_eq!(cards(&mut s, t + Duration::from_secs(30)).len(), 0);
    }

    #[test]
    fn an_account_with_its_own_password_is_not_sent_to_online_accounts() {
        let card = card("Team", false);
        assert_eq!(card.summary, "Team needs its password again");
        assert!(card.open.is_empty() && card.actions.is_empty());
    }
}
