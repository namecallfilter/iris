use std::fmt::{self, Debug, Formatter};

use gpui::android::{
	AccessibleElement, BackHandlingElement, HostError, HostItems, KeyboardAvoidingElement,
	LiveRegion, SafeAreaElement,
};
use gpui::components::{
	Button, ButtonSize, LinearWavyProgressIndicator, LoadingIndicator, Theme, TypeStyleExt,
};
use gpui::material_symbols::REFRESH;
use gpui::prelude::*;
use gpui::{
	AnyElement, AsyncApp, Entity, EventEmitter, Hsla, Pixels, ReadGlobal, SharedString, Task,
	WeakEntity, Window, div, px,
};
use gpui_android_webview::{PageEvent, PageTheme, WebPage, WebPageConfig, WebPageOptions, cookies};
use thiserror::Error;

use super::oauth::{ANSWERS, Authorization, OAuthError};
use super::saved_session::WebSession;
use super::{AuthStore, SavedSession};
use crate::api::{ApiError, CurrentUser, InvalidCredential, Secret};
use crate::ui::{ErrorBanner, PageHeader, color_scheme, is_dark, spacing};

/// How tall the wavy indicator over the page is, which the page leaves room for whether it shows or
/// not.
const PROGRESS_HEIGHT: Pixels = px(10.);

/// Where the cookies of the user's session on Twitch's website are read.
const WEBSITE: &str = "https://www.twitch.tv/";
/// The user agent of Chrome, as Twitch does not list `WebView` among the browsers that its website
/// supports.
const USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/149.0.0.0 Mobile Safari/537.36";

/// The screen on which the user logs in on Twitch's website and lets the app use their account,
/// which then signs in an [`AuthStore`].
pub struct LoginScreen {
	auth: Entity<AuthStore>,
	stage: Stage,
	/// Signs in from the page on, until the user gives it up. Dropping it closes the page.
	signing_in: Option<Task<()>>,
}

/// The user is done with a [`LoginScreen`]: they signed in, or went back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoginClosed;

enum Stage {
	/// Twitch's page opens as the screen is first drawn, in the app's theme in the window.
	Opening,
	/// The user is on Twitch's website.
	Page {
		page: WebPage,
		/// The app's theme, which the page was last given with its background.
		theme: PageTheme,
		is_loading: bool,
		can_go_back: bool,
	},
	/// The user let the app in, and Twitch is asked who they are.
	Confirming,
	Failed(SharedString),
}

/// Why a sign-in failed. The messages have no URL, token or cookie, and name no user.
#[derive(Debug, Error)]
pub(super) enum LoginError {
	// The host logs why, and the text of the error can quote what the page or a cookie says.
	#[error("the host could not show the page or read its cookies")]
	Host,
	#[error("the page was not loaded")]
	NotLoaded,
	#[error("the page was closed")]
	PageClosed,
	#[error(transparent)]
	Answer(#[from] OAuthError),
	#[error("nobody is logged in on Twitch's website")]
	NoWebSession,
	#[error(transparent)]
	Credential(#[from] InvalidCredential),
	#[error(transparent)]
	Twitch(#[from] ApiError),
}

impl From<HostError> for LoginError {
	fn from(_: HostError) -> Self {
		Self::Host
	}
}

impl LoginError {
	const fn message(&self) -> &'static str {
		match self {
			Self::NotLoaded => "Couldn't load Twitch's sign-in page. Check your connection.",
			Self::Host => "Couldn't open Twitch's sign-in page.",
			Self::PageClosed => "Twitch's sign-in page closed unexpectedly.",
			Self::Answer(OAuthError::Refused) => "Twitch didn't let Iris use your account.",
			Self::Twitch(ApiError::Transport(_)) => "Twitch could not be reached.",
			Self::Answer(OAuthError::Invalid)
			| Self::NoWebSession
			| Self::Credential(_)
			| Self::Twitch(_) => "Twitch didn't confirm the sign-in.",
		}
	}
}

impl EventEmitter<LoginClosed> for LoginScreen {}

impl Debug for LoginScreen {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("LoginScreen").finish_non_exhaustive()
	}
}

impl LoginScreen {
	/// The screen, which opens Twitch's page as it is first drawn.
	#[must_use]
	pub const fn new(auth: Entity<AuthStore>) -> Self {
		Self {
			auth,
			stage: Stage::Opening,
			signing_in: None,
		}
	}

