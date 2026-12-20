use std::mem;

use gpui::android::{
	AppExt, HostCall, HostError, ReadPreference, ReadSecret, WritePreference, WriteSecret,
};
use gpui::prelude::*;
use gpui::{App, Task, TaskExt};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::settings::Preferences;

const KEY: &str = "preferences";
const AD_PROXY_KEY: &str = "ad_proxy";

/// The user's preferences, kept as JSON in Android's `SharedPreferences`, apart from the ad proxies:
/// their addresses can have a password, so they are a secret, which Android encrypts and does not
/// back up. Views observe the store's entity for changes.
#[derive(Debug, Default)]
pub struct PreferencesStore {
	preferences: Preferences,
}

impl PreferencesStore {
	/// Reads the preferences that the app kept, or the defaults if it kept none or they cannot be
	/// read.
	pub fn load(cx: &App) -> Task<Self> {
		let stored = cx.call_host(&ReadPreference { key: KEY });
		let ad_proxy = cx.call_host(&ReadSecret { key: AD_PROXY_KEY });
		cx.foreground_executor().spawn(async move {
			let preferences = Preferences {
				ad_proxy: parsed(AD_PROXY_KEY, ad_proxy.await),
				..parsed(KEY, stored.await)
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
		let before = mem::replace(&mut self.preferences, changed);
		cx.notify();
		let preferences = cx.call_host(&WritePreference {
			key: KEY,
			value: Some(&to_json(&self.preferences)),
		});
		keep(preferences, cx);
		if self.preferences.ad_proxy != before.ad_proxy {
			let ad_proxy = cx.call_host(&WriteSecret {
				key: AD_PROXY_KEY,
				value: Some(&to_json(&self.preferences.ad_proxy)),
			});
			keep(ad_proxy, cx);
		}
	}
}

fn parsed<T: DeserializeOwned + Default>(
	key: &str, stored: Result<Option<String>, HostError>,
) -> T {
	match stored {
		Ok(Some(json)) => serde_json::from_str(&json).unwrap_or_else(|_| {
			// The error can quote what is stored, such as a proxy's password.
			log::error!("the stored {key} cannot be parsed");
			T::default()
		}),
		Ok(None) => T::default(),
		Err(error) => {
			log::error!("the stored {key} cannot be read: {error}");
			T::default()
		}
	}
}

fn to_json(value: &impl Serialize) -> String {
	serde_json::to_string(value).expect("the preferences have string keys")
}

fn keep(write: HostCall<()>, cx: &App) {
	cx.foreground_executor().spawn(write).detach_and_log_err(cx);
}

#[cfg(test)]
mod tests {
	use gpui::Entity;
	use gpui::android::{HostError, HostEvent, HostRequest, RequestId, TestApp};
	use serde_json::{Value, json};

	use super::*;
	use crate::settings::{
		AdProxyPreferences, BrowsePreferences, ChatPreferences, PlaybackPreferences,
		TimestampFormat,
	};
	use crate::ui::{StreamSort, ThemeMode};

	type Stored<'a> = Result<Option<&'a str>, HostError>;

	fn answer(app: &mut TestApp, request: RequestId, stored: Stored<'_>) {
		app.send(match stored {
			Ok(stored) => HostEvent::Reply {
				request,
				value: json!(stored).to_string(),
			},
			Err(error) => HostEvent::RequestFailed { request, error },
		});
	}

	fn loaded(
		preferences: Stored<'_>, ad_proxy: Stored<'_>,
	) -> (TestApp, Entity<PreferencesStore>) {
		let mut app = TestApp::new();
		let store = app.update(|cx| PreferencesStore::load(cx));
		let requests = app.take_host_requests();
		let [
			HostRequest::Call {
				request: preferences_request,
				name: "gpui.read_preference",
				..
			},
			HostRequest::Call {
				request: ad_proxy_request,
				name: "gpui.read_secret",
				..
			},
		] = requests[..]
		else {
			panic!("the store reads the preferences and the ad proxies, not {requests:?}");
		};
		answer(&mut app, preferences_request, preferences);
		answer(&mut app, ad_proxy_request, ad_proxy);
		let store = app.block_on(store);
		let store = app.update(|cx| cx.new(|_| store));
		(app, store)
	}

	fn preferences(stored: Stored<'_>, ad_proxy: Stored<'_>) -> Preferences {
		let (mut app, store) = loaded(stored, ad_proxy);
		app.update(|cx| store.read(cx).preferences().clone())
	}

	fn update(
		app: &mut TestApp, store: &Entity<PreferencesStore>, change: impl FnOnce(&mut Preferences),
	) {
		app.update(|cx| store.update(cx, |store, cx| store.update(change, cx)));
	}

	/// What the app has had the host keep since the last call, each with the method that keeps it.
	fn kept(app: &mut TestApp) -> Vec<(&'static str, String)> {
		let requests = app.take_host_requests().into_iter();
		requests
			.map(|request| {
				let HostRequest::Call {
					name, arguments, ..
				} = request
				else {
					panic!("the store only writes, not {request:?}");
				};
				let arguments: Value = serde_json::from_str(&arguments).unwrap();
				(name, arguments["value"].as_str().unwrap().to_owned())
			})
			.collect()
	}

	#[test]
	fn the_preferences_are_as_the_user_left_them_once_the_app_starts_again() {
		let (mut app, store) = loaded(Ok(None), Ok(None));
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
				"http://user:password@b.example:8080".parse().unwrap(),
				"http://a.example".parse().unwrap(),
			];
			preferences.chat.font_size = 18.;
			preferences.chat.timestamp_format = TimestampFormat::TwelveHour;
			preferences.chat.ffz_emotes = false;
			preferences.browse = BrowsePreferences {
				category_sort: StreamSort::ViewersHighToLow,
				live_channel_sort: StreamSort::ViewersLowToHigh,
				category_stream_sort: StreamSort::RecentlyStarted,
			};
			preferences.following_sort = StreamSort::ViewersHighToLow;
			preferences.recent_searches.add("chess");
			preferences.recent_searches.add("go");
			preferences.recent_emotes.add("Kappa");
			preferences.recent_emotes.add("catJAM");
		});
		let [
			("gpui.write_preference", stored),
			("gpui.write_secret", ad_proxy),
		] = &kept(&mut app)[..]
		else {
			panic!("the preferences and the ad proxies are kept once");
		};
		assert!(!stored.contains("password"));
		let saved = app.update(|cx| store.read(cx).preferences().clone());
		assert_eq!(saved.theme, ThemeMode::Dark);
		assert_eq!(saved.recent_emotes.tokens(), ["catJAM", "Kappa"]);
		assert_eq!(preferences(Ok(Some(stored)), Ok(Some(ad_proxy))), saved);
		assert!(!format!("{saved:?}").contains("password"));
	}

