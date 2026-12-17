use std::rc::Rc;
use std::sync::Arc;

use gpui::components::{Button, IconButton, Theme, TypeStyleExt};
use gpui::material_symbols::{CLOSE, SEND};
use gpui::native::{
	Accessibility, AccessibleElement, BackHandlingElement, ImeAction, LiveRegion, StyledExt,
	TextInputEvent, TextInputState, WindowExt, text_input,
};
use gpui::prelude::*;
use gpui::{
	AnyElement, Entity, EventEmitter, Pixels, ReadGlobal, SharedString, Subscription, Task, Window,
	div, px, svg,
};

use super::super::ChatStatus;
use super::super::assets::ChatAssets;
use super::super::live::{AccountStatus, LiveChat, LiveChatState, RoomModes, SendError};
use super::super::message::ChatMessage;
use super::emote_picker::{EmotePicked, EmotePicker};
use super::handlers::Handler;
use super::notice_text::{DELETED_PARENT, duration_text, sender_name};
use crate::ui::{color_scheme, radius, spacing, typography};

const PICKER_HEIGHT: Pixels = px(280.);
const FIELD_HEIGHT: Pixels = px(52.);

/// Where the user writes messages, or is asked to sign in.
pub struct Composer {
	chat: Rc<LiveChat>,
	room: Room,
	input: Entity<TextInputState>,
	reply_to: Option<Arc<ChatMessage>>,
	sending: Option<Task<()>>,
	/// Why the last message wasn't sent.
	error: Option<SharedString>,
	picker: Entity<EmotePicker>,
	is_picker_open: bool,
	on_open_login: Option<Handler>,
	_input: Subscription,
	_picker: Subscription,
}

/// Twitch received a message from the user.
pub struct MessageSent;

/// What decides whether and how the user can write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Room {
	pub status: ChatStatus,
	pub account: AccountStatus,
	pub modes: RoomModes,
}

impl From<&LiveChatState> for Room {
	fn from(state: &LiveChatState) -> Self {
		Self {
			status: state.status,
			account: state.account,
			modes: state.modes,
		}
	}
}

impl Room {
	fn hint(&self) -> String {
		match self.status {
			ChatStatus::Connecting => return "Connecting to chat…".to_owned(),
			ChatStatus::Reconnecting => return "Reconnecting to chat…".to_owned(),
			ChatStatus::Unavailable => return "Chat is not available".to_owned(),
			ChatStatus::Connected => {}
		}
		let RoomModes {
			is_emote_only,
			is_subscribers_only,
			followers_only,
			slow,
		} = self.modes;
		let mut hint = "Send a message".to_owned();
		if is_emote_only {
			hint.push_str(" · Emotes only");
		}
		if is_subscribers_only {
			hint.push_str(" · Subs only");
		}
		if followers_only.is_some() {
			hint.push_str(" · Followers only");
		}
		if let Some(pause) = slow {
			hint.push_str(" · One every ");
			hint.push_str(&duration_text(pause));
		}
		hint
	}
}

impl EventEmitter<MessageSent> for Composer {}

impl Composer {
	pub fn new(
		chat: Rc<LiveChat>, room: Room, assets: Entity<ChatAssets>, cx: &mut Context<Self>,
	) -> Self {
		let input = cx.new(TextInputState::new);
		let picker = cx.new(|cx| EmotePicker::new(assets, cx));
		Self {
			chat,
			room,
			_input: cx.subscribe(&input, |composer, _, event, cx| match event {
				TextInputEvent::Submit { .. } => composer.send(cx),
				_ => cx.notify(),
			}),
			_picker: cx.subscribe(&picker, |composer, _, EmotePicked(token), cx| {
				composer.insert(token, cx);
			}),
			input,
			reply_to: None,
			sending: None,
			error: None,
			picker,
			is_picker_open: false,
			on_open_login: None,
		}
	}

	pub fn set_on_open_login(&mut self, handler: Handler, cx: &mut Context<Self>) {
		self.on_open_login = Some(handler);
		cx.notify();
	}

	/// Takes in what the chat says now.
	pub fn refresh(&mut self, state: &LiveChatState, cx: &mut Context<Self>) {
		let room = Room::from(state);
		if self.room != room {
			self.room = room;
			cx.notify();
		}
		if let Some(parent) = &mut self.reply_to
			&& let Some(latest) = state.history.find(&parent.id)
			&& !Arc::ptr_eq(parent, latest)
		{
			*parent = Arc::clone(latest);
			cx.notify();
		}
	}

