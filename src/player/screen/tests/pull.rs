//! What the user sees as the upright player goes down, pulled with a finger or left otherwise.

use gpui::android::{DragEnded, ValueId};
use gpui_android_wire::{Batch, NodeKind, Op, PropId};

use super::phone::{Phone, stream};
use super::told;
use crate::ui::radius;
use crate::ui::tests::fit::Area;

/// The value that the finger moves as it pulls the video down, and how far it moves in dp from the
/// one end of it to the other.
fn finger(phone: &Phone) -> Option<(ValueId, f32)> {
	let video = phone.tagged("video").expect("the video is shown");
	let screen = &phone.host.app;
	let place = screen.view(screen.parent(video));
	place.drags.zip(place.drag_travel)
}

/// Has the finger pull the video to `number` on its way down.
fn pull_to(phone: &mut Phone, number: f32) -> ValueId {
	let (pull, _) = finger(phone).expect("the video is pulled down");
	phone.screen().app.drag_started(pull);
	phone.screen().move_value(pull, number);
	phone.sync();
	pull
}

/// Lets go of the player that `pull` moves, which the host settles where it was or, at `snap` 1,
/// all the way down.
fn let_go(phone: &mut Phone, pull: ValueId, snap: usize) {
	let number = [0., 1.][snap];
	phone.screen().move_value(pull, number);
	let settled = DragEnded::Settled {
		snap: Some(snap),
		number,
	};
	phone.screen().app.drag_ended(pull, settled);
	phone.sync();
}

/// Has the user leave the player with its button, and the host move it to `number` on its way down.
fn leave(phone: &mut Phone, number: f32) {
	let (pull, _) = finger(phone).expect("the video is pulled down");
	phone.screen().tap("Minimize player");
	phone.screen().move_value(pull, number);
}

/// How opaque what the player has behind the video and the chat is.
fn background(phone: &Phone) -> f32 {
	let player = phone.tagged("player").expect("the player is shown");
	let background = phone.host.app.moved(player, PropId::Background);
	background.expect("the pull uncovers what is under the player")
}

/// How opaque the view with the tag `tag` is, with all that it is in.
fn opacity(phone: &Phone, tag: &str) -> f32 {
	let screen = &phone.host.app;
	let player = phone.tagged("player").expect("the player is shown");
	let mut node = phone.tagged(tag).expect("the view is shown");
	let mut opacity = 1.;
	while node != player {
		opacity *= screen.moved(node, PropId::Opacity).unwrap_or(1.);
		node = screen.parent(node);
	}
	opacity
}

fn middle(area: Area) -> (f32, f32) {
	(
		f32::midpoint(area.left, area.right),
		f32::midpoint(area.top, area.bottom),
	)
}

/// That `area` is where `expected` is, give or take the rounding of a frame to whole dp.
#[track_caller]
fn assert_at(area: Area, expected: Area) {
	assert!(
		area.holds(expected) && expected.holds(area),
		"{area:?} is not at {expected:?}"
	);
}

#[test]
fn a_pulled_video_goes_from_the_top_of_the_window_into_its_frame_in_the_bar() {
	for mut phone in [Phone::watching_stream(), Phone::watching_video()] {
		let view = phone.video();
		let (_, travel) = finger(&phone).expect("the video is pulled down");
		let start = phone.drawn("video");
		assert_at(start, Area {
			left: 0.,
			top: 0.,
			right: 400.,
			bottom: 225.,
		});
		for number in [0.05, 0.5, 0.95] {
			pull_to(&mut phone, number);
			let moved = middle(phone.drawn("video")).1 - middle(start).1;
			assert!(
				(moved - travel * number).abs() < 1.,
				"the video moves {moved} dp as the finger moves {}",
				travel * number
			);
		}

		let pull = pull_to(&mut phone, 1.);
		let frame = phone.drawn("mini-player-video");
		let landed = phone.drawn("video");
		assert_at(landed, frame);
		let video = phone.tagged("video").unwrap();
		let corner = phone.host.app.moved(video, PropId::TopLeftRadius).unwrap();
		let scale = (landed.right - landed.left) / (start.right - start.left);
		assert!((corner * scale - f32::from(radius::SM)).abs() < 0.1);

		let_go(&mut phone, pull, 1);
		assert_at(phone.drawn("video"), landed);
		assert_eq!(phone.video(), view, "the video plays on in the same view");
		assert!(phone.tagged("chat").is_none());
		assert_eq!(finger(&phone), None);
	}
}

