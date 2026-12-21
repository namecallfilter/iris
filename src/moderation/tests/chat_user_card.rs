use std::cell::Cell;

use gpui::Subscription;
use gpui::android::Role;

use super::*;
use crate::api::ChatUser;
use crate::chat::test_room::look;
use crate::chat::{
	self, ChatLook, ChatMessage, Chatter, MessageBody, MessageKind, Moderation, ModerationAction,
	NoticeKind, Sender as MessageSender, UserNotice,
};
use crate::moderation::{BlockedUsersSet, ChatUserCard};
use crate::ui::tests::screen::phone_screen;

const OPTIONS: &str = "User options";
const BLOCK: &str = "Block";
const REPORT: &str = "Report";
const BLOCK_USER: &str = "Block user";
const CREATED: &str = "Account created · March 5, 2019";
const NOT_BLOCKED: &str = "Couldn't block ANN. Try again.";
const HIDDEN: &str = "Hidden, as you blocked this user.";

/// A chat as the app has it, with the card of a user over it.
struct Chat {
	twitch: TwitchClient,
	look: ChatLook,
	messages: Vec<Arc<ChatMessage>>,
	blocked: Entity<BlockedUsersSet>,
	card: Option<Entity<ChatUserCard>>,
	opened: Opened,
	_blocked_changes: Subscription,
}

impl Chat {
	fn new(twitch: TwitchClient, opened: &Opened, cx: &mut Context<Self>) -> Self {
		let blocked = cx.new(|_| BlockedUsersSet::new(twitch.clone()));
		let tapped = opened.clone();
		let open_asset = move |asset: &chat::AssetInfo, _: &mut Window, _: &mut App| {
			tapped
				.0
				.borrow_mut()
				.push(format!("{} {}", asset.origin(), asset.name));
		};
		let mut this = Self {
			twitch,
			look: look(open_asset, cx),
			messages: vec![
				message("1", "ann", "First"),
				message("2", "bob", "Hi Ann"),
				message("3", "ann", "Second"),
			],
			_blocked_changes: cx.observe(&blocked, |_, _, cx| cx.notify()),
			blocked,
			card: None,
			opened: opened.clone(),
		};
		this.tap_user("Ann", cx);
		this
	}

	fn tap_user(&mut self, login: &str, cx: &mut Context<Self>) {
		let target = ChatUser {
			login: login.to_owned(),
			channel_id: "id-channel".to_owned(),
			channel_login: "channel".to_owned(),
		};
		let this = cx.weak_entity();
		let closed = self.opened.open("close");
		self.card = Some(cx.new(|cx| {
			let (twitch, look) = (self.twitch.clone(), self.look.clone());
			let mut card = ChatUserCard::new(twitch, &self.blocked, target, look, cx)
				.on_close(move |window, cx| {
					closed(window, cx);
					this.update(cx, Self::close).unwrap();
				})
				.on_open_login(self.opened.open("login"))
				.on_open_channel(self.opened.open_user("channel"))
				.on_open_report(self.opened.open_user("report"));
			card.show_messages(self.messages.iter(), cx);
			card
		}));
		cx.notify();
	}

	fn close(&mut self, cx: &mut Context<Self>) {
		self.card = None;
		cx.notify();
	}
}

impl Render for Chat {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let blocked = self.blocked.read(cx);
		let shown = (self.messages.iter()).filter(|message| !blocked.hides(message));
		let messages = shown.map(|message| {
			let reply = message.reply.as_ref();
			let quote = reply.filter(|reply| !blocked.hides_parent(reply));
			div()
				.children(quote.map(|reply| format!("Re: {}", reply.parent_body.text())))
				.child(format!("> {}", message.body.text()))
		});
		div().children(messages).children(self.card.clone())
	}
}

impl Phone<Chat> {
	/// The messages that the chat shows.
	fn chat(&self) -> Vec<&str> {
		let mut texts = self.screen.texts();
		texts.retain(|text| text.starts_with("> "));
		texts
	}

