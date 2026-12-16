//! The tabs, the routes that name the app's screens, and the links that open them.

mod links;
mod route;
mod screen;
mod shell;

pub use links::links;
pub use route::{Playback, Route, Tab};
pub use shell::Shell;