#[test]
fn only_the_video_and_the_chat_go_down_with_the_finger() {
	for mini_player in [true, false] {
		let mut phone = Phone::watching_stream();
		phone.prefer(|preferences| preferences.playback.mini_player = mini_player);
		assert!((background(&phone) - 1.).abs() < f32::EPSILON);
		pull_to(&mut phone, 0.02);
		assert!(background(&phone) < f32::EPSILON);
		let (video, chat) = (phone.drawn("video"), phone.drawn("chat"));
		assert!(video.top > 0.);
		assert!((chat.top - video.bottom).abs() < 2., "the chat stays under");
	}
}

#[test]
fn the_bar_waits_under_a_pulled_player_and_takes_no_taps_until_the_video_is_in_it() {
	let mut phone = Phone::watching_video();
	assert!(phone.tagged("mini-player").is_none());
	let pull = pull_to(&mut phone, 0.1);
	let bar = phone.drawn("mini-player");
	let details = phone.tagged("mini-player").unwrap();
	assert!(!phone.host.app.view(details).is(PropId::Clickable));
	phone.tap("Close player");
	assert!(phone.video().is_some());

	let_go(&mut phone, pull, 1);
	assert_at(phone.drawn("mini-player"), bar);
	assert!(phone.host.app.taps("Channel").is_some());
	phone.tap("Close player");
	assert_eq!(phone.video(), None);
}

#[test]
fn the_bar_is_behind_the_chat_and_shows_once_the_messages_are_gone() {
	let mut phone = Phone::watching_stream();
	pull_to(&mut phone, 0.05);
	let shown = phone.host.app.all(|_| true);
	let layers = ["mini-player", "chat-panel", "chat", "video"].map(|tag| {
		let node = phone.tagged(tag).expect("the view is shown");
		shown.iter().position(|&shown| shown == node)
	});
	assert!(layers.is_sorted(), "what is over the rest comes last");
	assert!(phone.drawn("chat-panel").holds(phone.drawn("mini-player")));
	assert!((opacity(&phone, "chat-panel") - 1.).abs() < f32::EPSILON);

	for percent in 1..=50_u8 {
		pull_to(&mut phone, f32::from(percent) / 100.);
		assert!((opacity(&phone, "mini-player") - 1.).abs() < f32::EPSILON);
		let messages = opacity(&phone, "chat");
		let beneath = 1. - opacity(&phone, "chat-panel");
		assert!(
			messages.min(beneath) < 0.25,
			"both the messages and what is beneath are readable at {percent}%"
		);
	}
	assert!(opacity(&phone, "chat-panel") < f32::EPSILON);
}

#[test]
fn a_pull_that_is_let_go_early_leaves_the_player_as_it_was() {
	let mut phone = Phone::watching_stream();
	let (video, chat) = (phone.drawn("video"), phone.drawn("chat"));
	let pull = pull_to(&mut phone, 0.1);
	let_go(&mut phone, pull, 0);
	assert!(phone.tagged("mini-player").is_none());
	assert_at(phone.drawn("video"), video);
	assert_at(phone.drawn("chat"), chat);
	assert!((background(&phone) - 1.).abs() < f32::EPSILON);
	assert!(phone.back_handler().is_some());
	assert!(phone.tagged("live-title").is_some());
}

#[test]
fn without_the_mini_player_a_pulled_player_leaves_down_the_window_and_closes() {
	let mut phone = Phone::watching_stream();
	phone.prefer(|preferences| preferences.playback.mini_player = false);
	let start = phone.drawn("video");
	let pull = pull_to(&mut phone, 0.5);
	assert!(phone.tagged("mini-player").is_none());
	assert_at(phone.drawn("video"), Area {
		top: start.top + 400.,
		bottom: start.bottom + 400.,
		..start
	});
	let_go(&mut phone, pull, 1);
	assert_eq!(phone.video(), None);
	assert!(!phone.host.streams().contains(&"playback"));
}