	fn confirm_block(&mut self) {
		self.tap(OPTIONS);
		self.tap(BLOCK);
		self.tap(BLOCK_USER);
	}

	/// The messages that the card shows, as the chat writes them after the time they were sent.
	fn card_messages(&self) -> Vec<&str> {
		let texts = self.screen.texts().into_iter();
		let rows = texts
			.filter_map(|text| Some(&text[text.find(" ANN: ").or(text.find(" BOB: "))? + 1..]));
		rows.collect()
	}

	/// Whether the open menu has `item` take taps.
	fn offers(&self, item: &str) -> bool {
		self.screen.taps(item).is_some()
	}
}

fn message(id: &str, login: &str, text: &str) -> Arc<ChatMessage> {
	let sender = MessageSender {
		chatter: Chatter {
			id: format!("id-{login}"),
			login: login.to_owned(),
			display_name: login.to_uppercase(),
		},
		color: None,
		badges: Vec::new(),
	};
	Arc::new(ChatMessage {
		sender: Some(sender),
		body: MessageBody::new(text.to_owned(), Vec::new()),
		..ChatMessage::new(
			id.to_owned(),
			"2026-01-01T00:00:00Z".parse().unwrap(),
			MessageKind::Text,
		)
	})
}

/// The dates are the same from Hawaii to New Zealand.
fn profile(login: &str) -> Reply {
	let mut target = user(login);
	target["createdAt"] = json!("2019-03-05T10:30:00Z");
	target["chatColor"] = json!("#FF0000");
	target["displayBadges"] = json!([{
		"setID": "moderator",
		"version": "1",
		"title": "Moderator",
		"imageURL": "https://images.test/moderator.png",
	}]);
	target["relationship"] = json!({
		"followedAt": "2020-12-31T10:30:00Z",
		"cumulativeTenure": {"months": 13},
		"subscriptionBenefit": {"tier": "2000", "purchasedWithPrime": false},
	});
	Reply::data(&json!({"targetUser": target, "channelViewer": null}))
}

fn block_answer(login: &str) -> Reply {
	Reply::data(&json!({"blockUser": {"targetUser": {"id": format!("id-{login}")}}}))
}

#[test]
fn a_card_shows_who_a_user_is_and_what_they_wrote() {
	let server = Server::script([profile("ann")]);
	let mut phone = Phone::signed_out(&server, Chat::new);
	phone.until_says(CREATED);
	for text in [
		"ANN",
		"@Ann",
		"Following since · December 31, 2020",
		"Subscriber · Tier 2 · 13 months total",
	] {
		assert!(phone.says(text), "{text:?} in {:?}", phone.screen.texts());
	}
	let badge = phone.screen.only(|view| !view.image.is_empty());
	let badge = &phone.screen.view(badge).image;
	assert_eq!(badge, "https://images.test/moderator.png");
	assert_eq!(phone.card_messages(), ["ANN: First", "ANN: Second"]);

	phone.tap("Moderator");
	assert_eq!(phone.opened.take(), ["Twitch badge Moderator"]);
	assert!(
		phone.says("ANN"),
		"the card stays open under the badge's sheet"
	);
	assert_eq!(
		server.received().body["variables"],
		json!({"login": "Ann", "channelID": "id-channel", "channelLogin": "channel"})
	);
}

