//! Answers on stdout that never end the program. `println!` panics when the line cannot be written: a closed pipe,
//! a full disk. Log lines go through `cosmic-ext-log`.

#![allow(dead_code, unused_macros)]

use std::fmt::Arguments;
use std::io::Write;

/// Writes `text` and a newline in one call, so that the lines of two processes do not mix. A failure is dropped.
pub(crate) fn line(to: &mut dyn Write, text: Arguments) {
    let mut whole = text.to_string();
    whole.push('\n');
    let _ = to.write_all(whole.as_bytes()).and_then(|()| to.flush());
}

macro_rules! answer {
    ($($text:tt)*) => {
        $crate::say::line(&mut std::io::stdout().lock(), format_args!($($text)*))
    };
}

#[cfg(test)]
mod tests {
    use super::line;

    #[test]
    fn a_full_disk_does_not_end_the_program() {
        let mut full = std::fs::File::create("/dev/full").unwrap();
        line(&mut full, format_args!("lost {}", 1));
    }
}
