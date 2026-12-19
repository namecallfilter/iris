mod phone;

use std::cell::RefCell;
use std::rc::Rc;

use gpui::WindowAppearance;
use gpui::android::{Role, SystemBarIcons};
use gpui::prelude::*;
use gpui_android_wire::{NodeKind, PropId};
use serde_json::json;

use self::phone::Phone;
use super::{SettingsEvent, SettingsScreen};
use crate::api::User;
use crate::settings::PreferencesStore;
use crate::ui::tests::screen::Screen;

const CHAT_SECTIONS: [&str; 5] = ["Text", "Timing", "Alerts", "Emotes", "Badges and paints"];

/// Each switch, and where the phone keeps what it sets.
const SWITCHES: [(&str, &str); 28] = [
	("Picture-in-picture", "/playback/picture_in_picture"),
	("Mini-player", "/playback/mini_player"),
	("Low latency", "/playback/low_latency"),
	("Timestamps", "/chat/show_timestamps"),
	("Show deleted messages", "/chat/show_deleted_messages"),
	("Auto-sync chat", "/chat/auto_sync"),
	("Highlight mentions and replies", "/chat/highlight_mentions"),
	("Mention and reply sounds", "/chat/mention_sounds"),
	(
		"Auto claim channel points",
		"/chat/auto_claim_channel_points",
	),
	("Watch streak popups", "/chat/show_watch_streak_popups"),
	(
		"Highlight first-time chatters",
		"/chat/highlight_first_messages",
	),
	("Subscription notices", "/chat/show_subscription_notices"),
	("Announcements", "/chat/show_announcements"),
	("Raid notices", "/chat/show_raid_notices"),
	("Timeouts and bans", "/chat/show_moderation_notices"),
	("Emote autocomplete", "/chat/emote_autocomplete"),
	("Show emotes", "/chat/show_emotes"),
	("Twitch emotes", "/chat/twitch_emotes"),
	("7TV emotes", "/chat/seven_tv_emotes"),
	("BetterTTV emotes", "/chat/bttv_emotes"),
	("FrankerFaceZ emotes", "/chat/ffz_emotes"),
	("Show badges", "/chat/show_badges"),
	("Twitch badges", "/chat/twitch_badges"),
	("7TV badges", "/chat/seven_tv_badges"),
	("BetterTTV badges", "/chat/bttv_badges"),
	("FrankerFaceZ badges", "/chat/ffz_badges"),
	("7TV paints", "/chat/seven_tv_paints"),
	("Animated paints", "/chat/animated_paints"),
];

/// Each slider that applies from the start, a value to drag it to, where the phone keeps it, and
/// what the row then says.
const SLIDERS: [(&str, f32, &str, &str); 6] = [
	(
		"Landscape chat width",
		0.5,
		"/playback/landscape_chat_width",
		"50%",
	),
	("Font size", 18., "/chat/font_size", "18"),
	("Message scale", 1.5, "/chat/message_scale", "150%"),
	("Message spacing", 10., "/chat/message_spacing", "10"),
	("Emote scale", 2., "/chat/emote_scale", "200%"),
	("Badge scale", 0.5, "/chat/badge_scale", "50%"),
];

fn unfolded() -> Phone {
	let mut phone = Phone::new();
	unfold(&mut phone);
	phone
}

fn unfold(phone: &mut Phone) {
	for section in CHAT_SECTIONS {
		phone.tap(section);
	}
}

#[test]
fn each_switch_turns_its_own_preference() {
	let mut phone = unfolded();
	for (title, pointer) in SWITCHES {
		let before = phone.kept();
		let was_on = before.pointer(pointer).unwrap().as_bool().unwrap();
		assert_eq!(phone.is_on(title), was_on, "{title}");

		phone.tap(title);
		assert_eq!(phone.is_on(title), !was_on, "{title}");
		let mut expected = before.clone();
		*expected.pointer_mut(pointer).unwrap() = json!(!was_on);
		assert_eq!(phone.kept(), expected, "{title}");

		phone.tap(title);
		assert_eq!(phone.kept(), before, "{title}");
	}
}

