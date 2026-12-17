use gpui::{SharedString, components};

/// A screen of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
	/// The screen at the bottom of a tab's stack.
	Tab(Tab),
	Channel {
		login: SharedString,
	},
	CategoryStreams {
		id: SharedString,
		name: SharedString,
	},
	/// Finds channels and categories.
	Search,
	/// What signing in is for, and the ways to sign in or to go on without.
	LoginOffer,
	Login,
	/// Reports the channel to Twitch.
	Report {
		login: SharedString,
	},
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
	Following,
	Browse,
	Settings,
}

impl Tab {
	/// The tabs, in the order that the navigation bar shows them.
	pub const ALL: [Self; 3] = [Self::Following, Self::Browse, Self::Settings];
}

impl Route {
	/// Whether the screen covers the navigation bar.
	#[must_use]
	pub const fn fills_window(&self) -> bool {
		match self {
			Self::LoginOffer | Self::Login | Self::Report { .. } => true,
			Self::Tab(_) | Self::Channel { .. } | Self::CategoryStreams { .. } | Self::Search => {
				false
			}
		}
	}
}

impl components::Route for Route {
	fn parent(&self) -> Option<Self> {
		match self {
			Self::Tab(_) => None,
			Self::Channel { .. } | Self::LoginOffer | Self::Login => {
				Some(Self::Tab(Tab::Following))
			}
			Self::CategoryStreams { .. } | Self::Search => Some(Self::Tab(Tab::Browse)),
			Self::Report { login } => Some(Self::Channel {
				login: login.clone(),
			}),
		}
	}
}
