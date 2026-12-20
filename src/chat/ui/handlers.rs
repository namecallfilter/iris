use std::rc::Rc;

use gpui::{App, Window};

use super::super::assets::AssetInfo;

pub type TextHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;
pub type Handler = Rc<dyn Fn(&mut Window, &mut App)>;
/// Is given the badge or emote that the user tapped.
pub type AssetHandler = Rc<dyn Fn(&AssetInfo, &mut Window, &mut App)>;

/// What the app does when the user taps something that leads out of the chat. What has no handler
/// can't be tapped.
#[derive(Clone, Default)]
pub struct Handlers {
	/// Is given a login.
	pub tap_username: Option<TextHandler>,
	/// Is given an HTTP or HTTPS address.
	pub open_url: Option<TextHandler>,
	/// Is given the ID of a reply, whose quote leads to its thread.
	pub open_thread: Option<TextHandler>,
	pub open_asset: Option<AssetHandler>,
}