#[test]
fn each_slider_sets_its_own_preference_and_shows_it() {
	let mut phone = unfolded();
	for (title, value, pointer, shown) in SLIDERS {
		let mut expected = phone.kept();
		*expected.pointer_mut(pointer).unwrap() = json!(value);
		phone.slide(title, value);
		assert_eq!(phone.kept(), expected, "{title}");
		assert!(phone.has(shown), "{title}");
	}
}

/// Chooses `format` in the menu of timestamp formats.
fn choose_format(phone: &mut Phone, format: &str) {
	phone.tap("Timestamp format");
	assert!(phone.is_covered());
	phone.tap(format);
	assert!(!phone.is_covered());
}

#[test]
fn a_setting_that_does_nothing_as_the_others_are_cannot_be_changed() {
	let mut phone = unfolded();
	assert!(phone.screen.taps("Timestamp format").is_none());
	phone.tap("Timestamps");
	choose_format(&mut phone, "12-hour");
	assert!(phone.has("12-hour") && !phone.has("24-hour"));
	assert_eq!(phone.kept()["chat"]["timestamp_format"], "twelve_hour");

	assert_eq!(phone.thumb("Manual chat delay"), None);
	phone.tap("Auto-sync chat");
	phone.slide("Manual chat delay", 12.);
	assert_eq!(phone.kept()["chat"]["manual_delay_seconds"], json!(12.));

	for (master, dependent) in [
		("Show emotes", "7TV emotes"),
		("Show badges", "7TV badges"),
		("7TV paints", "Animated paints"),
	] {
		assert!(phone.screen.taps(dependent).is_some(), "{dependent}");
		phone.tap(master);
		assert!(phone.screen.taps(dependent).is_none(), "{dependent}");
	}
}

/// Whether the text on the screen and the system bars' icons are those of the dark theme.
fn is_dark(phone: &Phone) -> bool {
	let title = phone.screen.only(|view| view.text == "Theme");
	let is_dark = match phone.screen.view(title).text_color {
		0xe7e0_e8ff => true,
		0x1d1a_20ff => false,
		color => panic!("{color:08x} is the color of text in neither theme"),
	};
	let icons = if is_dark {
		SystemBarIcons::Light
	} else {
		SystemBarIcons::Dark
	};
	assert_eq!(phone.screen.status_bar_icons, Some(icons));
	assert_eq!(phone.screen.navigation_bar_icons, Some(icons));
	is_dark
}

#[test]
fn the_theme_is_the_one_chosen_or_as_the_system_is() {
	let mut phone = Phone::new();
	assert!(phone.is_chosen("System"));
	assert!(!is_dark(&phone));
	phone.turn(WindowAppearance::Dark);
	assert!(is_dark(&phone));

	phone.tap("Light");
	assert!(phone.is_chosen("Light") && !phone.is_chosen("System"));
	assert!(!is_dark(&phone));
	phone.turn(WindowAppearance::Light);
	phone.turn(WindowAppearance::Dark);
	assert!(
		!is_dark(&phone),
		"the chosen theme stays as the system's changes"
	);
	phone.turn(WindowAppearance::Light);

	phone.tap("Dark");
	assert!(is_dark(&phone));
	let mut phone = phone.restart();
	assert!(phone.is_chosen("Dark"));
	assert!(is_dark(&phone));

	phone.tap("System");
	assert!(!is_dark(&phone));
}

#[test]
fn the_settings_are_as_the_user_left_them_once_the_app_starts_again() {
	let mut phone = unfolded();
	phone.tap("Mini-player");
	phone.tap("Raid notices");
	phone.slide("Font size", 20.);
	phone.tap("Timestamps");
	choose_format(&mut phone, "12-hour");
	phone.tap("Ad proxying");
	add(&mut phone, "http://a.example");
	let kept = (phone.kept(), phone.kept_secret());

	let mut phone = phone.restart();
	unfold(&mut phone);
	assert!(!phone.is_on("Mini-player"));
	assert!(!phone.is_on("Raid notices"));
	assert!(phone.has("20"));
	assert!(phone.has("12-hour"));
	assert!(phone.is_on("Ad proxying"));
	assert_eq!(proxies(&phone), ["a.example"]);
	assert_eq!((phone.kept(), phone.kept_secret()), kept);
}