#[test]
fn a_card_shows_all_of_many_badges_only_when_asked() {
	let mut target = user("ann");
	target["createdAt"] = json!("2019-03-05T10:30:00Z");
	target["displayBadges"] = (0..20)
		.map(|at| {
			json!({
				"setID": format!("set-{at}"),
				"version": "1",
				"title": format!("Badge {at}"),
				"imageURL": format!("https://images.test/{at}.png"),
			})
		})
		.collect();
	let server = Server::script([Reply::data(
		&json!({"targetUser": target, "channelViewer": null}),
	)]);
	let mut phone = Phone::signed_out(&server, Chat::new);
	phone.until_says(CREATED);
	let badges = |phone: &Phone<Chat>| phone.screen.all(|view| !view.image.is_empty()).len();
	assert_eq!(badges(&phone), 16);

	phone.tap("Show all 20 badges");
	assert_eq!(badges(&phone), 20);
	phone.tap("Show fewer badges");
	assert_eq!(badges(&phone), 16);
}

#[test]
fn a_card_follows_the_chat_as_the_chat_shows_it() {
	let server = Server::script([profile("ann")]);
	let mut phone = Phone::signed_out(&server, Chat::new);
	phone.until_says(CREATED);

	let mut deleted = ChatMessage::clone(&message("3", "ann", "Second"));
	deleted.moderation = Some(Moderation {
		action: ModerationAction::Delete,
		at: deleted.sent_at,
	});
	let mut announcement = ChatMessage::clone(&message("4", "ann", "So happy"));
	announcement.kind = MessageKind::Notice(UserNotice {
		kind: NoticeKind::Announcement,
		text: "Announcement:".to_owned(),
	});
	let history = [
		message("1", "ann", "First"),
		Arc::new(deleted),
		Arc::new(announcement),
	];
	phone.update(|chat, cx| {
		let card = chat.card.as_ref().unwrap();
		card.update(cx, |card, cx| card.show_messages(history.iter(), cx));
	});
	assert_eq!(phone.card_messages(), ["ANN: First", "ANN: So happy"]);
	assert!(phone.says("Announcement:"));
}

#[test]
fn a_card_that_did_not_load_can_be_loaded_again() {
	let (server, answer) = holding("ChatUser", |_| unreachable!());
	let mut phone = Phone::signed_out(&server, Chat::new);
	answer.send(Reply::Status(503)).unwrap();
	phone.until_says("Couldn't load this user.");
	assert!(phone.says("ANN"), "the name comes from the chat");
	assert_eq!(
		phone.card_messages(),
		["ANN: First", "ANN: Second"],
		"the messages come from the chat"
	);

	phone.tap(TRY_AGAIN);
	assert!(phone.screen.has(|view| view.label == "Loading"));
	phone.tap(OPTIONS);
	assert!(!phone.offers(BLOCK), "nobody can be blocked before");
	assert!(phone.offers(REPORT));
	answer.send(profile("ann")).unwrap();
	phone.until_says(CREATED);
	phone.tap(BLOCK);
	assert!(phone.says(BLOCK_USER));
}

#[test]
fn the_block_and_the_report_are_in_a_menu_that_closes_without_either() {
	let server = Server::start(|_| profile("ann"));
	let mut phone = Phone::signed_out(&server, Chat::new);
	phone.until_says(CREATED);
	assert!(!phone.says(BLOCK) && !phone.says(REPORT));

	phone.tap(OPTIONS);
	assert!(phone.offers(BLOCK) && phone.offers(REPORT));
	let handlers = phone.screen.all(|view| view.back.is_some()).into_iter();
	let last = handlers.max_by_key(|&node| phone.screen.view(node).back);
	phone.screen.app.back(last.unwrap(), /* gesture= */ false);
	phone.sync();
	assert!(!phone.says(BLOCK) && !phone.says(REPORT));
	assert!(phone.says(CREATED), "the card stays open");
	assert_eq!(phone.opened.take(), [""; 0]);

	phone.tap(OPTIONS);
	phone.tap(BLOCK);
	assert!(!phone.says(REPORT), "the menu closes for the question");
	assert!(phone.says(BLOCK_USER));
}