	/// Gives the sign-in up, as the user left the screen, which can take a while to move out.
	pub fn give_up(&mut self) {
		drop(self.signing_in.take());
	}

	fn retry(&mut self, cx: &mut Context<Self>) {
		*self = Self::new(self.auth.clone());
		cx.notify();
	}

	/// Opens Twitch's page in `theme`, which shows `background` until it draws, and signs in from
	/// it.
	fn open(&mut self, theme: PageTheme, background: Hsla, cx: &mut Context<Self>) -> WebPage {
		let authorization = Authorization::new();
		let (page, events) = WebPage::open(cx, &WebPageOptions {
			url: &authorization.url(),
			user_agent: Some(USER_AGENT),
			dom_storage: true,
			block_urls: &ANSWERS,
			theme,
			background_color: Some(background),
			..WebPageOptions::default()
		});
		let auth = self.auth.clone();
		self.signing_in = Some(cx.spawn(async move |this, cx| {
			let signed_in = sign_in(&this, &auth, events, &authorization, cx).await;
			// The task ends with the screen, so the screen is there.
			let _ = this.update(cx, |this, cx| {
				match signed_in {
					Ok(()) => cx.emit(LoginClosed),
					Err(error) => {
						log::warn!("signing in failed: {error}");
						this.stage = Stage::Failed(error.message().into());
					}
				}
				cx.notify();
			});
		}));
		self.stage = Stage::Page {
			page,
			theme,
			is_loading: true,
			can_go_back: false,
		};
		page
	}

	fn set_loading(&mut self, loading: bool, cx: &mut Context<Self>) {
		if let Stage::Page { is_loading, .. } = &mut self.stage {
			*is_loading = loading;
			cx.notify();
		}
	}

