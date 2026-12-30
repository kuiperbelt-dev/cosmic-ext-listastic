//! What an app may say about an error whose own words it does not show.

/// Why an account is failing, as far as the server's words tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// There is no room left to store anything.
    Full,
    /// The account is not allowed to do it.
    Denied,
    /// A calendar or list is not on the server any more, or not shared with this account.
    Gone,
    Other,
}

/// The HTTP error numbers in `message`: the part of EDS's words that names nobody.
pub(crate) fn status_codes(message: &str) -> Vec<u16> {
    message
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.len() == 3)
        .filter_map(|w| w.parse().ok())
        .filter(|n| (400..600).contains(n))
        .collect()
}

pub fn trouble(message: &str) -> Trouble {
    let low = message.to_lowercase();
    let codes = status_codes(message);
    let said = |words: &[&str]| words.iter().any(|w| low.contains(w));
    if codes.contains(&507) || said(&["no space left", "insufficient storage", "quota"]) {
        Trouble::Full
    } else if codes.contains(&403) || said(&["permission denied", "forbidden"]) {
        Trouble::Denied
    } else if codes.iter().any(|c| matches!(c, 404 | 410)) {
        Trouble::Gone
    } else {
        Trouble::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_store_and_a_refusal_are_told_apart() {
        assert_eq!(trouble("Work: No space left on device"), Trouble::Full);
        assert_eq!(trouble("Server said 507"), Trouble::Full);
        assert_eq!(trouble("Quota exceeded"), Trouble::Full);
        assert_eq!(trouble("HTTP error 403 (Forbidden)"), Trouble::Denied);
        assert_eq!(trouble("Permission denied"), Trouble::Denied);
        assert_eq!(trouble("Server said 500"), Trouble::Other);
        assert_eq!(trouble("Room 1403: timed out"), Trouble::Other);
    }
}