	/// Makes the next message an answer to `message`.
	pub fn reply_to(
		&mut self, message: Arc<ChatMessage>, window: &mut Window, cx: &mut Context<Self>,
	) {
		self.reply_to = Some(message);
		let focus = self.input.read(cx).focus_handle().clone();
		window.focus(&focus, cx);
		cx.notify();
	}

	fn send(&mut self, cx: &mut Context<Self>) {
		let text = self.input.read(cx).text().clone();
		if !self.can_send(&text) {
			return;
		}
		// Twitch doesn't say which words of the user are emotes, and they can be of any channel.
		self.picker.update(cx, EmotePicker::load);
		let reply_to = self.reply_to.clone();
		let sent = self.chat.send(&text, reply_to.clone());
		self.error = None;
		self.sending = Some(cx.spawn(async move |composer, cx| {
			let result = sent.await;
			let _ = composer.update(cx, |composer, cx| {
				composer.sending = None;
				composer.sent(&text, reply_to.as_ref(), result, cx);
			});
		}));
		cx.notify();
	}

	fn can_send(&self, text: &str) -> bool {
		self.room.status == ChatStatus::Connected
			&& self.sending.is_none()
			&& !text.trim().is_empty()
	}

	/// Clears what was sent, but not what the user has changed since.
	fn sent(
		&mut self, text: &SharedString, reply_to: Option<&Arc<ChatMessage>>,
		result: Result<(), SendError>, cx: &mut Context<Self>,
	) {
		match result {
			Ok(()) => {
				self.input.update(cx, |input, cx| {
					if input.text() == text {
						input.set_text("", cx);
					}
				});
				if self.reply_to.as_ref().map(|message| &message.id)
					== reply_to.map(|message| &message.id)
				{
					self.reply_to = None;
				}
				cx.emit(MessageSent);
			}
			Err(SendError::Refused { text, .. }) => self.error = Some(text.into()),
			Err(error) => self.error = Some(format!("Not sent: {error}.").into()),
		}
		cx.notify();
	}

	/// Puts `token` in the place of what is selected, apart from the words around it.
	fn insert(&mut self, token: &str, cx: &mut Context<Self>) {
		self.input.update(cx, |input, cx| {
			let text = input.text().clone();
			let selection = input.selection();
			let (before, after) = (&text[..selection.start], &text[selection.end..]);
			let is_apart = before.is_empty() || before.ends_with(char::is_whitespace);
			let gap = if is_apart { "" } else { " " };
			let start = format!("{before}{gap}{token} ");
			let cursor = start.len();
			input.set_text(format!("{start}{}", after.trim_start()), cx);
			input.set_selection(cursor..cursor, cx);
		});
		cx.notify();
	}

	fn shows_picker(&self, window: &Window) -> bool {
		self.is_picker_open && window.keyboard_inset() == px(0.)
	}

