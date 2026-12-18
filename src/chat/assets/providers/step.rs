use std::time::Duration;

use super::source::Source;

/// What a message of a server asks of the client.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
	Send(Vec<String>),
	/// These sources changed.
	Reload(Vec<Source>),
	Close(Closing),
	Ignore,
}

/// How a connection ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closing {
	/// Another follows as soon as usual.
	Soon,
	/// Another follows after this delay.
	After(Duration),
	/// The server wants no other.
	ForGood,
}