	#[test]
	fn an_update_that_changes_nothing_is_not_kept() {
		let (mut app, store) = loaded(Ok(None), Ok(None));
		update(&mut app, &store, |preferences| {
			preferences.theme = ThemeMode::System;
		});
		assert_eq!(kept(&mut app), []);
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
			assert_eq!(
				preferences(Ok(stored), Ok(stored)),
				Preferences::default(),
				"{stored:?}"
			);
		}
		let failed = || Err(HostError::Failed("not a string".to_owned()));
		assert_eq!(preferences(failed(), failed()), Preferences::default());
	}

	#[test]
	fn a_corrupt_section_leaves_the_others_as_they_were() {
		let stored = json!({
			"theme": "sepia",
			"playback": { "mini_player": false },
			"chat": { "font_size": "large" },
			"browse": { "live_channel_sort": "alphabetical" },
			"recent_searches": ["chess"],
			"recent_emotes": {"Kappa": 1},
			"later": 1,
		});
		let ad_proxy = json!({ "enabled": true, "urls": ["http://a.example"] });
		let read = preferences(
			Ok(Some(&stored.to_string())),
			Ok(Some(&ad_proxy.to_string())),
		);
		assert_eq!(read, Preferences {
			playback: PlaybackPreferences {
				mini_player: false,
				..PlaybackPreferences::default()
			},
			ad_proxy: AdProxyPreferences {
				enabled: true,
				urls: vec!["http://a.example".parse().unwrap()],
			},
			recent_searches: vec!["chess".to_owned()].into(),
			..Preferences::default()
		});
	}

	#[test]
	fn preferences_kept_before_browse_had_any_are_read_with_its_defaults() {
		let stored = json!({ "theme": "dark", "chat": { "mention_sounds": false } });
		let read = preferences(Ok(Some(&stored.to_string())), Ok(None));
		assert_eq!(read, Preferences {
			theme: ThemeMode::Dark,
			chat: ChatPreferences {
				mention_sounds: false,
				..ChatPreferences::default()
			},
			..Preferences::default()
		});
	}

	#[test]
	fn channel_points_are_claimed_unless_the_user_turned_it_off() {
		let auto_claim = |stored: Value| {
			let read = preferences(Ok(Some(&stored.to_string())), Ok(None));
			read.chat.auto_claim_channel_points
		};
		assert!(auto_claim(json!({})));
		assert!(auto_claim(json!({ "chat": { "mention_sounds": false } })));
		assert!(!auto_claim(
			json!({ "chat": { "auto_claim_channel_points": false } })
		));
	}

	#[test]
	fn a_number_out_of_its_range_is_moved_into_it_as_it_is_read_and_as_it_is_set() {
		let stored = json!({
			"playback": { "landscape_chat_width": 1.5 },
			"chat": { "font_size": 900, "emote_scale": 0, "manual_delay_seconds": -3 },
		});
		let read = preferences(Ok(Some(&stored.to_string())), Ok(None));
		assert_eq!(read.playback.landscape_chat_width, None);
		assert_eq!(read.chat, ChatPreferences {
			font_size: 24.,
			emote_scale: 0.5,
			..ChatPreferences::default()
		});

		let (mut app, store) = loaded(Ok(None), Ok(None));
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
