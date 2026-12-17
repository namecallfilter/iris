use super::*;
use crate::moderation::ChattersSheet;
use crate::ui::tests::screen::View;

const NOBODY: &str = "No chatters found.";
const FAILURE: &str = "Couldn't load the chatters.";
/// Stands for the version of a list after its last change.
const LATEST: u32 = u32::MAX;

fn sheet(twitch: TwitchClient, opened: &Opened, cx: &mut Context<ChattersSheet>) -> ChattersSheet {
	ChattersSheet::new(twitch, "channel", cx).on_open_user(opened.open_user("user"))
}

fn chatters(count: u64, viewers: &[&str]) -> Reply {
	let logins = |logins: &[&str]| {
		let logins = logins.iter().map(|login| json!({"login": login}));
		Value::from_iter(logins)
	};
	Reply::data(&json!({"user": {"channel": {"chatters": {
		"count": count,
		"broadcasters": logins(&["channel"]),
		"moderators": logins(&["mod_one", "mod_two"]),
		"vips": logins(&["vip_ann"]),
		"staff": [],
		"chatbots": logins(&["some_bot"]),
		"viewers": logins(viewers),
	}}}}))
}

impl Phone<ChattersSheet> {
	/// Has the host ask for all `count` rows of the list, and returns what they say.
	fn rows(&mut self, count: u32) -> Vec<&str> {
		let list = self.screen.only(|view| view.kind == Some(NodeKind::List));
		self.screen.app.list_range(list, LATEST, 0..count);
		self.screen.sync();
		let mut texts = self.screen.texts();
		let first = texts
			.iter()
			.position(|text| text.starts_with("Broadcaster"));
		texts.split_off(first.unwrap())
	}
}

#[test]
fn chatters_are_grouped_by_what_they_are_in_the_channel() {
	let (server, answer) = holding("Chatters", |_| unreachable!());
	let mut phone = Phone::signed_out(&server, sheet);
	assert!(phone.screen.has(|view| view.label == "Loading"));
	answer.send(chatters(1_234, &["Ann", "bob"])).unwrap();
	phone.until_says("Chatters · 1234");
	assert!(phone.says("Twitch names only 7 of them."));
	assert_eq!(phone.rows(12), [
		"Broadcaster · 1",
		"channel",
		"Moderators · 2",
		"mod_one",
		"mod_two",
		"VIPs · 1",
		"vip_ann",
		"Chatbots · 1",
		"some_bot",
		"Viewers · 2",
		"Ann",
		"bob",
	]);
	let variables = &server.received().body["variables"];
	assert_eq!(*variables, json!({"login": "channel"}));

	phone.tap("vip_ann");
	assert_eq!(phone.opened.take(), ["user vip_ann"]);
}

#[test]
fn a_search_keeps_the_chatters_whose_name_has_it() {
	let server = Server::script([chatters(7, &["Ann", "bob"])]);
	let mut phone = Phone::signed_out(&server, sheet);
	phone.until_says("Chatters · 7");
	let is_partial = |text: &&str| text.starts_with("Twitch names only");
	assert!(!phone.screen.texts().iter().any(is_partial));

	phone.write("", " aNN");
	assert_eq!(phone.rows(6), [
		"Broadcaster · 1",
		"channel",
		"VIPs · 1",
		"vip_ann",
		"Viewers · 1",
		"Ann"
	]);
	phone.write("", "nobody");
	assert!(phone.says(NOBODY));
	phone.tap("Clear");
	assert!(!phone.says(NOBODY));
	assert_eq!(phone.rows(12).len(), 12);
}

#[test]
fn chatters_stay_when_they_do_not_load_again() {
	let server = Server::script([
		Reply::Status(503),
		chatters(5, &[]),
		Reply::Status(503),
		chatters(6, &["bob"]),
	]);
	let mut phone = Phone::signed_out(&server, sheet);
	phone.until_says(FAILURE);
	assert!(!phone.says(NOBODY));

	phone.tap(TRY_AGAIN);
	phone.until_says("Chatters · 5");
	assert!(!phone.says(FAILURE));

	phone.rows(9);
	let is_moderator = |view: &View| view.text == "mod_one";
	let moderator = phone.screen.only(is_moderator);
	phone.tap("Refresh");
	phone.until_says(FAILURE);
	assert_eq!(
		phone.screen.only(is_moderator),
		moderator,
		"the list stays where it is scrolled to"
	);
	phone.tap(TRY_AGAIN);
	phone.until_says("Chatters · 6");
	assert!(!phone.says(FAILURE));
	assert!(phone.rows(11).contains(&"bob"));
}

/// Shows the sheet of one channel at a time, or none.
struct Panel(Option<Entity<ChattersSheet>>);

impl Render for Panel {
	fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
		div().children(self.0.clone())
	}
}

#[test]
fn another_channel_or_no_sheet_aborts_what_loads() {
	let server = Server::script([Reply::Never, Reply::Never]);
	let mut phone = Phone::signed_out(&server, |twitch, _, cx| {
		Panel(Some(cx.new(|cx| ChattersSheet::new(twitch, "one", cx))))
	});
	server.received();
	let twitch = phone.twitch.clone();
	phone.update(|panel, cx| {
		panel.0 = Some(cx.new(|cx| ChattersSheet::new(twitch, "two", cx)));
		cx.notify();
	});
	server.aborted();
	assert_eq!(server.received().body["variables"]["login"], "two");

	phone.update(|panel, cx| {
		panel.0 = None;
		cx.notify();
	});
	server.aborted();
}