#[test]
fn the_picture_and_the_names_are_one_button_that_opens_the_channel() {
	let server = Server::start(|_| profile("ann"));
	let mut phone = Phone::signed_out(&server, Chat::new);
	phone.until_says(CREATED);
	let button = phone.screen.taps("ANN").unwrap();
	for part in ["A", "@Ann"] {
		assert_eq!(phone.screen.taps(part), Some(button), "{part}");
	}
	assert_eq!(phone.screen.view(button).role, Some(Role::Button));
	let area = phone.screen.area(&phone_screen(360., 640., 1.), button);
	assert!(area.bottom - area.top >= 48., "{area:?}");

	phone.tap("ANN");
	assert_eq!(phone.opened.take(), ["channel Ann"]);
}

#[test]
fn another_user_or_no_card_aborts_what_loads() {
	let server = Server::script([Reply::Never, Reply::Never]);
	let mut phone = Phone::signed_out(&server, Chat::new);
	server.received();
	phone.update(|chat, cx| chat.tap_user("bob", cx));
	server.aborted();
	assert_eq!(server.received().body["variables"]["login"], "bob");
	assert_eq!(phone.card_messages(), ["BOB: Hi Ann"]);

	phone.update(Chat::close);
	server.aborted();
}

#[test]
fn a_card_stays_open_under_the_channel_it_opens_and_closes_as_it_opens_the_report() {
	let server = Server::start(|_| profile("ann"));
	let mut phone = Phone::signed_out(&server, Chat::new);
	phone.until_says(CREATED);
	phone.tap("@Ann");
	assert_eq!(phone.opened.take(), ["channel Ann"]);
	assert!(phone.says(CREATED));

	phone.tap(OPTIONS);
	phone.tap(REPORT);
	assert_eq!(phone.opened.take(), ["close", "report Ann"]);
}

#[test]
fn a_block_hides_the_messages_before_twitch_answers() {
	let (server, answer) = holding("BlockUser", |_| profile("ann"));
	let mut phone = Phone::signed_in(&server, Chat::new);
	phone.until_says(CREATED);
	server.received();

	phone.tap(OPTIONS);
	phone.tap(BLOCK);
	phone.tap("Cancel");
	assert!(!phone.says(BLOCK_USER));
	assert_eq!(phone.chat(), ["> First", "> Hi Ann", "> Second"]);

	phone.confirm_block();
	assert_eq!(phone.chat(), ["> Hi Ann"], "Twitch has not answered");
	assert!(phone.says(HIDDEN) && phone.card_messages().is_empty());
	phone.tap(OPTIONS);
	assert!(!phone.offers("Blocked"), "a block is not asked for twice");
	let request = server.received();
	assert_eq!(request.body["variables"], json!({"targetUserID": "id-ann"}));
	assert!(request.header("authorization").is_some());

	answer.send(block_answer("ann")).unwrap();
	// The server answers the next card only once it has answered the block.
	phone.update(|chat, cx| chat.tap_user("ann", cx));
	assert!(phone.says(HIDDEN), "the user has not loaded");
	phone.until_says(CREATED);
	assert!(phone.says(HIDDEN));
	assert_eq!(phone.chat(), ["> Hi Ann"]);
	assert_eq!(operation(&server.received()), "ChatUser");
	assert_eq!(server.unseen(), 0, "the user is blocked once");
}

#[test]
fn a_block_that_twitch_refuses_is_undone_and_can_be_tried_again() {
	let (server, answer) = holding("BlockUser", |_| profile("ann"));
	let mut phone = Phone::signed_in(&server, Chat::new);
	phone.until_says(CREATED);
	phone.confirm_block();
	assert_eq!(phone.chat(), ["> Hi Ann"]);

	answer.send(Reply::error("service error")).unwrap();
	phone.until_says(NOT_BLOCKED);
	assert!(phone.screen.has(|view| view.is(PropId::LiveRegion)));
	assert_eq!(phone.chat(), ["> First", "> Hi Ann", "> Second"]);
	assert!(!phone.card_messages().is_empty() && !phone.says(HIDDEN));

	phone.confirm_block();
	assert!(!phone.says(NOT_BLOCKED));
	assert_eq!(phone.chat(), ["> Hi Ann"]);
	// Twitch confirms the block of somebody else.
	answer.send(block_answer("bob")).unwrap();
	phone.until_says(NOT_BLOCKED);
	assert_eq!(phone.chat(), ["> First", "> Hi Ann", "> Second"]);
}

