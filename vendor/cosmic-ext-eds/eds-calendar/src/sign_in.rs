//! What an app says about its online accounts, over the reports of [`crate::health`]: which signed-out
//! accounts get a bar, which bars were closed, and when the "Sign in…" link stands alone. No UI types:
//! each app finds what of an account it shows, and writes its own text.

use std::collections::HashSet;

use crate::health::{Account, State, label};

/// A signed-out account to say something about. `what` is the app's own: what of the account it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice<T> {
    pub uid: String,
    /// What to call the account; see [`label`].
    pub name: String,
    pub what: T,
}

/// How the lists of a signed-out account stand: task lists, or address books.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lists {
    /// It has none that are shown.
    None,
    /// They still show what was saved.
    Saved,
    /// They came back empty.
    Missing,
}

impl Lists {
    /// From the number of items in each of the account's lists.
    pub fn of(counts: impl IntoIterator<Item = usize>) -> Lists {
        counts.into_iter().fold(Lists::None, |all, n| match n {
            0 if all == Lists::None => Lists::Missing,
            0 => all,
            _ => Lists::Saved,
        })
    }
}

/// The accounts as last reported.
#[derive(Debug, Default)]
pub struct SignIns {
    list: Vec<Account>,
    /// Accounts whose bar was closed during this sign-out.
    closed: HashSet<String>,
}

impl SignIns {
    /// Takes a report. True when an account signs in again that did not before, so everything is worth
    /// reading again. An account that answers with another error has signed in.
    pub fn set(&mut self, list: Vec<Account>) -> bool {
        let now = |uid: &str| list.iter().find(|a| a.uid == uid).map(|a| &a.state);
        let back = self.list.iter().any(|old| match now(&old.uid) {
            Some(State::Fine) => old.state != State::Fine,
            Some(State::Error(_)) => old.state == State::NeedsSignIn,
            _ => false,
        });
        self.closed
            .retain(|uid| !matches!(now(uid), Some(State::Fine | State::Error(_))));
        self.list = list;
        back
    }

    pub fn close(&mut self, uid: &str) {
        self.closed.insert(uid.to_string());
    }

    /// Why the account is not working; None when it is.
    pub fn trouble(&self, uid: &str) -> Option<&State> {
        self.list
            .iter()
            .find(|a| a.uid == uid)
            .map(|a| &a.state)
            .filter(|s| **s != State::Fine)
    }

    /// Whether the account is a Google one. Google's sign-in page asks for access under the name "GNOME",
    /// which is worth saying beforehand.
    pub fn is_google(&self, uid: &str) -> bool {
        self.list
            .iter()
            .any(|a| a.uid == uid && a.provider == "Google")
    }

    /// Whether Online Accounts holds the account, so that signing in there is what helps. Any other account
    /// has a password that was given where it was added.
    pub fn held(&self, uid: &str) -> bool {
        self.list
            .iter()
            .any(|a| a.uid == uid && !a.provider.is_empty())
    }

    /// The signed-out accounts of which `shown` finds something in the app.
    pub fn signed_out<T>(&self, shown: impl Fn(&str) -> Option<T>) -> Vec<Notice<T>> {
        self.list
            .iter()
            .filter(|a| a.state == State::NeedsSignIn)
            .filter_map(|a| {
                Some(Notice {
                    uid: a.uid.clone(),
                    name: label(a, &self.list),
                    what: shown(&a.uid)?,
                })
            })
            .collect()
    }

    /// Those of [`SignIns::signed_out`] whose bar is still wanted.
    pub fn bars<T>(&self, shown: impl Fn(&str) -> Option<T>) -> Vec<Notice<T>> {
        let mut all = self.signed_out(shown);
        all.retain(|n| !self.closed.contains(&n.uid));
        all
    }

    /// Whether the account's own heading offers "Sign in…": Online Accounts holds it, it is signed out and
    /// none of `bars` offers it.
    pub fn link<T>(&self, uid: &str, bars: &[Notice<T>]) -> bool {
        self.held(uid)
            && self.trouble(uid) == Some(&State::NeedsSignIn)
            && !bars.iter().any(|n| n.uid == uid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(uid: &str, name: &str, state: State) -> Account {
        Account {
            uid: uid.into(),
            name: name.into(),
            provider: "Google".into(),
            state,
        }
    }

    fn river(state: State) -> Account {
        account("acct", "river@example.test", state)
    }

    fn any(_: &str) -> Option<()> {
        Some(())
    }

    #[test]
    fn a_sign_in_that_leaves_another_error_opens_the_bar_for_the_next_sign_out() {
        let mut s = SignIns::default();
        s.set(vec![river(State::NeedsSignIn)]);
        s.close("acct");
        assert!(s.set(vec![river(State::Error("500".into()))]));
        s.set(vec![river(State::NeedsSignIn)]);
        assert_eq!(s.bars(any).len(), 1);
    }
}
