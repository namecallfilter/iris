//! The sheets over a chat on a phone on its side, which leaves them little height.

use std::rc::Rc;
use std::sync::Arc;

use gpui::WindowAppearance;
use gpui::components::SheetState;
use gpui::prelude::*;

use super::super::super::ChatStatus;
use super::super::super::live::{AccountStatus, RoomModes, Standing};
use super::super::super::message::{ChatMessage, Reply};
use super::super::super::mock_twitch::message;
use super::super::composer::Room;
use super::super::gate::{ChatGate, Gate};
use super::super::rules_sheet::rules_sheet;
use super::super::thread_sheet::{ReplyHandler, Thread, thread_sheet};
use super::room::{channel, client, look, serve};
use crate::settings::PreferencesStore;
use crate::ui::tests::screen::{Screen, phone_screen};

/// Checks that what the view with the test tag `tag` has too much of scrolls, rather than runs out
/// of the window, in small windows and with large text.
#[track_caller]
fn assert_fits_on_its_side(mut screen: Screen, tag: &str) {
	for height in [320., 360.] {
		for font_scale in [1., 2.] {
			let phone = phone_screen(800., height, font_scale);
			screen.app.environment_changed(phone.clone());
			screen.sync();
			let sheet = screen.app.find_tag(tag).unwrap();
			let bottom = screen.area(&phone, sheet).bottom;
			assert!(bottom <= height, "{bottom} of {height} dp at {font_scale}");
			let misfits = screen.misfits(&phone);
			assert_eq!(misfits, [""; 0], "{height} dp at {font_scale}");
		}
	}
}

#[test]
fn the_rules_leave_room_for_the_button_that_accepts_them() {
	let screen = Screen::with_state(
		WindowAppearance::Dark,
		|cx| cx.new(|cx| SheetState::new(cx).skip_partially_expanded()),
		|state, window, cx| {
			let rules: Vec<String> = (1..=20).map(|rule| format!("Rule {rule}.")).collect();
			rules_sheet(state, &rules, |_, _| {}, |_, _| {}, window, cx)
		},
	);
	assert_fits_on_its_side(screen, "chat-rules");
}

#[test]
fn the_replies_of_a_thread_scroll_to_the_last() {
	let server = serve(|_| None);
	let client = client(&server, /* is_signed_in= */ true);
	let answer = |second: i64| {
		let reply = Reply {
			parent_id: "0".to_owned(),
			parent_sender: None,
			parent_body: message("0", 0).body,
			is_parent_moderated: false,
			thread_id: "0".to_owned(),
			thread_login: None,
		};
		Arc::new(ChatMessage {
			reply: Some(reply),
			..message(&second.to_string(), second)
		})
	};
	let shown: Vec<_> = (1..=20).map(answer).collect();
	let opened = Arc::clone(&shown[0]);
	let screen = Screen::with_state(
		WindowAppearance::Dark,
		|cx| {
			let thread = cx.new(|cx| Thread::new(opened, client, cx));
			(thread, look(|_, _, _| {}, cx))
		},
		move |(thread, look), window, cx| {
			let look = look.message_look(window, cx);
			let reply: ReplyHandler = Rc::new(|_, _, _| {});
			let close = Rc::new(|_: &mut _, _: &mut _| {});
			thread_sheet(thread, &look, &shown, Some(&reply), close, window, cx)
		},
	);
	assert_fits_on_its_side(screen, "thread");
}

#[test]
fn why_the_user_cannot_write_scrolls_with_large_text() {
	let server = serve(|_| None);
	let client = client(&server, /* is_signed_in= */ true);
	let room = Room {
		status: ChatStatus::Connected,
		account: AccountStatus::SignedIn,
		modes: RoomModes {
			is_subscribers_only: true,
			..RoomModes::default()
		},
		standing: Standing::default(),
	};
	let screen = Screen::with_state(
		WindowAppearance::Dark,
		|cx| {
			let preferences = cx.new(|_| PreferencesStore::default());
			cx.new(|cx| {
				let mut gate = ChatGate::new(client, channel(), room, None, preferences, cx);
				gate.set_on_open_url(Rc::new(|_, _, _| {}));
				gate.open(Gate::Subscribers, cx);
				gate
			})
		},
		|gate, _, _| gate.clone(),
	);
	assert_fits_on_its_side(screen, "chat-gate");
}