const NO_PROXIES: &str = "Add at least one HTTP proxy.";
const INVALID: &str = "Enter an HTTP proxy URL without a path.";
const DUPLICATE: &str = "That proxy is already in the list.";

fn add(phone: &mut Phone, url: &str) {
	phone.tap("Add proxy");
	phone.type_text(url);
	phone.tap("Save");
}

/// The addresses that the list of proxies shows, the main one first.
fn proxies(phone: &Phone) -> Vec<&str> {
	let texts = phone.screen.texts();
	let names = |at: usize| match at {
		0 => "Main".to_owned(),
		at => format!("Fallback {at}"),
	};
	(0..)
		.map_while(|at| {
			let name = texts.iter().position(|text| *text == names(at))?;
			Some(texts[name + 1])
		})
		.collect()
}

#[test]
fn only_the_url_of_an_http_proxy_that_the_list_does_not_have_is_added() {
	let mut phone = Phone::new();
	assert!(phone.has(NO_PROXIES));
	phone.tap("Add proxy");
	for typed in ["", "proxy.example:8080", "http://proxy.example/path"] {
		phone.type_text(typed);
		assert!(!phone.has(INVALID));
		phone.tap("Save");
		assert!(phone.has(INVALID), "{typed}");
		assert!(phone.has(NO_PROXIES), "{typed}");
	}
	phone.type_text(" http://Proxy.example:8080/ ");
	assert!(!phone.has(INVALID));
	phone.tap("Save");
	assert!(!phone.is_covered());
	assert!(!phone.has(NO_PROXIES));
	assert_eq!(proxies(&phone), ["proxy.example:8080"]);
	assert_eq!(
		phone.kept_secret(),
		json!({
			"enabled": false,
			"urls": ["http://proxy.example:8080"],
		})
	);

	phone.tap("Add proxy");
	phone.type_text("http://proxy.example:8080");
	phone.submit("http://proxy.example:8080");
	assert!(phone.has(DUPLICATE));
	phone.type_text("http://other.example");
	phone.submit("http://other.example");
	assert_eq!(proxies(&phone), ["proxy.example:8080", "other.example"]);
}

#[test]
fn the_password_of_a_proxy_is_kept_as_a_secret_and_shown_only_to_edit_it() {
	let mut phone = Phone::new();
	add(&mut phone, "http://user:hunter2@proxy.example:8080");
	assert_eq!(proxies(&phone), ["proxy.example:8080"]);
	assert!(!phone.kept().to_string().contains("hunter2"));
	let urls = ["http://user:hunter2@proxy.example:8080"];
	assert_eq!(phone.kept_secret()["urls"], json!(urls));
	let shown = |phone: &Phone| {
		phone
			.screen
			.has(|view| view.text.contains("hunter2") || view.label.contains("hunter2"))
	};
	assert!(!shown(&phone));

	phone.tap("Main proxy options");
	phone.tap("Edit");
	assert!(phone.has(urls[0]));
	phone.tap("Cancel");
	assert!(!phone.is_covered());
	assert!(!shown(&phone));
}