#[test]
fn a_player_left_otherwise_goes_down_to_the_bar_as_a_pulled_one_does() {
	let mut phone = Phone::watching_stream();
	let video = phone.video();
	let start = phone.drawn("video");
	leave(&mut phone, 0.);
	assert_at(phone.drawn("video"), start);
	assert!(
		phone.tagged("chat-panel").is_some(),
		"the host moves the player from where it is"
	);
	phone.sync();
	let frame = phone.drawn("mini-player-video");
	assert_at(phone.drawn("video"), frame);
	assert!(phone.tagged("chat-panel").is_none());
	assert_eq!(phone.video(), video);

	phone.watch(stream());
	assert_at(phone.drawn("video"), start);
	assert_eq!(phone.video(), video);
}

#[test]
fn the_bar_takes_taps_as_soon_as_the_user_leaves_the_player() {
	let mut phone = Phone::watching_stream();
	let start = phone.drawn("video");
	let is_whole = |phone: &mut Phone| {
		assert_at(phone.drawn("video"), start);
		assert!((opacity(phone, "chat") - 1.).abs() < f32::EPSILON);
		assert!((background(phone) - 1.).abs() < f32::EPSILON);
		assert!(phone.tagged("mini-player").is_none());
	};

	leave(&mut phone, 0.3);
	assert!(phone.tagged("chat").is_none(), "it would take the taps");
	phone.screen().tap("Close player");
	phone.sync();
	assert_eq!(phone.video(), None);
	phone.watch(stream());
	phone.plays();
	is_whole(&mut phone);

	leave(&mut phone, 0.3);
	phone.screen().tap("Pause");
	phone.sync();
	let asked = told(&mut phone, "set_playing");
	assert_eq!(asked.last().expect("the player is told")["playing"], false);
	let frame = phone.drawn("mini-player-video");
	assert_at(phone.drawn("video"), frame);

	phone.watch(stream());
	leave(&mut phone, 0.3);
	let details = phone.tagged("mini-player").expect("the bar is shown");
	assert!(phone.host.app.view(details).is(PropId::Clickable));
	phone.screen().app.click(details);
	phone.sync();
	is_whole(&mut phone);
}

#[test]
fn only_the_bar_says_what_plays_as_soon_as_the_user_leaves_the_player() {
	let mut phone = Phone::watching_stream();
	leave(&mut phone, 0.3);
	let spoken = phone.host.app.spoken();
	let titles = spoken.iter().filter(|text| text.contains("Chess all day"));
	assert_eq!(titles.count(), 1, "{spoken:?}");
	assert!(phone.tagged("mini-player").is_some());
	assert!(phone.tagged("controls").is_none());
}

#[test]
fn a_turned_video_is_not_pulled_and_is_in_the_bar_at_once() {
	let mut phone = Phone::watching_video();
	phone.turn(true);
	let video = phone.video();
	assert_eq!(finger(&phone), None);
	let back = phone.back_handler().expect("the player takes back");
	phone.screen().app.back(back, false);
	phone.screen().sync();
	let frame = phone.drawn("mini-player-video");
	assert_at(phone.drawn("video"), frame);
	assert_eq!(phone.video(), video);

	phone.turn(false);
	let frame = phone.drawn("mini-player-video");
	assert_at(phone.drawn("video"), frame);
}

#[test]
fn a_pull_puts_the_keyboard_of_the_chat_away() {
	let mut phone = Phone::chatting(|_| None);
	phone.watch(stream());
	phone.plays();
	let _chat = phone.join_chat();
	let input = (phone.host.app).only(|view| view.kind == Some(NodeKind::TextInput));
	phone.screen().app.focus_changed(Some(input));
	phone.sync();
	let (pull, _) = finger(&phone).expect("the video is pulled down");
	phone.screen().app.drag_started(pull);
	let batches = phone.screen().app.take_batches();
	let mut batches = batches.iter().map(|bytes| Batch::parse(bytes).unwrap());
	assert!(batches.any(|batch| batch.ops().any(|op| matches!(op, Op::Blur { .. }))));
}
