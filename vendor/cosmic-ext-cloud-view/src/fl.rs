//! The words, in the Fluent files under `i18n/`, in the desktop's language.

use std::sync::LazyLock;

use i18n_embed::fluent::{FluentLanguageLoader, fluent_language_loader};
use i18n_embed::{DefaultLocalizer, DesktopLanguageRequester, LanguageLoader, Localizer};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "i18n/"]
struct Localizations;

pub static LANGUAGE_LOADER: LazyLock<FluentLanguageLoader> = LazyLock::new(|| {
    let loader: FluentLanguageLoader = fluent_language_loader!();
    loader
        .load_fallback_language(&Localizations)
        .expect("the fallback language loads");
    let localizer = DefaultLocalizer::new(&loader, &Localizations);
    // A language that cannot be chosen leaves the fallback.
    let _ = localizer.select(&DesktopLanguageRequester::requested_languages());
    // Without this, every argument is wrapped in invisible direction marks.
    loader.set_use_isolating(false);
    loader
});

macro_rules! fl {
    ($id:literal) => {{ i18n_embed_fl::fl!($crate::fl::LANGUAGE_LOADER, $id) }};
    ($id:literal, $($args:expr),*) => {{
        i18n_embed_fl::fl!($crate::fl::LANGUAGE_LOADER, $id, $($args), *)
    }};
}

pub(crate) use fl;