#[test]
fn a_block_that_fails_is_told_by_a_card_that_has_not_loaded() {
	let is_first = Cell::new(true);
	let (server, answer) = holding("BlockUser", move |_| {
		if is_first.replace(false) {
			profile("ann")
		} else {
			Reply::Never
		}
	});
	let mut phone = Phone::signed_in(&server, Chat::new);
	phone.until_says(CREATED);
	phone.confirm_block();
	phone.update(|chat, cx| chat.tap_user("Ann", cx));
	answer.send(Reply::error("service error")).unwrap();
	phone.until_says(NOT_BLOCKED);
	assert!(phone.screen.has(|view| view.label == "Loading"));
}

#[test]
fn a_reply_does_not_quote_a_blocked_user() {
	let server = Server::script([profile("ann"), Reply::Never]);
	let mut phone = Phone::signed_in(&server, |twitch, opened, cx| {
		let mut chat = Chat::new(twitch, opened, cx);
		let parent = &chat.messages[0];
		let reply = chat::Reply {
			parent_id: parent.id.clone(),
			parent_sender: parent.sender.as_ref().map(|sender| sender.chatter.clone()),
			parent_body: parent.body.clone(),
			is_parent_moderated: false,
			thread_id: parent.id.clone(),
			thread_login: None,
		};
		Arc::make_mut(&mut chat.messages[1]).reply = Some(reply);
		chat
	});
	phone.until_says(CREATED);
	assert!(phone.says("Re: First"));
	phone.confirm_block();
	assert!(!phone.says("Re: First"));
	assert_eq!(phone.chat(), ["> Hi Ann"]);
}

#[test]
fn a_user_who_is_signed_out_is_asked_to_log_in_to_block() {
	let server = Server::start(|_| profile("ann"));
	let mut phone = Phone::signed_out(&server, Chat::new);
	phone.until_says(CREATED);
	server.received();
	phone.confirm_block();
	phone.until_says("Log in to block ANN.");
	assert_eq!(phone.chat(), ["> First", "> Hi Ann", "> Second"]);
	assert_eq!(server.unseen(), 0, "Twitch is not asked to block");

	phone.tap(LOG_IN);
	assert_eq!(phone.opened.take(), ["close", "login"]);
}

#[test]
fn another_account_does_not_have_the_blocks_of_the_last() {
	let server = Server::script([profile("ann"), Reply::Never]);
	let mut phone = Phone::signed_in(&server, Chat::new);
	phone.until_says(CREATED);
	server.received();
	phone.confirm_block();
	server.received();
	assert_eq!(phone.chat(), ["> Hi Ann"]);

	phone.update(|chat, cx| chat.blocked.update(cx, BlockedUsersSet::forget));
	server.aborted();
	assert_eq!(phone.chat(), ["> First", "> Hi Ann", "> Second"]);
}

#[test]
fn a_right_to_left_name_starts_at_the_left_beside_the_picture() {
	let mut target = user("ann");
	target["displayName"] = json!("نيروو");
	target["createdAt"] = json!("2019-03-05T10:30:00Z");
	target["displayBadges"] = json!([]);
	let server = Server::script([Reply::data(
		&json!({"targetUser": target, "channelViewer": null}),
	)]);
	let mut phone = Phone::signed_out(&server, Chat::new);
	phone.until_says(CREATED);
	assert!(phone.says("\u{200E}\u{2068}نيروو\u{2069}"));
	assert!(phone.says("ن"), "the initial of the name is its picture");
}
