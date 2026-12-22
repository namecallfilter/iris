use std::rc::Rc;

use gpui::android::{Accessibility, AccessibleElement, InlineImage, RippleElement, Role};
use gpui::components::{ColorScheme, TypeStyleExt};
use gpui::material_symbols::{
	AUTO_AWESOME, CAMPAIGN, CROWN, DOMINO_MASK, FORMAT_QUOTE, LOCK, MODE_HEAT, REDEEM, STAR, Symbol,
};
use gpui::prelude::*;
use gpui::{
	AnyElement, Div, ElementId, FontStyle, FontWeight, HighlightStyle, InteractiveText, Pixels,
	Rgba, SharedUri, Size, Stateful, Svg, UnderlineStyle, div, img, px, rgb, size,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::super::assets::{AssetInfo, BadgeImage, ChatAssets, ChatEmote, Provider, emote_url};
use super::super::message::{
	Badge, ChatMessage, Chatter, MessageBody, MessageKind, NoticeKind, PrivateNotice, Reply,
};
use super::direction::{isolated, left_to_right_mark};
use super::handlers::Handlers;
use super::name_color::name_color;
use super::notice_text::{
	DELETED_PARENT, display_name, hidden_message, moderation_event, private_notice, restriction,
	sender_name, user_notice,
};
use super::rich_text::{RichText, Target};
use super::tokens::{Token, TokenKind, tokens};
use crate::moderation::BlockedUsersSet;
use crate::settings::{ChatPreferences, TimestampFormat};
use crate::ui::{radius, spacing, typography};

const LINE_HEIGHT: f32 = 1.4;
/// How tall an emote is in comparison to the text around it.
const EMOTE_HEIGHT: f32 = 1.7;
const BADGE_HEIGHT: f32 = 1.2;
const GIF_HEIGHT: f32 = 140.;
/// The width of the line along a row that stands out.
const HIGHLIGHT_BORDER: Pixels = px(3.);
/// The room above and below what a row that stands out says.
const HIGHLIGHT_PADDING: Pixels = px(6.);
/// The green that Twitch marks its moderators with.
const MODERATOR_GREEN: u32 = 0x00_ad03;
/// How faint a message is that should no longer be read.
const MODERATED_OPACITY: f32 = 0.5;
/// Twitch's moderator sword, which Material Symbols doesn't have.
pub(super) const MODERATOR_SWORD: Symbol = Symbol::new(
	"moderator_sword",
	[0, 0, 24, 24],
	"M15.504 2H22v6.496L10.35 17.35 12 19l-1.5 1.5-2.785-2.785L3.5 22 2 20.5l4.285-4.215L3.5 \
	 13.5 5 12l1.65 1.65L15.504 2Z",
	None,
);

/// What the look of messages depends on, apart from the messages.
pub struct MessageLook<'a> {
	pub preferences: ChatPreferences,
	pub assets: &'a ChatAssets,
	/// The signed-in user.
	pub viewer: Option<&'a Chatter>,
	/// Whose messages are not quoted.
	pub blocked: Option<&'a BlockedUsersSet>,
	pub handlers: &'a Handlers,
	/// Whether a reply quotes the message that it answers.
	pub quotes_parents: bool,
	pub scheme: Rc<ColorScheme>,
	pub is_dark: bool,
	/// The system's, which pictures don't follow on their own.
	pub font_scale: f32,
}

/// How the text of a message is written.
struct BodyStyle {
	text: HighlightStyle,
	gifs: GifPlace,
	names: Names,
}

/// How the names of chatters in a text are written.
#[derive(Clone, Copy)]
enum Names {
	/// In the colors or 7TV paints of the chatters, legible on this background.
	Colored(Rgba),
	/// In bold, and otherwise as the rest of the text.
	Plain,
}

/// How a row stands out from the others.
#[derive(Clone, Copy)]
struct Highlight {
	border: Rgba,
	background: Rgba,
}

/// Where the GIFs of a text are drawn.
#[derive(Clone, Copy)]
enum GifPlace {
	/// In the text, at this size.
	Inline(Size<Pixels>),
	/// Under the text, where the row draws them.
	Below,
}

