use std::fmt::{self, Debug, Formatter};

use gpui::android::{AppExt, ToastDuration};
use gpui::{Context, Entity, EventEmitter, Subscription, Task, TaskExt};
use gpui_android_webview::clear_browsing_data;

use super::integrity::Integrity;
use super::{IntegrityGranted, IntegrityPage, SavedSession};
use crate::api::{CurrentUser, Session, TwitchClient, User};
use crate::chat::ChatAccount;

/// Who is signed in to Twitch. It signs the app's [`TwitchClient`] in and out, and keeps the session
/// across restarts.
pub struct AuthStore {
	twitch: TwitchClient,
	signed_in: Option<SignedIn>,
}

struct SignedIn {
	saved: SavedSession,
	integrity: Integrity,
	_granted: Subscription,
	_rejected: Task<()>,
}

/// Someone signed in, also if they were before, or out, or the user's profile changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountChanged;

impl EventEmitter<AccountChanged> for AuthStore {}

impl Debug for AuthStore {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("AuthStore")
			.field("is_signed_in", &self.signed_in.is_some())
			.finish_non_exhaustive()
	}
}

impl AuthStore {
	/// Signs `twitch` in with the session that the app kept, if it did, without waiting for Twitch
	/// to say that it is still good.
	pub fn new(twitch: TwitchClient, saved: Option<SavedSession>, cx: &mut Context<Self>) -> Self {
		let mut this = Self {
			twitch,
			signed_in: None,
		};
		if let Some(saved) = saved {
			match saved.web.connect(cx) {
				Ok((session, integrity)) => {
					this.start(saved, session, integrity, cx);
					this.update_user(cx);
				}
				Err(error) => log::error!("the stored session cannot be used: {error}"),
			}
		}
		this
	}

	#[must_use]
	pub fn user(&self) -> Option<&User> {
		self.signed_in
			.as_ref()
			.map(|signed_in| &signed_in.saved.user)
	}

	/// Who the signed-in user chats as, or `None` if nobody is signed in.
	#[must_use]
	pub fn chat_account(&self) -> Option<ChatAccount> {
		let account = self.signed_in.as_ref()?.saved.chat_account();
		account
			.inspect_err(|error| log::error!("the user cannot chat: {error}"))
			.ok()
	}

	/// The page that renews the session's integrity grant, which the window is to have
	/// [behind](IntegrityPage::behind) the app.
	#[must_use]
	pub fn integrity_page(&self) -> Option<Entity<IntegrityPage>> {
		let signed_in = self.signed_in.as_ref();
		signed_in.map(|signed_in| signed_in.integrity.page.clone())
	}

	pub(super) const fn twitch(&self) -> &TwitchClient {
		&self.twitch
	}

	/// Signs in with `session`, which `saved` is what the app keeps of, in place of the one before.
	pub(super) fn sign_in(
		&mut self, saved: SavedSession, session: Session, integrity: Integrity,
		cx: &mut Context<Self>,
	) {
		saved.keep(cx);
		self.start(saved, session, integrity, cx);
		Self::changed(cx);
	}

	/// Signs out: aborts the requests that the user's credentials were sent with, and forgets the
	/// credentials, what Twitch answered for them and what Twitch's website keeps in the app.
	pub fn sign_out(&mut self, cx: &mut Context<Self>) {
		self.signed_in = None;
		self.twitch.sign_out();
		SavedSession::forget(cx);
		// The task runs after that of the integrity page, which closes the page as it is dropped.
		// An open page could set cookies again.
		cx.spawn(async move |_, cx| cx.update(|cx| clear_browsing_data(cx)).await)
			.detach_and_log_err(cx);
		Self::changed(cx);
	}

	fn start(
		&mut self, saved: SavedSession, session: Session, integrity: Integrity,
		cx: &mut Context<Self>,
	) {
		self.twitch.sign_in(session);
		let rejected = self.twitch.rejected();
		self.signed_in = Some(SignedIn {
			saved,
			_granted: cx.subscribe(&integrity.page, |this, page, _: &IntegrityGranted, cx| {
				if let Some(SignedIn { saved, .. }) = &mut this.signed_in {
					saved.web.integrity.clone_from(&page.read(cx).grant);
					saved.keep(cx);
				}
			}),
			integrity,
			_rejected: cx.spawn(async move |this, cx| {
				rejected.await;
				// A store that is gone has nobody to sign out.
				let _ = this.update(cx, |this, cx| {
					this.sign_out(cx);
					cx.show_toast(
						"Your Twitch session ended. Sign in again.",
						ToastDuration::Long,
					);
				});
			}),
		});
	}

	/// Asks Twitch who the user is now, as they may have changed their name since they signed in.
	fn update_user(&self, cx: &Context<Self>) {
		let twitch = self.twitch.clone();
		cx.spawn(async move |this, cx| {
			match twitch.send(CurrentUser).await {
				Ok(user) => {
					// A store that is gone shows no user.
					let _ = this.update(cx, |this, cx| this.updated(user, cx));
				}
				Err(error) => log::warn!("asking for the signed-in user failed: {error}"),
			}
		})
		.detach();
	}

	fn updated(&mut self, user: User, cx: &mut Context<Self>) {
		if let Some(SignedIn { saved, .. }) = &mut self.signed_in
			&& saved.user.id == user.id
			&& saved.user != user
		{
			saved.user = user;
			saved.keep(cx);
			Self::changed(cx);
		}
	}

	fn changed(cx: &mut Context<Self>) {
		cx.emit(AccountChanged);
		cx.notify();
	}
}
