use std::mem;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::android::{
	Accessibility, AccessibleElement, BackHandlingElement, ImeAction, LiveRegion, Role, StyledExt,
	TextInputEvent, TextInputState, WindowExt, text_input,
};
use gpui::components::{Button, IconButton, Theme, TypeStyleExt};
use gpui::material_symbols::{CLOSE, MOOD, MORE_VERT, REPLY, SEND};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, Div, Entity, EventEmitter, FontWeight, HighlightStyle, Pixels, ReadGlobal,
	Rgba, SharedString, Subscription, Task, Window, div, px,
};
use jiff::Timestamp;

use super::super::ChatStatus;
use super::super::account::Channel;
use super::super::assets::ChatAssets;
use super::super::live::{AccountStatus, LiveChat, LiveChatState, RoomModes, SendError, Standing};
use super::super::message::{ChatMessage, Chatter, MessageBody};
use super::autocomplete::Autocomplete;
use super::emote_picker::{EmotePicked, EmotePicker};
use super::gate::ChatGate;
use super::handlers::{Handler, Handlers, TextHandler};
use super::message_row::{MessageLook, name_style};
use super::tokens::{TokenKind, tokens};
use crate::api::TwitchClient;
use crate::ui::{color_scheme, is_dark, radius, spacing, typography};

const PICKER_HEIGHT: Pixels = px(280.);
/// As tall as the room that the small buttons in and beside the field take for a touch.
pub(super) const FIELD_HEIGHT: Pixels = px(48.);

/// Where the user writes messages, or is asked to sign in.
pub struct Composer {
	chat: Rc<LiveChat>,
	room: Room,
	/// The signed-in user.
	viewer: Option<Chatter>,
	input: Entity<TextInputState>,
	/// Whether the keyboard was shown when the composer was last rendered.
	was_keyboard_shown: bool,
	assets: Entity<ChatAssets>,
	reply_to: Option<Arc<ChatMessage>>,
	sending: Option<Task<()>>,
	/// Why the last message wasn't sent.
	error: Option<SharedString>,
	picker: Entity<EmotePicker>,
	is_picker_open: bool,
	autocomplete: Entity<Autocomplete>,
	gate: Entity<ChatGate>,
	on_open_login: Option<Handler>,
	on_open_options: Option<Handler>,
	_input: Subscription,
	_picker: Subscription,
	_gate: Subscription,
}

/// Twitch received a message from the user.
pub struct MessageSent;

/// What decides whether and how the user can write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Room {
	pub status: ChatStatus,
	pub account: AccountStatus,
	pub modes: RoomModes,
	pub standing: Standing,
}

impl From<&LiveChatState> for Room {
	fn from(state: &LiveChatState) -> Self {
		Self {
			status: state.status,
			account: state.account,
			modes: state.modes,
			standing: state.standing,
		}
	}
}

impl Room {
	const fn hint(&self) -> &'static str {
		match self.status {
			ChatStatus::Connecting => "Connecting to chat…",
			ChatStatus::Reconnecting => "Reconnecting to chat…",
			ChatStatus::Unavailable => "Chat is not available",
			ChatStatus::Connected => "Send a message",
		}
	}
}

impl EventEmitter<MessageSent> for Composer {}

impl Composer {
	/// The composer of `chat`, where `viewer` writes, which `gate` keeps them from writing in as
	/// long as it does.
	pub fn new(
		chat: Rc<LiveChat>, viewer: Option<Chatter>, gate: Entity<ChatGate>, client: TwitchClient,
		channel: Channel, assets: Entity<ChatAssets>, cx: &mut Context<Self>,
	) -> Self {
		let room = Room::from(&*chat.state().borrow());
		let input = cx.new(TextInputState::new);
		let autocomplete = {
			let (input, assets) = (input.clone(), assets.clone());
			let login = channel.login;
			cx.new(|cx| Autocomplete::new(input, assets, client, login, cx))
		};
		let picker = {
			let assets = assets.clone();
			cx.new(|cx| EmotePicker::new(assets, cx))
		};
		Self {
			chat,
			room,
			viewer,
			_gate: cx.observe(&gate, |_, _, cx| cx.notify()),
			gate,
			_input: cx.subscribe(&input, |composer, _, event, cx| match event {
				TextInputEvent::Submit { .. } => composer.send(cx),
				_ => cx.notify(),
			}),
			_picker: cx.subscribe(&picker, |composer, _, EmotePicked(token), cx| {
				composer.insert(token, cx);
			}),
			input,
			was_keyboard_shown: false,
			assets,
			reply_to: None,
			sending: None,
			error: None,
			picker,
			is_picker_open: false,
			autocomplete,
			on_open_login: None,
			on_open_options: None,
		}
	}