	fn set_can_go_back(&mut self, can: bool, cx: &mut Context<Self>) {
		if let Stage::Page { can_go_back, .. } = &mut self.stage {
			*can_go_back = can;
			cx.notify();
		}
	}
}

/// Signs `auth` in as the user who answers `authorization` on the page of `events`, which is closed
/// once they do.
async fn sign_in(
	this: &WeakEntity<LoginScreen>, auth: &Entity<AuthStore>, events: HostItems<PageEvent>,
	authorization: &Authorization, cx: &mut AsyncApp,
) -> Result<(), LoginError> {
	let oauth_token = answer(this, events, authorization, cx).await?;
	// The screen has not gone, as the task goes with it.
	let _ = this.update(cx, |this, cx| {
		this.stage = Stage::Confirming;
		cx.notify();
	});
	let cookies = cx.update(|cx| cookies(cx, WEBSITE)).await?;
	let mut web = WebSession::from_cookies(&cookies).ok_or(LoginError::NoWebSession)?;
	let (session, integrity) = cx.update(|cx| web.connect(cx))?;

	let twitch = auth.read_with(cx, |auth, _| auth.twitch().clone());
	let user = twitch.send_with(session.clone(), CurrentUser).await?;
	web.integrity = integrity.page.read_with(cx, |page, _| page.grant.clone());
	let session = session.with_integrity(web.integrity.clone());
	let saved = SavedSession {
		oauth_token,
		web,
		user,
	};
	auth.update(cx, |auth, cx| auth.sign_in(saved, session, integrity, cx));
	Ok(())
}

/// Waits for Twitch's answer, and has the screen show how the page is doing meanwhile.
async fn answer(
	this: &WeakEntity<LoginScreen>, mut events: HostItems<PageEvent>,
	authorization: &Authorization, cx: &mut AsyncApp,
) -> Result<Secret, LoginError> {
	while let Some(event) = events.next().await {
		let event = event?;
		if let Some(answer) = main_url(&event).and_then(|url| authorization.answer(url)) {
			return Ok(answer?);
		}
		// The screen has not gone, as the task goes with it.
		let _ = match event {
			PageEvent::Started { .. } => this.update(cx, |this, cx| this.set_loading(true, cx)),
			PageEvent::Finished { .. } => this.update(cx, |this, cx| this.set_loading(false, cx)),
			PageEvent::Visited { can_go_back, .. } => {
				this.update(cx, |this, cx| this.set_can_go_back(can_go_back, cx))
			}
			PageEvent::Failed { .. } | PageEvent::HttpError { status: 500.., .. } => {
				return Err(LoginError::NotLoaded);
			}
			PageEvent::RendererGone { .. } => return Err(LoginError::PageClosed),
			_ => Ok(()),
		};
	}
	Err(LoginError::PageClosed)
}

/// The URL that the page itself, not a frame in it, goes to.
fn main_url(event: &PageEvent) -> Option<&str> {
	match event {
		PageEvent::Navigating { url }
		| PageEvent::NavigationBlocked {
			url,
			main_frame: true,
		}
		| PageEvent::Started { url }
		| PageEvent::Visited { url, .. }
		| PageEvent::Failed { url, .. }
		| PageEvent::HttpError { url, .. } => Some(url),
		_ => None,
	}
}

impl Render for LoginScreen {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let theme = if is_dark(window, cx) {
			PageTheme::Dark
		} else {
			PageTheme::Light
		};
		let close = cx.listener(|_, _, _, cx| cx.emit(LoginClosed));
		let header = div()
			.test_tag("login-title")
			.child(PageHeader::new("Sign in").on_back(close));
		let mut went_back = None;
		let content: AnyElement = match &mut self.stage {
			Stage::Opening => {
				let page = self.open(theme, scheme.background.into(), cx);
				page_view(page, /* is_loading= */ true)
			}
			Stage::Page {
				page,
				theme: shown,
				is_loading,
				can_go_back,
			} => {
				if *shown != theme {
					*shown = theme;
					let config = WebPageConfig {
						theme: Some(theme),
						background_color: Some(scheme.background.into()),
						..WebPageConfig::default()
					};
					(cx.foreground_executor())
						.spawn(page.configure(cx, &config))
						.detach_and_log_err(cx);
				}
				went_back = can_go_back.then_some(*page);
				page_view(*page, *is_loading)
			}
			Stage::Confirming => {
				let type_style = Theme::global(cx).typography.body_large;
				div()
					.flex()
					.flex_col()
					.size_full()
					.items_center()
					.justify_center()
					.gap(spacing::LG)
					.bg(scheme.background)
					.child(LoadingIndicator::indeterminate("confirming", "Loading").contained())
					.child(
						div()
							.type_style(type_style)
							.text_color(scheme.on_surface_variant)
							.accessibility(|text| text.live_region(LiveRegion::Polite))
							.child("Signing you in…"),
					)
					.into_any_element()
			}
			Stage::Failed(message) => div()
				.flex()
				.flex_col()
				.size_full()
				.justify_center()
				.p(spacing::LG)
				.child(
					div()
						.flex()
						.flex_col()
						.gap(spacing::LG)
						.w_full()
						.max_w(px(520.))
						.mx_auto()
						.child(ErrorBanner::new(message.clone()))
						.child(
							Button::filled("retry", "Try again")
								.icon(REFRESH.svg())
								.button_size(ButtonSize::Medium)
								.w_full()
								.on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
						),
				)
				.into_any_element(),
		};
		div()
			.flex()
			.flex_col()
			.size_full()
			.bg(scheme.background)
			.safe_area_padding()
			.avoid_keyboard()
			.when_some(went_back, |screen, page| {
				screen.on_back(move |_, _, cx| {
					cx.foreground_executor()
						.spawn(page.go_back(cx))
						.detach_and_log_err(cx);
				})
			})
			.child(header)
			.child(div().flex_1().min_h(px(0.)).child(content))
	}
}

/// Twitch's `page`, under a wavy indicator while it `is_loading`.
fn page_view(page: WebPage, is_loading: bool) -> AnyElement {
	let progress = is_loading.then(|| {
		LinearWavyProgressIndicator::indeterminate("loading", "Loading")
			.w_full()
			.h(PROGRESS_HEIGHT)
	});
	div()
		.flex()
		.flex_col()
		.size_full()
		.child(div().h(PROGRESS_HEIGHT).px(spacing::LG).children(progress))
		.child(div().flex_1().min_h(px(0.)).child(page.view().size_full()))
		.into_any_element()
}
