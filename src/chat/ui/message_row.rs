use std::rc::Rc;

use gpui::android::{Accessibility, AccessibleElement, InlineImage, RippleElement, Role};
use gpui::components::{ColorScheme, TypeStyleExt};
use gpui::material_symbols::{AUTO_AWESOME, FORMAT_QUOTE, LOCK, STAR};
use gpui::prelude::*;
use gpui::{
	AnyElement, Div, ElementId, FontStyle, FontWeight, HighlightStyle, Pixels, Rgba, SharedUri,
	Size, Stateful, Svg, UnderlineStyle, div, img, px, size,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::super::assets::{BadgeImage, ChatAssets, ChatEmote, Provider, emote_url};
use super::super::message::{ChatMessage, Chatter, MessageBody, MessageKind, PrivateNotice, Reply};
use super::handlers::Handlers;
use super::name_color::name_color;
use super::notice_text::{
	DELETED_PARENT, display_name, moderation_event, moderation_label, private_notice, restriction,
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
		let is_highlighted = self.is_highlighted(message, &tokens);
		let background = if is_highlighted {
			let tint = self.scheme.primary_container.alpha(0.45);
			self.scheme.background.blend(tint)
		} else {
			self.scheme.background
		};
		div()
			.id(ElementId::Name(message.id.clone().into()))
			.flex()
			.flex_col()
			.w_full()
			.px(spacing::MD)
			.py(px(self.preferences.message_spacing / 2.))
			.text_size(px(self.font_size()))
			.line_height(px(self.font_size() * LINE_HEIGHT))
			.text_color(self.scheme.on_surface)
			.when(is_highlighted, |row| {
				row.bg(background)
					.border_l(px(3.))
					.border_color(self.scheme.primary)
			})
			.children(self.content(message, &tokens, background))
	}

	/// One line with the start of `body`, after `prefix`. Nothing in it can be tapped, so links look
	/// like the rest of the text.
	pub fn preview(
		&self, id: impl Into<ElementId>, prefix: &str, reply: Option<&Reply>, body: &MessageBody,
	) -> AnyElement {
		let mut text = RichText::default();
		text.push(prefix);
		self.push_preview(&mut text, body, None, reply, self.scheme.background);
		self.line(id, text)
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
	pub fn restriction(&self, message: &ChatMessage) -> Option<AnyElement> {
		let moderation = message.moderation.as_ref()?;
		let label = || self.label(&restriction(&sender_name(message), moderation.action));
		(!self.preferences.show_deleted_messages).then(label)
	}

	fn content(
		&self, message: &ChatMessage, tokens: &[Token<'_>], background: Rgba,
	) -> Vec<AnyElement> {
		let mut content = Vec::new();
		match &message.kind {
			MessageKind::Moderation(event) => {
				content.push(self.label(&moderation_event(event)));
				return content;
			}
			MessageKind::Private(notice) => {
				content.push(self.private_label());
				content.push(self.private_text(notice, background));
				return content;
			}
			MessageKind::Notice(notice) => {
				let text = user_notice(notice);
				if !text.is_empty() {
					let text = div().font_weight(FontWeight::MEDIUM).child(text);
					content.push(text.into_any_element());
				}
				if message.body.text().is_empty() {
					return content;
				}
			}
			MessageKind::Text | MessageKind::Action => {}
		}
		if let Some(restriction) = self.restriction(message) {
			return vec![restriction];
		}
		if let Some(moderation) = &message.moderation {
			content.push(self.label(&moderation_label(moderation)));
		}
		if message.is_first && self.preferences.highlight_first_messages {
			let sparkle = AUTO_AWESOME.svg();
			content.push(self.marked(sparkle, self.label("First message in this chat")));
		}
		if message.is_highlighted {
			content.push(self.marked(STAR.svg(), self.label("Highlighted message")));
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
		if self.preferences.show_timestamps {
			let time = clock_time(
				message.sent_at,
				TimeZone::system(),
				self.preferences.timestamp_format,
			);
			text.push_styled(&format!("{time} "), self.muted());
		}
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

	fn push_sender(&self, text: &mut RichText, message: &ChatMessage, background: Rgba) {
		let side = self.scaled(BADGE_HEIGHT * self.preferences.badge_scale);
		for badge in self.badges(message) {
			text.push_image(&badge.title, badge.image(side));
			text.push(" ");
		}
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
		let emote_height = self.emote_size().height;
		for (index, token) in tokens.iter().enumerate() {
			let before = &body[start..token.range.start];
			if let TokenKind::KnownEmote { emote } = token.kind
				&& emote.is_zero_width
				&& before.trim().is_empty()
				&& text.ends_with_image()
			{
				// The space before it is in its range: gpui-android draws an overlay over the
				// picture whose range ends where its own starts.
				let overlay = &body[start..token.range.end];
				text.push_image(overlay, emote.image(emote_height, self.is_dark));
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
					text.push_image(label, InlineImage::new(url, self.emote_size()));
				}
				TokenKind::Emote { .. } => text.push_styled(label, style.text.clone()),
				TokenKind::KnownEmote { emote } => {
					text.push_image(label, emote.image(emote_height, self.is_dark));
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
					if let Some((chatter, color)) = known {
						self.push_name(text, label, chatter, color, &style);
						continue;
					}
					let unknown = bold(style.text.clone());
					// Only names in Latin letters are logins as well.
					match name.is_ascii().then(|| name.to_ascii_lowercase()) {
						Some(login) => text.push_target(label, unknown, Target::User(login)),
						None => text.push_styled(label, unknown),
					}
				}
				TokenKind::Name { chatter } => {
					self.push_name(text, label, &chatter.chatter, chatter.color, &style);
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

	fn private_text(&self, notice: &PrivateNotice, background: Rgba) -> AnyElement {
		let mut text = RichText::default();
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

	/// `line` after `icon`, which says what it is about.
	pub fn marked(&self, icon: Svg, line: AnyElement) -> AnyElement {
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

	pub fn label(&self, text: &str) -> AnyElement {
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

	fn is_highlighted(&self, message: &ChatMessage, tokens: &[Token<'_>]) -> bool {
		let is_hidden = message.moderation.is_some() && !self.preferences.show_deleted_messages;
		!is_hidden
			&& (matches!(
				message.kind,
				MessageKind::Notice(_) | MessageKind::Private(_)
			) || message.is_highlighted
				|| self.preferences.highlight_first_messages && message.is_first
				|| self.preferences.highlight_mentions && self.is_to_viewer(message, tokens))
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
		let line = self.font_size() * self.font_scale * LINE_HEIGHT;
		px(self.preferences.message_spacing / 2. + line / 2.)
	}

	fn font_size(&self) -> f32 {
		self.preferences.font_size * self.preferences.message_scale
	}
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
