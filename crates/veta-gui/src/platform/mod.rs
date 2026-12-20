//! Talking to the operating system: native file dialogs, the single
//! instance socket, the system language, the bundled icon font, and the
//! check for new versions (opened in the browser).

pub mod files;
pub mod icon;
pub mod instance;
pub mod locale;
pub mod update;
