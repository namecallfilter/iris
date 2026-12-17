//! The tabs, the routes that name the app's screens, the links that open them, and the player over
//! them.

mod links;
mod route;
mod screen;
mod shell;

pub use links::{Link, links};
pub use route::{Route, Tab};
pub use shell::Shell;
