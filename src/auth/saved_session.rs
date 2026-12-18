use std::fmt::{self, Debug, Formatter};

use gpui::android::{AppExt, ReadSecret, WriteSecret};
use gpui::{App, Task, TaskExt};
use gpui_android_webview::Cookies;
use serde::{Deserialize, Serialize};

use super::integrity::Integrity;
use crate::api::{IntegrityGrant, InvalidCredential, Secret, Session, User};
use crate::chat::{ChatAccount, InvalidAccount};

const KEY: &str = "twitch_session";

/// What the app keeps of a sign-in, encrypted with a key of Android's Keystore. Its `Debug` output
/// says neither who the user is nor what the credentials are.
#[derive(Clone, Serialize, Deserialize)]
pub struct SavedSession {
	/// What the user let the app do for them on Twitch's official API.
	pub(super) oauth_token: Secret,
	pub(super) web: WebSession,
	pub(super) user: User,
}

/// What Twitch's website knows the user by, which its GraphQL API takes.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct WebSession {
	token: Secret,
	device_id: Option<Secret>,
	pub integrity: Option<IntegrityGrant>,
}

impl SavedSession {
	/// Reads the session that the app kept, or returns `None` if it kept none or it cannot be read.
	pub fn load(cx: &App) -> Task<Option<Self>> {
		let stored = cx.call_host(&ReadSecret { key: KEY });
		cx.foreground_executor().spawn(async move {
			let stored = match stored.await {
				Ok(stored) => stored?,
				Err(error) => {
					log::error!("the stored session cannot be read: {error}");
					return None;
				}
			};
			let session = serde_json::from_str(&stored).ok();
			if session.is_none() {
				// The error can quote what is stored.
				log::error!("the stored session cannot be parsed");
			}
			session
		})
	}

	/// Keeps the session in place of the one that was kept before.
	pub(super) fn keep(&self, cx: &App) {
		let session = serde_json::to_string(self).expect("the session has string keys");
		store(Some(&session), cx);
	}

	pub(super) fn chat_account(&self) -> Result<ChatAccount, InvalidAccount> {
		let User {
			id,
			login,
			display_name,
			..
		} = &self.user;
		ChatAccount::new(id, login, display_name, self.web.token.expose())
	}

	/// Deletes the session that the app kept.
	pub(super) fn forget(cx: &App) {
		store(None, cx);
	}
}

fn store(value: Option<&str>, cx: &App) {
	let stored = cx.call_host(&WriteSecret { key: KEY, value });
	let executor = cx.foreground_executor();
	executor.spawn(stored).detach_and_log_err(cx);
}

impl Debug for SavedSession {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("SavedSession").finish_non_exhaustive()
	}
}

impl WebSession {
	/// The session of the user who is logged in on Twitch's website, whose cookies these are, if
	/// one is.
	pub fn from_cookies(cookies: &Cookies) -> Option<Self> {
		let cookie = |name| {
			let value = cookies.get(name).filter(|value| !value.is_empty());
			value.map(|value| Secret::from(value.to_owned()))
		};
		Some(Self {
			token: cookie("auth-token")?,
			device_id: cookie("unique_id"),
			integrity: None,
		})
	}

	/// The session for a client to send requests with, and what renews its integrity grant for as
	/// long as it is kept.
	pub fn connect(&self, cx: &mut App) -> Result<(Session, Integrity), InvalidCredential> {
		let (load_integrity, integrity) = Integrity::serve(&self.token, cx);
		let device_id = self.device_id.as_ref().map(Secret::expose);
		let session = Session::new(self.token.expose(), device_id, load_integrity)?;
		Ok((session.with_integrity(self.integrity.clone()), integrity))
	}
}