#[test]
fn the_proxies_are_edited_moved_and_removed() {
	let mut phone = Phone::new();
	for url in ["http://a.example", "http://b.example", "http://c.example"] {
		add(&mut phone, url);
	}

	phone.tap("Main proxy options");
	assert!(phone.screen.taps("Move up").is_none());
	phone.tap("Move down");
	assert_eq!(proxies(&phone), ["b.example", "a.example", "c.example"]);

	phone.tap("Fallback 2 proxy options");
	assert!(phone.screen.taps("Move down").is_none());
	phone.tap("Move up");
	assert_eq!(proxies(&phone), ["b.example", "c.example", "a.example"]);

	phone.tap("Fallback 1 proxy options");
	phone.tap("Edit");
	phone.type_text("http://a.example");
	phone.tap("Save");
	assert!(phone.has(DUPLICATE));
	phone.type_text("http://d.example:3128");
	phone.tap("Save");
	assert_eq!(proxies(&phone), [
		"b.example",
		"d.example:3128",
		"a.example"
	]);

	phone.tap("Main proxy options");
	phone.tap("Remove");
	let mut phone = phone.restart();
	assert_eq!(proxies(&phone), ["d.example:3128", "a.example"]);

	phone.tap("Main proxy options");
	phone.tap("Edit");
	phone.tap("Save");
	assert!(!phone.is_covered(), "a proxy is no duplicate of itself");
	for _ in 0..2 {
		phone.tap("Main proxy options");
		phone.tap("Remove");
	}
	assert!(phone.has(NO_PROXIES));
	assert_eq!(phone.kept_secret()["urls"], json!([]));
}

#[test]
fn the_menu_of_timestamp_formats_tells_which_is_chosen_and_closes_without_a_choice() {
	let mut phone = unfolded();
	phone.tap("Timestamps");
	let selected = |phone: &Phone| {
		(phone.screen).all(|view| view.is(PropId::Selected) && view.role == Some(Role::RadioButton))
	};
	for (chosen, other) in [("24-hour", "12-hour"), ("12-hour", "24-hour")] {
		let outside = selected(&phone);
		phone.tap("Timestamp format");
		let in_menu: Vec<_> = selected(&phone)
			.into_iter()
			.filter(|node| !outside.contains(node))
			.collect();
		assert_eq!(in_menu.len(), 1, "{chosen}");
		assert_ne!(in_menu[0], phone.screen.taps(other).unwrap(), "{chosen}");

		let menu = phone
			.screen
			.only(|view| view.kind == Some(NodeKind::Overlay));
		phone.screen.app.click_outside(menu);
		phone.settle();
		assert!(!phone.is_covered(), "{chosen}");
		assert!(phone.has(chosen) && !phone.has(other), "{chosen}");
		choose_format(&mut phone, other);
	}
}

#[test]
fn the_version_of_iris_is_shown() {
	let phone = Phone::new();
	assert!(phone.has(env!("CARGO_PKG_VERSION")));
}

#[test]
fn signing_in_opens_the_sign_in_screen() {
	let mut phone = Phone::new();
	assert!(phone.has("Signed out"));
	phone.tap("Sign in to Twitch");
	assert!(phone.screen.app.find_tag("login-title").is_some());
}

#[test]
fn the_account_is_shown_and_can_be_left() {
	let asked = Rc::new(RefCell::new(Vec::new()));
	let log = Rc::clone(&asked);
	let mut screen = Screen::with_state(
		WindowAppearance::Light,
		move |cx| {
			let preferences = cx.new(|_| PreferencesStore::default());
			let settings = cx.new(|cx| SettingsScreen::new(&preferences, cx));
			let user = User {
				id: "1".to_owned(),
				login: "ann_lee".to_owned(),
				display_name: "Ann Lee".to_owned(),
				is_partner: false,
				profile_image_url: None,
			};
			settings.update(cx, |settings, cx| settings.set_account(Some(user), cx));
			cx.subscribe(&settings, move |settings, event, cx| {
				log.borrow_mut().push(*event);
				if *event == SettingsEvent::SignOut {
					settings.update(cx, |settings, cx| settings.set_account(None, cx));
				}
			})
			.detach();
			settings
		},
		|settings, _, _| settings.clone(),
	);
	screen.fill_lists();
	let texts = screen.texts().join("\n");
	assert!(texts.contains("Ann Lee\n@ann_lee\nConnected"), "{texts}");
	screen.tap("Switch Twitch account");
	screen.tap("Sign out of Twitch");
	assert_eq!(*asked.borrow(), [
		SettingsEvent::SignIn,
		SettingsEvent::SignOut
	]);
	assert!(screen.has(|view| view.text == "Signed out"));
	assert!(!screen.has(|view| view.text == "Ann Lee"));
}
