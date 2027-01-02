#![cfg_attr(not(test), warn(clippy::print_stderr, clippy::print_stdout))]

#[macro_use]
mod say;

use cosmic::iced::Size;
use cosmic_ext_listastic::app::{App, Ask, DEFAULT_SIZE, Flags};
use cosmic_ext_listastic::due;

const USAGE: &str = "usage: cosmic-ext-listastic [--demo | --files] [--quick TEXT]
       cosmic-ext-listastic [--files] --add TEXT | --preview TEXT | --today | --done UID
       cosmic-ext-listastic [--demo | --files] --show-due SOURCE UID [SOURCE UID]...
       cosmic-ext-listastic [--demo | --files] open-reminder ID | search WORD...
       cosmic-ext-listastic search-provider
       cosmic-ext-listastic --sync-extras
       cosmic-ext-listastic --version | --help";

/// Names the program in the log. A version or help request, a command line task and the window of
/// due reminders are brief.
fn start_log() {
    const BRIEF: [&str; 9] = [
        "--version",
        "-V",
        "--help",
        "-h",
        "--add",
        "--preview",
        "--today",
        "--done",
        "--sync-extras",
    ];
    let brief = std::env::args_os()
        .skip(1)
        .any(|a| a == "--show-due" || BRIEF.iter().any(|b| a == *b));
    let start = if brief {
        cosmic_ext_log::start_quietly
    } else {
        cosmic_ext_log::start
    };
    start("cosmic-ext-listastic", env!("CARGO_PKG_VERSION"));
    reminders_core::on_trouble(|kind, text| {
        cosmic_ext_log::line(cosmic_ext_log::Level::Warning, kind, format_args!("{text}"));
    });
}

fn main() {
    start_log();
    // Answering searches writes nothing, so it comes before anything that takes folders along.
    if std::env::args_os().skip(1).eq(["search-provider"]) {
        std::process::exit(cosmic_ext_listastic::searching::run());
    }
    cosmic_ext_listastic::take_over();
    if std::env::args_os().skip(1).eq(["--sync-extras"]) {
        std::process::exit(cosmic_ext_listastic::exchange::run());
    }
    let args: Vec<String> = match std::env::args_os()
        .skip(1)
        .map(|a| a.into_string())
        .collect()
    {
        Ok(a) => a,
        Err(_) => {
            say!("{USAGE}");
            std::process::exit(2);
        }
    };
    reminders_core::quick::use_date_order(cosmic_ext_listastic::date_order());
    let mut flags = Flags::default();
    let mut it = args.iter();
    let mut rest: Vec<String> = Vec::new();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--version" | "-V" => {
                answer!("cosmic-ext-listastic {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--help" | "-h" => {
                answer!("{USAGE}");
                return;
            }
            "--demo" => flags.demo = true,
            "--files" => flags.files = true,
            "--slow-store" => {
                flags.slow_store_ms = it.next().and_then(|v| v.parse().ok());
            }
            "--fail-store" => flags.fail_store = true,
            "--quick" => flags.quick = it.next().cloned(),
            "--add" | "--preview" | "--done" => {
                rest.push(a.clone());
                rest.extend(it.next().cloned());
            }
            "--today" => rest.push(a.clone()),
            // Everything after it is the reminder's id or the words.
            "open-reminder" | "search" => {
                let args: Vec<String> = it.by_ref().cloned().collect();
                let Some(ask) = Ask::read(a, &args) else {
                    say!("{USAGE}");
                    std::process::exit(2);
                };
                flags.ask = Some(ask);
            }
            // Everything after it is list and UID pairs.
            "--show-due" => {
                let pairs: Vec<String> = it.by_ref().cloned().collect();
                let Some(wanted) = reminders_core::due::requested(&pairs) else {
                    say!("{USAGE}");
                    std::process::exit(2);
                };
                show_due(flags, wanted);
                return;
            }
            _ => {
                say!("{USAGE}");
                std::process::exit(2);
            }
        }
    }
    if let Some(cmd) = cosmic_ext_listastic::cli::parse(&rest) {
        let status = cosmic_ext_listastic::cli::run(
            cmd,
            &flags,
            cosmic_ext_listastic::now(),
            &mut std::io::stdout(),
        );
        std::process::exit(status);
    }
    let settings = cosmic::app::Settings::default()
        .size(Size::new(DEFAULT_SIZE.0, DEFAULT_SIZE.1))
        .size_limits(
            cosmic::iced::Limits::NONE
                .min_width(360.0)
                .min_height(420.0),
        );
    cosmic_ext_parts::motion::follow_preference();
    if let Err(e) = cosmic::app::run_single_instance::<App>(settings, flags) {
        window_failed(&e);
        std::process::exit(1);
    }
}

fn show_due(store: Flags, wanted: Vec<(String, String)>) {
    let settings = cosmic::app::Settings::default()
        .size(Size::new(due::SIZE.0, due::SIZE.1))
        .size_limits(
            cosmic::iced::Limits::NONE
                .min_width(360.0)
                .min_height(280.0),
        );
    if let Err(e) = cosmic::app::run::<due::DueApp>(settings, due::DueFlags { store, wanted }) {
        window_failed(&e);
        std::process::exit(1);
    }
}

fn window_failed(e: &cosmic::iced::Error) {
    cosmic_ext_log::error!("window-failed", "The window could not run");
    cosmic_ext_log::debug!("window-failed", "{e}");
}