	pub fn set_on_open_login(&mut self, handler: Handler, cx: &mut Context<Self>) {
		self.on_open_login = Some(handler);
		cx.notify();
	}

	pub fn set_on_open_options(&mut self, handler: Handler, cx: &mut Context<Self>) {
		self.on_open_options = Some(handler);
		cx.notify();
	}

	pub fn set_on_open_url(&self, handler: TextHandler, cx: &mut Context<Self>) {
		self.gate
			.update(cx, |gate, _| gate.set_on_open_url(handler));
	}

	/// Takes in what the chat says now.
	pub fn refresh(&mut self, state: &LiveChatState, cx: &mut Context<Self>) {
		let room = Room::from(state);
		if self.room != room {
			self.room = room;
			self.gate.update(cx, |gate, cx| gate.refresh(room, cx));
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
		if !self.opens_gate(cx) {
			let focus = self.input.read(cx).focus_handle().clone();
			window.focus(&focus, cx);
		}
		cx.notify();
	}

	/// Shows what keeps the user from writing, and returns whether something does.
	fn opens_gate(&self, cx: &mut Context<Self>) -> bool {
		let Some(gate) = self.gate.read(cx).blocks(Timestamp::now(), cx) else {
			return false;
		};
		self.gate
			.update(cx, |chat_gate, cx| chat_gate.open(gate, cx));
		true
	}

	fn send(&mut self, cx: &mut Context<Self>) {
		let text = self.input.read(cx).text().clone();
		if !self.can_send(&text) || self.opens_gate(cx) {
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
				self.assets.update(cx, |assets, cx| {
					assets.remember_used(text.split_whitespace(), cx);
				});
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

	/// Takes focus from the input once the user puts the keyboard away while writing there, as with
	/// back or a swipe, which closes the suggestions with it.
	fn follow_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let is_shown = window.keyboard_inset() > px(0.);
		let was_shown = mem::replace(&mut self.was_keyboard_shown, is_shown);
		let is_writing = self.input.read(cx).focus_handle().is_focused(window);
		if was_shown && !is_shown && is_writing {
			window.blur(cx);
		}
	}

	fn shows_picker(&self, window: &Window) -> bool {
		self.is_picker_open && window.keyboard_inset() == px(0.)
	}

	fn toggle_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let opens = !self.shows_picker(window);
		if opens && self.opens_gate(cx) {
			return;
		}
		self.is_picker_open = opens;
		if opens {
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
		let prompt = div()
			.flex()
			.flex_1()
			.min_w(px(0.))
			.items_center()
			.gap(spacing::MD)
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
			.children(button);
		action_row(prompt)
			.children(self.options_button())
			.into_any_element()
	}

	/// The button that opens the options of the chat, if anything does.
	fn options_button(&self) -> Option<IconButton> {
		let open_options = self.on_open_options.clone()?;
		let button = IconButton::standard("composer-action", "Chat options", MORE_VERT.svg())
			.on_click(move |_, window, cx| open_options(window, cx));
		Some(button)
	}

	fn reply_banner(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
		let message = self.reply_to.as_ref()?;
		let typography = &Theme::global(cx).typography;
		let assets = self.assets.read(cx);
		let handlers = Handlers::default();
		let look = MessageLook {
			preferences: assets.preferences(cx),
			assets,
			viewer: self.viewer.as_ref(),
			blocked: None,
			handlers: &handlers,
			quotes_parents: false,
			scheme: color_scheme(window, cx),
			is_dark: is_dark(window, cx),
			font_scale: window.font_scale(),
		};
		let scheme = &look.scheme;
		let summary = look.summary("replied", message, scheme.surface_container);
		let close = IconButton::standard("cancel-reply", "Cancel the reply", CLOSE.svg());
		let icon = REPLY.svg();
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
							.child("Replying to"),
					)
					.child(summary),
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
		let gate = self.gate.read(cx).blocks(Timestamp::now(), cx);
		let label = if self.shows_picker(window) {
			"Hide the emotes"
		} else {
			"Show emotes"
		};
		let field = div()
			.test_tag("composer-field")
			.flex()
			.flex_1()
			.min_w(px(0.))
			.items_center()
			.min_h(FIELD_HEIGHT)
			.pl(spacing::XL)
			.pr(spacing::XS)
			.rounded(radius::PILL)
			.bg(scheme.surface_container_high);
		let field = match gate {
			Some(_) => self.gated_field(field, window, cx),
			None => field.child(
				text_input(&self.input)
					.highlights(self.name_highlights(text, scheme.surface_container_high, cx))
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
			),
		};
		let field =
			field.child(IconButton::standard("emotes", label, MOOD.svg()).on_click(
				cx.listener(|composer, _, window, cx| composer.toggle_picker(window, cx)),
			));
		let action = if text.trim().is_empty() || gate.is_some() {
			self.options_button()
		} else {
			let send = IconButton::filled(
				"composer-action",
				"Send message",
				SEND.svg().auto_mirrored(),
			)
			.disabled(!self.can_send(text))
			.on_click(cx.listener(|composer, _, _, cx| composer.send(cx)));
			Some(send)
		};
		action_row(field).children(action).into_any_element()
	}

	/// The names of chatters in `text`, which the user writes on `background`, each in its style: in
	/// bold, and in the color or 7TV paint of a chatter whom the chat knows.
	fn name_highlights(
		&self, text: &str, background: Rgba, cx: &App,
	) -> Vec<(Range<usize>, HighlightStyle)> {
		let assets = self.assets.read(cx);
		let preferences = assets.preferences(cx);
		let body = MessageBody::new(text.to_owned(), Vec::new());
		let find_emote = |word: &str| assets.usable_emote(word, &preferences);
		let tokens = tokens(&body, find_emote, |name| assets.chatter(name));
		let known_style =
			|chatter: &Chatter, color| name_style(assets, &preferences, chatter, color, background);
		let highlights = tokens.into_iter().filter_map(|token| {
			let style = match token.kind {
				TokenKind::Mention {
					chatter: Some(known),
					..
				}
				| TokenKind::Name { chatter: known } => known_style(&known.chatter, known.color),
				TokenKind::Mention { chatter: None, .. } => HighlightStyle {
					font_weight: Some(FontWeight::BOLD),
					..HighlightStyle::default()
				},
				_ => return None,
			};
			Some((token.range, style))
		});
		highlights.collect()
	}

	/// The field in place of the input while something keeps the user from writing, which tells
	/// them why once they tap it.
	fn gated_field(&self, field: Div, window: &Window, cx: &Context<Self>) -> Div {
		let scheme = color_scheme(window, cx);
		let open = cx.listener(|composer: &mut Self, _: &_, _, cx| {
			composer.opens_gate(cx);
		});
		field.child(
			div()
				.id("gated-composer")
				.test_tag("composer")
				.flex()
				.flex_1()
				.min_w(px(0.))
				.self_stretch()
				.items_center()
				.accessibility(|field| field.role(Role::Button).label(self.room.hint()))
				.type_style(Theme::global(cx).typography.body_large)
				.text_color(scheme.on_surface_variant)
				.child(self.room.hint())
				.on_click(open),
		)
	}
}

/// A row of what takes most of its width, and the button at its end.
fn action_row(main: Div) -> Div {
	div()
		.flex()
		.items_center()
		.gap(spacing::XS)
		.pl(spacing::MD)
		.pr(spacing::XS)
		.child(main)
}

impl Render for Composer {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		self.follow_keyboard(window, cx);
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
				let is_gated = self.gate.read(cx).blocks(Timestamp::now(), cx).is_some();
				let suggestions = !shows_picker && !is_gated;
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
					.children(suggestions.then(|| self.autocomplete.clone()))
					.child(self.input_row(window, cx))
					.children(picker)
					.child(self.gate.clone())
			}
		}
	}
}
