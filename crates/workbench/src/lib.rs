rust_i18n::i18n!("../ui/locales", fallback = "en");

macro_rules! t {
    ($($tokens:tt)*) => {
        rust_i18n::t!($($tokens)*)
    };
}
pub(crate) use t;

pub mod mru;
pub mod shell;
mod shell_ui;
pub mod terminal_shim;

pub use shell::AppShell;
