use gpui::native::{AppExt, ReadPreference, WritePreference};
use gpui::prelude::*;
use gpui::{App, Task, TaskExt};

use crate::settings::Preferences;

const KEY: &str = "preferences";

/// The user's preferences, kept as JSON in Android's `SharedPreferences`. Views observe its entity
/// for changes.
#[derive(Debug)]
pub struct PreferencesStore {
	preferences: Preferences,
}

impl PreferencesStore {
	/// Reads the preferences that the app kept, or the defaults if it kept none or they cannot be
	/// read.
	pub fn load(cx: &App) -> Task<Self> {
		let stored = cx.call_host(&ReadPreference { key: KEY });
		cx.foreground_executor().spawn(async move {
			let preferences = match stored.await {
				Ok(Some(json)) => serde_json::from_str(&json).unwrap_or_else(|error| {
					log::error!("the stored preferences are not JSON: {error}");
					Preferences::default()
				}),
				Ok(None) => Preferences::default(),
				Err(error) => {
					log::error!("the preferences could not be read: {error}");
					Preferences::default()
				}
			};
			Self {
				preferences: preferences.clamped(),
			}
		})
	}

	#[must_use]
	pub const fn preferences(&self) -> &Preferences {
		&self.preferences
	}

	/// Makes `change` to the preferences, with each number moved into its range, and keeps them.
	pub fn update(&mut self, change: impl FnOnce(&mut Preferences), cx: &mut Context<Self>) {
		let mut changed = self.preferences.clone();
		change(&mut changed);
		let changed = changed.clamped();
		if changed == self.preferences {
			return;
		}
		self.preferences = changed;
		cx.notify();
		self.keep(cx);
	}

	fn keep(&self, cx: &App) {
		let json =
			serde_json::to_string(&self.preferences).expect("the preferences have string keys");
		let write = cx.call_host(&WritePreference {
			key: KEY,
			value: Some(&json),
		});
		cx.foreground_executor().spawn(write).detach_and_log_err(cx);
	}
}

#[cfg(test)]
mod tests {
	use gpui::Entity;
	use gpui::native::{HostError, HostEvent, HostRequest, RequestId, TestApp};
	use serde_json::{Value, json};

	use super::*;
	use crate::settings::{ChatPreferences, PlaybackPreferences, ThemeMode, TimestampFormat};

	fn loaded(answer: impl FnOnce(RequestId) -> HostEvent) -> (TestApp, Entity<PreferencesStore>) {
		let mut app = TestApp::new();
		let store = app.update(|cx| PreferencesStore::load(cx));
		let requests = app.take_host_requests();
		let [
			HostRequest::Call {
				request,
				name: "gpui.read_preference",
				..
			},
		] = requests[..]
		else {
			panic!("the store reads the preferences, not {requests:?}");
		};
		app.send(answer(request));
		let store = app.block_on(store);
		let store = app.update(|cx| cx.new(|_| store));
		(app, store)
	}

	fn loaded_from(stored: Option<&str>) -> (TestApp, Entity<PreferencesStore>) {
		loaded(|request| HostEvent::Reply {
			request,
			value: json!(stored).to_string(),
		})
	}

	fn preferences(stored: Option<&str>) -> Preferences {
		let (mut app, store) = loaded_from(stored);
		app.update(|cx| store.read(cx).preferences().clone())
	}

	fn update(
		app: &mut TestApp, store: &Entity<PreferencesStore>, change: impl FnOnce(&mut Preferences),
	) {
		app.update(|cx| store.update(cx, |store, cx| store.update(change, cx)));
	}

	/// What the app has had the host keep since the last call.
	fn kept(app: &mut TestApp) -> Vec<String> {
		let requests = app.take_host_requests();
		let writes = requests.into_iter().filter_map(|request| match request {
			HostRequest::Call {
				name: "gpui.write_preference",
				arguments,
				..
			} => Some(arguments),
			_ => None,
		});
		writes
			.map(|arguments| {
				let arguments: Value = serde_json::from_str(&arguments).unwrap();
				assert_eq!(arguments["key"], KEY);
				arguments["value"].as_str().unwrap().to_owned()
			})
			.collect()
	}