impl MessageLook<'_> {
	/// The row of `message` in the chat.
	pub fn row(&self, message: &ChatMessage) -> Stateful<Div> {
		let tokens = self.tokens(message);
		let highlight = self.highlight(message, &tokens);
		let background = highlight.map_or(self.scheme.background, |highlight| highlight.background);
		let spacing = px(self.preferences.message_spacing / 2.);
		self.column()
			.id(ElementId::Name(message.id.clone().into()))
			.px(spacing::MD)
			.map(|row| match highlight {
				// The line takes the room of the padding, so the text stays where it is in a row
				// that doesn't stand out.
				Some(highlight) => row
					.my(spacing)
					.py(HIGHLIGHT_PADDING)
					.pl(spacing::MD - HIGHLIGHT_BORDER)
					.bg(highlight.background)
					.border_l(HIGHLIGHT_BORDER)
					.border_color(highlight.border),
				None => row.py(spacing),
			})
			.children(self.content(message, &tokens, background))
	}

	/// What the row of `message` says, with nothing around it, on `background`.
	pub fn whole(&self, message: &ChatMessage, background: Rgba) -> Div {
		let tokens = self.tokens(message);
		self.column()
			.children(self.content(message, &tokens, background))
	}

	/// The name of the sender of `message` and the start of what they wrote, on up to two lines on
	/// `background`. Nothing in it can be tapped, so links look like the rest of the text.
	pub fn opening(&self, message: &ChatMessage, background: Rgba) -> AnyElement {
		if let Some(restriction) = self.restriction(message) {
			return restriction;
		}
		let mut text = RichText::default();
		self.push_name_of_sender(&mut text, message, background);
		let sender = message.sender.as_ref().map(|sender| &sender.chatter);
		let reply = message.reply.as_ref();
		self.push_preview(&mut text, &message.body, sender, reply, background);
		self.column()
			.line_clamp(2)
			.text_ellipsis()
			.child(text.into_element("opening", &Handlers::default()))
			.into_any_element()
	}

	/// The name of `chatter`, who pinned a message, after the badge that lets them: that of the
	/// broadcaster or of a moderator.
	pub fn pinner(&self, chatter: &Chatter) -> InteractiveText {
		let broadcaster = self.assets.broadcaster();
		let is_broadcaster = broadcaster.is_some_and(|known| known.chatter.id == chatter.id);
		let set_id = if is_broadcaster {
			"broadcaster"
		} else {
			"moderator"
		};
		let badge = self.assets.badge(&Badge {
			set_id: set_id.to_owned(),
			version: "1".to_owned(),
		});
		let badge = badge.filter(|_| Provider::Twitch.shows_badges(&self.preferences));
		let mut text = RichText::default();
		if let Some(badge) = badge {
			let side = typography::STATUS.size * self.font_scale * BADGE_HEIGHT;
			text.push_image(&badge.title, badge.image(side));
			text.push(" ");
		}
		text.push(&display_name(chatter));
		text.into_element("pinner", &Handlers::default())
	}

	/// One line with the badges and the name of the sender of `message`, and the start of what they
	/// wrote, on `background`. Nothing in it can be tapped.
	pub fn summary(
		&self, id: impl Into<ElementId>, message: &ChatMessage, background: Rgba,
	) -> AnyElement {
		let mut text = RichText::default();
		self.push_sender(&mut text, message, background);
		if message.moderation.is_some() {
			text.push_styled(DELETED_PARENT, self.muted());
		} else {
			let sender = message.sender.as_ref().map(|sender| &sender.chatter);
			let reply = message.reply.as_ref();
			self.push_preview(&mut text, &message.body, sender, reply, background);
		}
		self.line(id, text)
	}

	/// The quote of the message that `reply` answers, which says whose it is, on `background`.
	fn parent_quote(&self, reply: &Reply, background: Rgba) -> AnyElement {
		let mut text = RichText::default();
		text.push("Replying to");
		let parent = reply.parent_sender.as_ref();
		if let Some(parent) = parent {
			text.push(" ");
			let color = self.color_of(parent);
			let style = self.name_style(parent, color, Names::Colored(background));
			text.push_styled(&display_name(parent), style);
		}
		text.push(": ");
		self.push_preview(&mut text, &reply.parent_body, parent, None, background);
		self.line("parent", text)
	}

	/// Adds `body`, which `sender` wrote in answer to `reply`, as a preview on `background` has it:
	/// with its emotes and GIFs in the text, and links that look like the rest of it.
	fn push_preview(
		&self, text: &mut RichText, body: &MessageBody, sender: Option<&Chatter>,
		reply: Option<&Reply>, background: Rgba,
	) {
		let mut tokens = self.tokens_of(body, sender);
		tokens.retain(|token| !matches!(token.kind, TokenKind::Link { .. }));
		let style = BodyStyle {
			text: HighlightStyle::default(),
			gifs: GifPlace::Inline(self.emote_size()),
			names: Names::Colored(background),
		};
		self.push_body(text, body, &tokens, reply, style);
	}

	/// `text` on a line of a preview, which nothing on can be tapped.
	fn line(&self, id: impl Into<ElementId>, text: RichText) -> AnyElement {
		div()
			.w_full()
			.truncate()
			.text_size(px(self.font_size() - 2.))
			.line_height(px(self.font_size() * LINE_HEIGHT))
			.text_color(self.scheme.on_surface_variant)
			.child(text.into_element(id, &Handlers::default()))
			.into_any_element()
	}

	/// What takes the place of `message` if the user should not read it.
	fn restriction(&self, message: &ChatMessage) -> Option<AnyElement> {
		let moderation = message.moderation.as_ref()?;
		let line = || self.footer(&hidden_message(&sender_name(message), moderation.action));
		(!self.preferences.show_deleted_messages).then(line)
	}

	/// A column of texts that are written as those of the messages.
	fn column(&self) -> Div {
		div()
			.flex()
			.flex_col()
			.w_full()
			.text_size(px(self.font_size()))
			.line_height(px(self.font_size() * LINE_HEIGHT))
			.text_color(self.scheme.on_surface)
	}

	/// What the row of `message` says. One that should no longer be read is faint, over what keeps
	/// its sender from chatting if the user wants to know.
	fn content(
		&self, message: &ChatMessage, tokens: &[Token<'_>], background: Rgba,
	) -> Vec<AnyElement> {
		if let Some(restriction) = self.restriction(message) {
			return vec![restriction];
		}
		let content = self.parts(message, tokens, background);
		let Some(moderation) = &message.moderation else {
			return content;
		};
		let faint = div()
			.flex()
			.flex_col()
			.opacity(MODERATED_OPACITY)
			.children(content);
		let restriction = (self.preferences.show_moderation_notices)
			.then(|| restriction(&sender_name(message), moderation.action))
			.flatten();
		let footer = restriction.map(|text| self.footer(&text));
		[faint.into_any_element()]
			.into_iter()
			.chain(footer)
			.collect()
	}

	fn parts(
		&self, message: &ChatMessage, tokens: &[Token<'_>], background: Rgba,
	) -> Vec<AnyElement> {
		let mut content = Vec::new();
		match &message.kind {
			MessageKind::Moderation(event) => {
				content.push(self.notice(None, &moderation_event(event), message));
				return content;
			}
			MessageKind::Private(PrivateNotice::System { text }) => {
				content.push(self.notice(None, text, message));
				return content;
			}
			MessageKind::Private(notice) => {
				content.push(self.private_label());
				content.push(self.private_text(message, notice, background));
				return content;
			}
			MessageKind::Notice(notice) => {
				let text = user_notice(notice);
				if !text.is_empty() {
					content.push(self.notice(notice_icon(&notice.kind), &text, message));
				}
				if message.body.text().is_empty() {
					return content;
				}
			}
			MessageKind::Text | MessageKind::Action => {}
		}
		if message.is_first && self.preferences.highlight_first_messages {
			let sparkle = Some(AUTO_AWESOME.svg());
			content.push(self.notice(sparkle, "First-time chatter", message));
		}
		if message.is_highlighted {
			content.push(self.notice(None, "Highlighted message", message));
		}
		if self.quotes_parents
			&& let Some(reply) = &message.reply
		{
			let parent = reply.parent_sender.as_ref().map(display_name);
			let prefix = parent.map_or_else(
				|| "Replying to: ".to_owned(),
				|parent| format!("Replying to {parent}: "),
			);
			let is_blocked = (self.blocked).is_some_and(|blocked| blocked.hides_parent(reply));
			let is_hidden = reply.is_parent_moderated && !self.preferences.show_deleted_messages;
			let parent = if is_blocked {
				self.label("Replying to a blocked user")
			} else if is_hidden {
				self.label(&format!("{prefix}{DELETED_PARENT}"))
			} else {
				self.parent_quote(reply, background)
			};
			let quote = self.marked(FORMAT_QUOTE.svg_filled(), parent);
			content.push(self.thread_link(&message.id, quote));
		}
		let text = self.message_text(message, tokens, background);
		content.push(text.into_element("text", self.handlers).into_any_element());
		for token in tokens {
			if let TokenKind::Gif { url } = token.kind {
				content.push(gif(&message.body.text()[token.range.clone()], url));
			}
		}
		content
	}

	fn message_text(
		&self, message: &ChatMessage, tokens: &[Token<'_>], background: Rgba,
	) -> RichText {
		let mut text = RichText::default();
		self.push_time(&mut text, message);
		self.push_sender(&mut text, message, background);
		let mut style = HighlightStyle::default();
		let mut names = Names::Colored(background);
		if message.moderation.is_some() {
			style = self.muted();
			names = Names::Plain;
		} else if message.kind == MessageKind::Action {
			style.color = Some(self.name_color(message, background).into());
		}
		if message.kind == MessageKind::Action {
			style.font_style = Some(FontStyle::Italic);
		}
		let style = BodyStyle {
			text: style,
			gifs: GifPlace::Below,
			names,
		};
		self.push_body(
			&mut text,
			&message.body,
			tokens,
			message.reply.as_ref(),
			style,
		);
		text
	}

	/// Adds when `message` was sent, if the user wants to see it.
	fn push_time(&self, text: &mut RichText, message: &ChatMessage) {
		if self.preferences.show_timestamps {
			text.push_styled(&format!("{} ", self.time(message)), self.muted());
		}
	}

	fn time(&self, message: &ChatMessage) -> String {
		let format = self.preferences.timestamp_format;
		clock_time(message.sent_at, TimeZone::system(), format)
	}

	fn push_sender(&self, text: &mut RichText, message: &ChatMessage, background: Rgba) {
		let side = self.scaled(BADGE_HEIGHT * self.preferences.badge_scale);
		for badge in self.badges(message) {
			let target = Target::Asset(AssetInfo::badge(badge));
			text.push_image_target(&badge.title, badge.image(side), target);
			text.push(" ");
		}
		self.push_name_of_sender(text, message, background);
	}

	/// Adds the name of the sender of `message`, and what parts it from what they wrote.
	fn push_name_of_sender(&self, text: &mut RichText, message: &ChatMessage, background: Rgba) {
		let style = match &message.sender {
			Some(sender) if message.moderation.is_none() => {
				self.name_style(&sender.chatter, sender.color, Names::Colored(background))
			}
			_ => bold(self.muted()),
		};
		let name = sender_name(message);
		match &message.sender {
			Some(sender) => {
				let target = Target::User(sender.chatter.login.clone());
				text.push_target(&name, style, target);
			}
			None => text.push_styled(&name, style),
		}
		let separator = match message.kind {
			MessageKind::Action => " ",
			_ => ": ",
		};
		text.push(separator);
	}

	/// Adds `body`, of which `tokens` are, without the name that an answer to `reply` starts with.
	fn push_body(
		&self, text: &mut RichText, body: &MessageBody, tokens: &[Token<'_>],
		reply: Option<&Reply>, style: BodyStyle,
	) {
		let parent = reply.and_then(|reply| reply.parent_sender.as_ref());
		let mut tokens = tokens;
		let mut start = 0;
		if let Some(parent) = parent
			&& let [
				Token {
					range,
					kind: TokenKind::Mention { name, .. },
				},
				rest @ ..,
			] = tokens
			&& range.start == 0
			&& parent.is_named(name)
		{
			tokens = rest;
			start = range.end;
		}
		let body = body.text();
		for (index, token) in tokens.iter().enumerate() {
			let before = &body[start..token.range.start];
			if let TokenKind::KnownEmote { emote } = token.kind
				&& emote.is_zero_width
				&& before.trim().is_empty()
				&& text.ends_with_image()
			{
				// The space before it is in its range: gpui-android draws an overlay over the
				// picture whose range ends where its own starts.
				let (image, target) = self.emote(emote);
				text.push_overlay_target(&body[start..token.range.end], image, target);
				start = token.range.end;
				continue;
			}
			text.push_styled(
				if index == 0 {
					before.trim_start()
				} else {
					before
				},
				style.text.clone(),
			);
			start = token.range.end;
			let label = &body[token.range.clone()];
			match &token.kind {
				TokenKind::Emote { id } if self.shows_emotes() => {
					let url = SharedUri::from(emote_url(id, self.is_dark));
					let image = InlineImage::new(url, self.emote_size());
					let target = Target::Asset(AssetInfo::twitch_emote(label, id, self.is_dark));
					text.push_image_target(label, image, target);
				}
				TokenKind::Emote { .. } => text.push_styled(label, style.text.clone()),
				TokenKind::KnownEmote { emote } => {
					let (image, target) = self.emote(emote);
					text.push_image_target(label, image, target);
				}
				TokenKind::Gif { url } => match style.gifs {
					GifPlace::Inline(size) => {
						let url = SharedUri::from((*url).to_owned());
						text.push_image(label, InlineImage::new(url, size));
					}
					GifPlace::Below => {}
				},
				TokenKind::Mention { name, chatter } => {
					let parent = parent.filter(|parent| parent.is_named(name));
					let known = chatter
						.map(|known| (&known.chatter, known.color))
						.or_else(|| parent.map(|parent| (parent, self.color_of(parent))));
					self.push_mention(text, name, known, &style);
				}
				TokenKind::Name { chatter } => {
					self.push_name(
						text,
						&isolated(label),
						&chatter.chatter,
						chatter.color,
						&style,
					);
				}
				TokenKind::Link { url } => {
					let link = HighlightStyle {
						color: style.text.color.or(Some(self.scheme.primary.into())),
						underline: Some(UnderlineStyle {
							thickness: px(1.),
							..UnderlineStyle::default()
						}),
						..style.text.clone()
					};
					text.push_target(label, link, Target::Url(url.clone()));
				}
			}
		}
		let rest = &body[start..];
		text.push_styled(
			if tokens.is_empty() {
				rest.trim_start()
			} else {
				rest
			},
			style.text,
		);
	}

	/// `quote`, which leads to the thread of the reply `id` once it is tapped, if anything shows
	/// threads.
	fn thread_link(&self, id: &str, quote: AnyElement) -> AnyElement {
		let Some(open_thread) = self.handlers.open_thread.clone() else {
			return quote;
		};
		let id = id.to_owned();
		div()
			.id("thread")
			.rounded(radius::XS)
			.accessibility(|link| link.role(Role::Button).click_label("Show the replies"))
			.ripple(self.scheme.on_surface.alpha(0.1))
			.on_click(move |_, window, cx| {
				cx.stop_propagation();
				open_thread(&id, window, cx);
			})
			.child(quote)
			.into_any_element()
	}

	fn private_text(
		&self, message: &ChatMessage, notice: &PrivateNotice, background: Rgba,
	) -> AnyElement {
		let mut text = RichText::default();
		self.push_time(&mut text, message);
		let body = MessageBody::new(private_notice(notice), Vec::new());
		let style = BodyStyle {
			text: HighlightStyle::default(),
			gifs: GifPlace::Below,
			names: Names::Colored(background),
		};
		let tokens = tokens(&body, |_| None, |name| self.assets.chatter(name));
		self.push_body(&mut text, &body, &tokens, None, style);
		if let PrivateNotice::Callout {
			link: Some(link), ..
		} = notice
		{
			text.push(" ");
			let style = HighlightStyle {
				color: Some(self.scheme.primary.into()),
				font_weight: Some(FontWeight::MEDIUM),
				..HighlightStyle::default()
			};
			text.push_target(&link.label, style, Target::Url(link.url.clone()));
		}
		text.into_element("text", self.handlers).into_any_element()
	}

	fn private_label(&self) -> AnyElement {
		self.marked(LOCK.svg(), self.label("Only visible to you"))
	}

	/// The line of a notice, which says `text` after `icon` if it has one, and after the time of
	/// `message` if the user wants to see it and the notice says nothing else.
	fn notice(&self, icon: Option<Svg>, text: &str, message: &ChatMessage) -> AnyElement {
		let is_system = matches!(
			message.kind,
			MessageKind::Private(PrivateNotice::System { .. })
		);
		let color = if is_system {
			self.scheme.on_surface_variant
		} else {
			self.scheme.on_surface
		};
		let time = (self.preferences.show_timestamps && message.body.text().is_empty())
			.then(|| self.time(message));
		let text = time.map_or_else(|| text.to_owned(), |time| format!("{time} {text}"));
		let line = self.small(&text).text_color(color).into_any_element();
		let Some(icon) = icon else {
			return line;
		};
		let icon = icon
			.size(px(self.font_size()))
			.text_color(self.scheme.on_surface);
		beside(icon.into_any_element(), line)
	}

	/// What keeps the sender of a message from chatting, under it.
	fn footer(&self, text: &str) -> AnyElement {
		self.small(text)
			.pt(px(2.))
			.text_color(self.scheme.on_surface_variant)
			.into_any_element()
	}

	/// `text` a little smaller than that of the messages, and from left to right as they are.
	fn small(&self, text: &str) -> Div {
		let size = self.font_size() - 2.;
		div()
			.text_size(px(size))
			.line_height(px(size * LINE_HEIGHT))
			.child(format!("{}{text}", left_to_right_mark(text)))
	}

	/// `line` after `icon`, which says what it is about.
	fn marked(&self, icon: Svg, line: AnyElement) -> AnyElement {
		let icon = icon
			.size(px(self.font_size() - 2.))
			.text_color(self.scheme.on_surface_variant);
		div()
			.flex()
			.items_center()
			.gap(spacing::XS)
			.child(
				div()
					.flex_none()
					.accessibility(Accessibility::hidden)
					.child(icon),
			)
			.child(div().flex_1().min_w_0().child(line))
			.into_any_element()
	}

	fn label(&self, text: &str) -> AnyElement {
		div()
			.type_style(typography::TILE_LABEL)
			.font_weight(FontWeight::MEDIUM)
			.text_color(self.scheme.on_surface_variant)
			.child(text.to_owned())
			.into_any_element()
	}

	fn tokens<'a>(&'a self, message: &'a ChatMessage) -> Vec<Token<'a>> {
		let sender = message.sender.as_ref().map(|sender| &sender.chatter);
		self.tokens_of(&message.body, sender)
	}

	/// The tokens of `body`, which `sender` wrote.
	fn tokens_of<'a>(&'a self, body: &'a MessageBody, sender: Option<&Chatter>) -> Vec<Token<'a>> {
		// Twitch doesn't say which words are emotes in what the user sends from here.
		let is_bare = body.media().is_empty() && self.is_viewer(sender);
		let has_twitch_emotes = is_bare && self.shows_emotes();
		let find_emote = |word: &str| -> Option<&'a ChatEmote> {
			let twitch = || {
				has_twitch_emotes
					.then(|| self.assets.twitch_emote(word))
					.flatten()
			};
			let preferences = &self.preferences;
			self.assets
				.third_party_emote(word, preferences)
				.or_else(twitch)
		};
		tokens(body, find_emote, |name| self.assets.chatter(name))
	}

	/// The badges of the sender of `message` that are drawn: Twitch's, then those of the other
	/// providers.
	fn badges<'a>(&'a self, message: &'a ChatMessage) -> impl Iterator<Item = &'a BadgeImage> {
		let sender = message.sender.as_ref();
		let shows_twitch = Provider::Twitch.shows_badges(&self.preferences);
		let twitch = sender
			.filter(|_| shows_twitch)
			.into_iter()
			.flat_map(|sender| {
				sender
					.badges
					.iter()
					.filter_map(|badge| self.assets.badge(badge))
			});
		let others = sender.into_iter().flat_map(|sender| {
			self.assets
				.third_party_badges(&sender.chatter, &self.preferences)
		});
		twitch.chain(others)
	}

	fn is_own(&self, message: &ChatMessage) -> bool {
		self.is_viewer(message.sender.as_ref().map(|sender| &sender.chatter))
	}

	fn is_viewer(&self, chatter: Option<&Chatter>) -> bool {
		let viewer = self.viewer;
		chatter.is_some_and(|chatter| viewer.is_some_and(|viewer| viewer.id == chatter.id))
	}

	/// How the row of `message` stands out, if it does: in Twitch's green for a moderator's
	/// anniversary, and otherwise in the primary color.
	fn highlight(&self, message: &ChatMessage, tokens: &[Token<'_>]) -> Option<Highlight> {
		let is_hidden = message.moderation.is_some() && !self.preferences.show_deleted_messages;
		let stands_out = match &message.kind {
			MessageKind::Notice(_) | MessageKind::Moderation(_) => true,
			MessageKind::Private(notice) => !matches!(notice, PrivateNotice::System { .. }),
			MessageKind::Text | MessageKind::Action => {
				message.is_highlighted
					|| self.preferences.highlight_first_messages && message.is_first
					|| self.preferences.highlight_mentions && self.is_to_viewer(message, tokens)
			}
		};
		if is_hidden || !stands_out {
			return None;
		}
		let is_anniversary = matches!(
			&message.kind,
			MessageKind::Notice(notice) if matches!(notice.kind, NoticeKind::ModeratorAnniversary { .. })
		);
		let (border, tint) = if is_anniversary {
			let green = rgb(MODERATOR_GREEN);
			(green, green.alpha(0.1))
		} else {
			let tint = self.scheme.primary_container.alpha(0.45);
			(self.scheme.primary, tint)
		};
		Some(Highlight {
			border,
			background: self.scheme.background.blend(tint),
		})
	}

	/// Whether `message` mentions the user or answers them.
	fn is_to_viewer(&self, message: &ChatMessage, tokens: &[Token<'_>]) -> bool {
		let Some(viewer) = self.viewer.filter(|_| !self.is_own(message)) else {
			return false;
		};
		let parent = message
			.reply
			.as_ref()
			.and_then(|reply| reply.parent_sender.as_ref());
		parent.is_some_and(|parent| parent.id == viewer.id)
			|| tokens.iter().any(
				|token| matches!(token.kind, TokenKind::Mention { name, .. } if viewer.is_named(name)),
			)
	}

	/// Adds the mention of `name`, whose chatter and the color of theirs are `known` if the chat
	/// knows them, as `style` writes names.
	fn push_mention(
		&self, text: &mut RichText, name: &str, known: Option<(&Chatter, Option<u32>)>,
		style: &BodyStyle,
	) {
		let label = format!("@{}", isolated(name));
		if let Some((chatter, color)) = known {
			self.push_name(text, &label, chatter, color, style);
			return;
		}
		let unknown = bold(style.text.clone());
		// Only names in Latin letters are logins as well.
		match name.is_ascii().then(|| name.to_ascii_lowercase()) {
			Some(login) => text.push_target(&label, unknown, Target::User(login)),
			None => text.push_styled(&label, unknown),
		}
	}

	/// Adds `label`, which leads to `chatter`, whose own color is `color`, as `style` writes their
	/// names.
	fn push_name(
		&self, text: &mut RichText, label: &str, chatter: &Chatter, color: Option<u32>,
		style: &BodyStyle,
	) {
		let name = HighlightStyle {
			font_style: style.text.font_style,
			..self.name_style(chatter, color, style.names)
		};
		text.push_target(label, name, Target::User(chatter.login.clone()));
	}

	/// The style of the name of `chatter`, whose own color is `color`, written as `names` say.
	fn name_style(&self, chatter: &Chatter, color: Option<u32>, names: Names) -> HighlightStyle {
		match names {
			Names::Colored(background) => {
				name_style(self.assets, &self.preferences, chatter, color, background)
			}
			Names::Plain => bold(self.muted()),
		}
	}

	/// The color that `chatter` chose for their name, if the chat knows.
	fn color_of(&self, chatter: &Chatter) -> Option<u32> {
		let known = self.assets.chatter(&chatter.login);
		let known = known.filter(|known| known.chatter.id == chatter.id);
		known.and_then(|known| known.color)
	}

	fn name_color(&self, message: &ChatMessage, background: Rgba) -> Rgba {
		match &message.sender {
			Some(sender) if message.moderation.is_none() => {
				name_color(sender.color, &sender.chatter.login, background)
			}
			_ => self.scheme.on_surface_variant,
		}
	}

	fn muted(&self) -> HighlightStyle {
		HighlightStyle {
			color: Some(self.scheme.on_surface_variant.into()),
			..HighlightStyle::default()
		}
	}

	const fn shows_emotes(&self) -> bool {
		Provider::Twitch.shows_emotes(&self.preferences)
	}

	/// The picture of `emote` in a message, and what tapping it does.
	fn emote(&self, emote: &ChatEmote) -> (InlineImage, Target) {
		let image = emote.image(self.emote_size().height, self.is_dark);
		(image, Target::Asset(AssetInfo::emote(emote, self.is_dark)))
	}

	fn emote_size(&self) -> Size<Pixels> {
		let side = self.scaled(EMOTE_HEIGHT * self.preferences.emote_scale);
		size(side, side)
	}

	/// The length of a picture that is `factor` times as tall as the text.
	fn scaled(&self, factor: f32) -> Pixels {
		px(self.font_size() * self.font_scale * factor)
	}

	/// How far the middle of the first line of a row is from its top.
	pub fn first_line_middle(&self) -> Pixels {
		px(self.preferences.message_spacing / 2.) + self.line_height() / 2.
	}

	/// How tall a line of a message is.
	pub fn line_height(&self) -> Pixels {
		self.scaled(LINE_HEIGHT)
	}

	fn font_size(&self) -> f32 {
		self.preferences.font_size * self.preferences.message_scale
	}
}

/// `line` after `icon`, at the top of the line.
fn beside(icon: AnyElement, line: AnyElement) -> AnyElement {
	div()
		.flex()
		.items_start()
		.gap(spacing::XS)
		.child(
			div()
				.flex_none()
				.accessibility(Accessibility::hidden)
				.child(icon),
		)
		.child(div().flex_1().min_w_0().child(line))
		.into_any_element()
}

/// What marks a notice of `kind`, as Flow marks it.
fn notice_icon(kind: &NoticeKind) -> Option<Svg> {
	Some(match kind {
		NoticeKind::Subscription { is_prime: true, .. } => CROWN.svg(),
		NoticeKind::Subscription { .. } | NoticeKind::Other(_) => STAR.svg_filled(),
		NoticeKind::Gift { is_anonymous: true } => DOMINO_MASK.svg(),
		NoticeKind::Gift { .. } => REDEEM.svg_filled(),
		NoticeKind::WatchStreak => MODE_HEAT.svg(),
		NoticeKind::ModeratorAnniversary { .. } => MODERATOR_SWORD.svg(),
		NoticeKind::Announcement => CAMPAIGN.svg_filled(),
		NoticeKind::Raid { .. } => return None,
	})
}

/// The GIF at `url`, which a screen reader reads as `label`, under the text of its message.
fn gif(label: &str, url: &str) -> AnyElement {
	let label = label.to_owned();
	div()
		.self_start()
		.max_w_full()
		.mt(spacing::XS)
		.rounded(radius::SM)
		.overflow_hidden()
		.accessibility(|gif| gif.role(Role::Image).label(label))
		.child(img(url.to_owned()).h(px(GIF_HEIGHT)).max_w_full())
		.into_any_element()
}

fn clock_time(at: Timestamp, time_zone: TimeZone, format: TimestampFormat) -> String {
	let format = match format {
		TimestampFormat::TwentyFourHour => "%H:%M",
		TimestampFormat::TwelveHour => "%-I:%M %p",
	};
	at.to_zoned_datetime(time_zone).strftime(format).to_string()
}

/// The name of `chatter`, whose own color is `color`: bold, in that color made legible on
/// `background`, or filled with the 7TV paint that they wear if `preferences` show paints.
pub fn name_style(
	assets: &ChatAssets, preferences: &ChatPreferences, chatter: &Chatter, color: Option<u32>,
	background: Rgba,
) -> HighlightStyle {
	let style = plain_name_style(&chatter.login, color, background);
	match assets.paint(chatter, preferences) {
		Some(paint) => paint.style(style, preferences.animated_paints),
		None => style,
	}
}

/// The name of `login`, whose own color is `color`: bold, in that color made legible on
/// `background`.
pub fn plain_name_style(login: &str, color: Option<u32>, background: Rgba) -> HighlightStyle {
	HighlightStyle {
		color: Some(name_color(color, login, background).into()),
		..bold(HighlightStyle::default())
	}
}

fn bold(style: HighlightStyle) -> HighlightStyle {
	HighlightStyle {
		font_weight: Some(FontWeight::BOLD),
		..style
	}
}

#[cfg(test)]
mod tests {
	use jiff::tz;

	use super::*;

	#[test]
	fn the_time_is_told_in_the_user_s_time_zone_and_format() {
		let at: Timestamp = "2026-01-01T18:05:00Z".parse().unwrap();
		let time_zone = || TimeZone::fixed(tz::offset(-5));
		for (format, text) in [
			(TimestampFormat::TwentyFourHour, "13:05"),
			(TimestampFormat::TwelveHour, "1:05 PM"),
		] {
			assert_eq!(clock_time(at, time_zone(), format), text);
		}
	}
}