	fn toggle_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.is_picker_open = !self.shows_picker(window);
		if self.is_picker_open {
			// The picker takes the place of the keyboard.
			window.blur(cx);
			self.picker.update(cx, EmotePicker::load);
		}
		cx.notify();
	}

	fn login_prompt(
		&self, message: &'static str, action: &'static str, window: &Window, cx: &Context<Self>,
	) -> AnyElement {
		let scheme = color_scheme(window, cx);
		let button = self.on_open_login.clone().map(|open_login| {
			Button::filled("sign-in", action).on_click(move |_, window, cx| open_login(window, cx))
		});
		div()
			.flex()
			.items_center()
			.gap(spacing::MD)
			.mx(spacing::MD)
			.min_h(FIELD_HEIGHT)
			.py(spacing::SM)
			.pl(spacing::XL)
			.pr(spacing::SM)
			.rounded(radius::PILL)
			.bg(scheme.surface_container_high)
			.child(
				div()
					.flex_1()
					.min_w(px(0.))
					.type_style(typography::STATUS)
					.text_color(scheme.on_surface_variant)
					.child(message),
			)
			.children(button)
			.into_any_element()
	}

	fn reply_banner(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
		let message = self.reply_to.as_ref()?;
		let scheme = color_scheme(window, cx);
		let typography = &Theme::global(cx).typography;
		let title = format!("Replying to {}", sender_name(message));
		let text = match message.moderation {
			Some(_) => DELETED_PARENT,
			None => message.body.text(),
		};
		let close = IconButton::standard("cancel-reply", "Cancel the reply", CLOSE.svg());
		let icon = svg().data(include_bytes!("icons/reply.svg"));
		let banner = div()
			.id("reply")
			.test_tag("reply")
			.accessibility(|banner| banner.live_region(LiveRegion::Polite))
			.flex()
			.items_center()
			.gap(spacing::MD)
			.mx(spacing::MD)
			.pl(spacing::LG)
			.rounded(radius::LG)
			.bg(scheme.surface_container)
			.child(
				div()
					.flex_none()
					.accessibility(Accessibility::hidden)
					.child(icon.size(px(20.)).text_color(scheme.primary)),
			)
			.child(
				div()
					.flex_1()
					.min_w(px(0.))
					.child(
						div()
							.truncate()
							.type_style(typography.label_large)
							.child(title),
					)
					.child(
						div()
							.truncate()
							.type_style(typography.body_small)
							.text_color(scheme.on_surface_variant)
							.child(text.to_owned()),
					),
			)
			.child(close.on_click(cx.listener(|composer, _, _, cx| {
				composer.reply_to = None;
				cx.notify();
			})));
		Some(banner.into_any_element())
	}

	fn error_line(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
		let error = self.error.clone()?;
		let line = div()
			.id("send-error")
			.accessibility(|line| line.live_region(LiveRegion::Polite))
			.px(spacing::LG)
			.type_style(typography::STATUS)
			.text_color(color_scheme(window, cx).error)
			.child(error);
		Some(line.into_any_element())
	}

	fn input_row(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
		let scheme = color_scheme(window, cx);
		let text = self.input.read(cx).text();
		let mood = svg().data(include_bytes!("icons/mood.svg"));
		let label = if self.shows_picker(window) {
			"Hide the emotes"
		} else {
			"Show emotes"
		};
		let field = div()
			.flex()
			.flex_1()
			.min_w(px(0.))
			.items_center()
			.min_h(FIELD_HEIGHT)
			.pl(spacing::XL)
			.pr(spacing::XS)
			.rounded(radius::PILL)
			.bg(scheme.surface_container_high)
			.child(
				text_input(&self.input)
					.test_tag("composer")
					.hint(self.room.hint())
					.hint_color(scheme.on_surface_variant)
					.cursor_color(scheme.primary)
					.ime_action(ImeAction::Send)
					.disabled(self.room.status == ChatStatus::Unavailable)
					.flex_1()
					.min_w(px(0.))
					.type_style(Theme::global(cx).typography.body_large)
					.text_color(scheme.on_surface),
			)
			.child(IconButton::standard("emotes", label, mood).on_click(
				cx.listener(|composer, _, window, cx| composer.toggle_picker(window, cx)),
			));
		div()
			.flex()
			.items_center()
			.gap(spacing::XS)
			.pl(spacing::MD)
			.pr(spacing::XS)
			.child(field)
			.child(
				IconButton::filled("send", "Send", SEND.svg().auto_mirrored())
					.disabled(!self.can_send(text))
					.on_click(cx.listener(|composer, _, _, cx| composer.send(cx))),
			)
			.into_any_element()
	}
}

impl Render for Composer {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let shows_picker =
			self.room.account == AccountStatus::SignedIn && self.shows_picker(window);
		let composer = div()
			.flex()
			.flex_col()
			.gap(spacing::XS)
			.pt(spacing::SM)
			.when(!shows_picker, |composer| composer.pb(spacing::SM))
			.text_color(color_scheme(window, cx).on_surface);
		match self.room.account {
			AccountStatus::SignedOut => {
				composer.child(self.login_prompt("Sign in to chat.", "Sign in", window, cx))
			}
			AccountStatus::Refused => composer.child(self.login_prompt(
				"Your Twitch session has ended.",
				"Sign in again",
				window,
				cx,
			)),
			AccountStatus::SignedIn => {
				let picker = shows_picker.then(|| {
					let close = cx.listener(|composer: &mut Self, _: &_, _, cx| {
						composer.is_picker_open = false;
						cx.notify();
					});
					div()
						.id("emote-picker")
						.test_tag("emote-picker")
						.h(PICKER_HEIGHT)
						.on_back(close)
						.child(self.picker.clone())
				});
				composer
					.children(self.reply_banner(window, cx))
					.children(self.error_line(window, cx))
					.child(self.input_row(window, cx))
					.children(picker)
			}
		}
	}
}