	#[test]
	fn the_preferences_are_as_the_user_left_them_once_the_app_starts_again() {
		let (mut app, store) = loaded_from(None);
		update(&mut app, &store, |preferences| {
			preferences.theme = ThemeMode::Dark;
			preferences.playback = PlaybackPreferences {
				picture_in_picture: false,
				mini_player: false,
				low_latency: false,
				landscape_chat_width: Some(0.35),
			};
			preferences.ad_proxy.enabled = true;
			preferences.ad_proxy.urls = vec![
				"http://user:password@b.example:8080".to_owned(),
				"http://a.example".to_owned(),
			];
			preferences.chat.font_size = 18.;
			preferences.chat.timestamp_format = TimestampFormat::TwelveHour;
			preferences.chat.ffz_emotes = false;
		});
		let [json] = &kept(&mut app)[..] else {
			panic!("a change is kept once");
		};
		let saved = app.update(|cx| store.read(cx).preferences().clone());
		assert_eq!(saved.theme, ThemeMode::Dark);
		assert_eq!(preferences(Some(json)), saved);
		assert!(!format!("{saved:?}").contains("password"));
	}

	#[test]
	fn an_update_that_changes_nothing_is_not_kept() {
		let (mut app, store) = loaded_from(None);
		update(&mut app, &store, |preferences| {
			preferences.theme = ThemeMode::System;
		});
		assert_eq!(kept(&mut app), Vec::<String>::new());
	}

	#[test]
	fn missing_or_corrupt_preferences_are_the_defaults() {
		for stored in [
			None,
			Some(""),
			Some("{"),
			Some("[]"),
			Some("null"),
			Some("{}"),
		] {
			assert_eq!(preferences(stored), Preferences::default(), "{stored:?}");
		}
		let (mut app, store) = loaded(|request| HostEvent::RequestFailed {
			request,
			error: HostError::Failed("not a string".to_owned()),
		});
		app.update(|cx| assert_eq!(*store.read(cx).preferences(), Preferences::default()));
	}

	#[test]
	fn a_corrupt_section_leaves_the_others_as_they_were() {
		let stored = json!({
			"theme": "sepia",
			"playback": { "mini_player": false },
			"ad_proxy": { "enabled": true, "urls": "http://a.example" },
			"chat": { "font_size": "large" },
			"later": 1,
		});
		assert_eq!(preferences(Some(&stored.to_string())), Preferences {
			playback: PlaybackPreferences {
				mini_player: false,
				..PlaybackPreferences::default()
			},
			..Preferences::default()
		});
	}

	#[test]
	fn a_number_out_of_its_range_is_moved_into_it_as_it_is_read_and_as_it_is_set() {
		let stored = json!({
			"playback": { "landscape_chat_width": 1.5 },
			"chat": { "font_size": 900, "emote_scale": 0, "manual_delay_seconds": -3 },
		});
		let read = preferences(Some(&stored.to_string()));
		assert_eq!(read.playback.landscape_chat_width, None);
		assert_eq!(read.chat, ChatPreferences {
			font_size: 24.,
			emote_scale: 0.5,
			..ChatPreferences::default()
		});

		let (mut app, store) = loaded_from(None);
		update(&mut app, &store, |preferences| {
			preferences.playback.landscape_chat_width = Some(f32::NAN);
			preferences.chat.message_spacing = 40.;
		});
		app.update(|cx| {
			let preferences = store.read(cx).preferences();
			assert_eq!(preferences.playback.landscape_chat_width, None);
			assert_eq!(preferences.chat.message_spacing.to_bits(), 16_f32.to_bits());
		});
	}
}
