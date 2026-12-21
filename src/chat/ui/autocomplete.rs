//! Suggestions for the word that the user is writing: a chatter to mention, or an emote.

use std::collections::HashSet;
use std::ops::Range;

use gpui::android::{
	Accessibility, AccessibleElement, RippleElement, Role, TextInputEvent, TextInputState,
};
use gpui::components::{ColorScheme, Theme, TypeStyleExt};
use gpui::prelude::*;
use gpui::{
	AnyElement, Div, Entity, HighlightStyle, ObjectFit, Pixels, ReadGlobal, SharedString, Stateful,
	StyledText, Subscription, Task, Window, div, img, px,
};

use super::super::assets::{ChatAssets, ChatEmote, EmoteCategory, EmoteList};
use super::super::message::KnownChatter;
use super::direction::lone_name;
use super::message_row::{name_style, plain_name_style};
use crate::api::{ApiError, ChatterList, Chatters, TwitchClient};
use crate::ui::{color_scheme, is_dark, radius, spacing};

/// How many suggestions there are at most.
const MAX_SUGGESTIONS: usize = 20;
/// How tall the suggestions are at most. More of them scroll.
const MAX_HEIGHT: Pixels = px(240.);
const ROW_HEIGHT: Pixels = px(48.);
const EMOTE_SIZE: Pixels = px(28.);
/// The emotes that are suggested, in the order in which one of a token wins over the others.
const EMOTE_CATEGORIES: [EmoteCategory; 5] = [
	EmoteCategory::Unlocked,
	EmoteCategory::Global,
	EmoteCategory::SevenTv,
	EmoteCategory::Bttv,
	EmoteCategory::Ffz,
];

/// Suggests how to complete the word before the cursor of `input` while the user writes there, and
/// completes it with what they pick.
pub struct Autocomplete {
	input: Entity<TextInputState>,
	assets: Entity<ChatAssets>,
	client: TwitchClient,
	channel_login: String,
	roster: Roster,
	roster_request: Task<()>,
	/// Whether the emotes that only the user can send were asked for.
	has_asked_for_emotes: bool,
	_input: Subscription,
}

/// Who Twitch says is in the chat, of whom more can be mentioned than have written.
enum Roster {
	Unknown,
	Loading,
	Loaded(ChatterList),
	/// It is not asked for again, as the chatters who wrote can still be mentioned.
	Failed,
}

/// The word that ends at the cursor, which a suggestion replaces.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Word {
	/// The word, with the rest of it after the cursor and the space after that.
	range: Range<usize>,
	kind: WordKind,
	/// What the suggestions have in their names, in lowercase.
	query: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WordKind {
	/// Starts with `@`.
	Mention,
	/// Has two characters at least, after a `:` if it starts with one.
	Emote,
}

/// Somebody who can be mentioned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mentionable<'a> {
	/// One whom the chat knows, with their ID and the color of their name.
	Known(&'a KnownChatter),
	/// One whom Twitch lists by their login, which is in lowercase.
	Listed(&'a str),
}

impl<'a> Mentionable<'a> {
	fn login(self) -> &'a str {
		match self {
			Self::Known(known) => known.chatter.login.as_str(),
			Self::Listed(login) => login,
		}
	}

	fn display_name(self) -> &'a str {
		match self {
			Self::Known(known) => known.chatter.display_name.as_str(),
			Self::Listed(login) => login,
		}
	}
}

impl Autocomplete {
	/// Suggests chatters whom `assets` know and those that Twitch lists in the chat of
	/// `channel_login`, and emotes from `assets`.
	pub fn new(
		input: Entity<TextInputState>, assets: Entity<ChatAssets>, client: TwitchClient,
		channel_login: String, cx: &mut Context<Self>,
	) -> Self {
		Self {
			_input: cx.subscribe(&input, |autocomplete, _, event, cx| {
				if *event == TextInputEvent::Changed {
					autocomplete.load_for_word(cx);
				}
			}),
			input,
			assets,
			client,
			channel_login,
			roster: Roster::Unknown,
			roster_request: Task::ready(()),
			has_asked_for_emotes: false,
		}
	}

	/// Loads what there is to suggest for the word that the user writes, unless it is there.
	fn load_for_word(&mut self, cx: &mut Context<Self>) {
		let input = self.input.read(cx);
		let Some(word) = word_at(input.text(), input.selection()) else {
			return;
		};
		match word.kind {
			WordKind::Mention if matches!(self.roster, Roster::Unknown) => self.load_roster(cx),
			WordKind::Emote if !self.has_asked_for_emotes => {
				self.has_asked_for_emotes = true;
				self.assets.update(cx, |assets, cx| {
					assets.load(EmoteCategory::Unlocked, cx);
				});
			}
			WordKind::Mention | WordKind::Emote => {}
		}
	}

	fn load_roster(&mut self, cx: &mut Context<Self>) {
		let (client, login) = (self.client.clone(), self.channel_login.clone());
		self.roster = Roster::Loading;
		self.roster_request = cx.spawn(async move |autocomplete, cx| {
			let loaded = client.send(Chatters { login }).await;
			// The request goes with the suggestions.
			let _ = autocomplete.update(cx, |autocomplete, cx| autocomplete.loaded(loaded, cx));
		});
	}

	fn loaded(&mut self, loaded: Result<ChatterList, ApiError>, cx: &mut Context<Self>) {
		self.roster = match loaded {
			Ok(chatters) => Roster::Loaded(chatters),
			Err(error) => {
				log::warn!("loading the chatters to mention failed: {error}");
				Roster::Failed
			}
		};
		cx.notify();
	}

	/// Puts `token` in the place of the word that the user writes, and lets them write on.
	fn complete(&self, token: &str, window: &mut Window, cx: &mut Context<Self>) {
		let input = self.input.read(cx);
		if let Some(word) = word_at(input.text(), input.selection()) {
			self.input.update(cx, |input, cx| {
				let text = input.text();
				let start = &text[..word.range.start];
				let completed = format!("{start}{token} ");
				let cursor = completed.len();
				let text = format!("{completed}{}", &text[word.range.end..]);
				input.set_text(text, cx);
				input.set_selection(cursor..cursor, cx);
			});
			if word.kind == WordKind::Emote {
				self.assets
					.update(cx, |assets, cx| assets.remember_used([token], cx));
			}
		}
		let focus = self.input.read(cx).focus_handle().clone();
		window.focus(&focus, cx);
	}

	/// Those who can be mentioned: whom `assets` know, and whom Twitch lists.
	fn mentionable<'a>(&'a self, assets: &'a ChatAssets) -> impl Iterator<Item = Mentionable<'a>> {
		let roster = match &self.roster {
			Roster::Loaded(chatters) => Some(chatters),
			Roster::Unknown | Roster::Loading | Roster::Failed => None,
		};
		let listed = roster.into_iter().flat_map(listed_logins);
		let known = assets.chatters().map(Mentionable::Known);
		known.chain(listed.map(Mentionable::Listed))
	}

	fn suggestions(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
		let input = self.input.read(cx);
		if !input.focus_handle().is_focused(window) {
			return None;
		}
		let word = word_at(input.text(), input.selection())?;
		let scheme = color_scheme(window, cx);
		let background = scheme.surface_container;
		let rows: Vec<AnyElement> = match word.kind {
			WordKind::Mention => {
				let assets = self.assets.read(cx);
				let preferences = assets.preferences(cx);
				let found = mentions(self.mentionable(assets), &word.query);
				let rows = found.into_iter().enumerate().map(|(index, chatter)| {
					let style = match chatter {
						Mentionable::Known(known) => {
							let (chatter, color) = (&known.chatter, known.color);
							name_style(assets, &preferences, chatter, color, background)
						}
						Mentionable::Listed(login) => plain_name_style(login, None, background),
					};
					let token = format!("@{}", chatter.login());
					let row = Self::row(index, token, &scheme, cx);
					mention_row(row, chatter.display_name(), style)
				});
				rows.collect()
			}
			WordKind::Emote => {
				let assets = self.assets.read(cx);
				let preferences = assets.preferences(cx);
				if !preferences.emote_autocomplete {
					return None;
				}
				let shown = EMOTE_CATEGORIES
					.into_iter()
					.filter(|category| category.provider().shows_emotes(&preferences));
				let lists: Vec<_> = shown.map(|category| assets.emotes(category)).collect();
				let found = emotes(lists.iter().flat_map(EmoteList::iter), &word.query);
				let is_dark = is_dark(window, cx);
				let rows = found.into_iter().enumerate().map(|(index, emote)| {
					let row = Self::row(index, emote.token.clone(), &scheme, cx);
					emote_row(row, emote, is_dark)
				});
				rows.collect()
			}
		};
		if rows.is_empty() {
			return None;
		}
		let list = div()
			.id("suggestions")
			.test_tag("suggestions")
			.flex()
			.flex_col()
			.mx(spacing::MD)
			.py(spacing::XS)
			.max_h(MAX_HEIGHT)
			.overflow_y_scroll()
			.rounded(radius::LG)
			.bg(background)
			.shadow_md()
			.children(rows);
		Some(list.into_any_element())
	}

	/// A suggestion that completes the word with `token` once it is tapped.
	fn row(index: usize, token: String, scheme: &ColorScheme, cx: &Context<Self>) -> Stateful<Div> {
		div()
			.id(("suggestion", index))
			.flex()
			.items_center()
			.gap(spacing::MD)
			.min_h(ROW_HEIGHT)
			.px(spacing::LG)
			.type_style(Theme::global(cx).typography.body_large)
			.text_color(scheme.on_surface)
			.accessibility(|row| row.role(Role::Button))
			.ripple(scheme.on_surface.alpha(0.1))
			.on_click(cx.listener(move |autocomplete, _, window, cx| {
				autocomplete.complete(&token, window, cx);
			}))
	}
}

/// The row of a chatter, whose `name` is in `style`.
fn mention_row(row: Stateful<Div>, name: &str, style: HighlightStyle) -> AnyElement {
	let name = lone_name(name);
	let len = name.len();
	let text = StyledText::new(name).with_highlights([(0..len, style)]);
	let name = div().flex_1().min_w_0().truncate().child(text);
	row.child(name).into_any_element()
}

/// The row of `emote`, with its picture for a dark background if `is_dark`.
fn emote_row(row: Stateful<Div>, emote: &ChatEmote, is_dark: bool) -> AnyElement {
	let image = img(emote.url(is_dark))
		.size(EMOTE_SIZE)
		.object_fit(ObjectFit::Contain);
	let token = div()
		.flex_1()
		.min_w_0()
		.truncate()
		.child(SharedString::from(emote.token.clone()));
	row.child(
		div()
			.flex_none()
			.accessibility(Accessibility::hidden)
			.child(image),
	)
	.child(token)
	.into_any_element()
}

impl Render for Autocomplete {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		div().children(self.suggestions(window, cx))
	}
}

/// The word that ends at the cursor of `text` where nothing is `selected`, if suggestions can
/// complete it.
fn word_at(text: &str, selected: Range<usize>) -> Option<Word> {
	if !selected.is_empty() {
		return None;
	}
	let cursor = selected.end;
	let before = &text[..cursor];
	let space = before.char_indices().rev().find(|(_, c)| c.is_whitespace());
	let start = space.map_or(0, |(index, space)| index + space.len_utf8());
	let word = &before[start..];
	let (kind, query) = match word.strip_prefix('@') {
		Some(name) => (WordKind::Mention, name),
		None => (WordKind::Emote, word.strip_prefix(':').unwrap_or(word)),
	};
	let is_long_enough = kind == WordKind::Mention || query.chars().nth(1).is_some();
	if query.contains([':', '@']) || !is_long_enough {
		return None;
	}
	let after = &text[cursor..];
	let mut end = cursor + after.find(char::is_whitespace).unwrap_or(after.len());
	if text[end..].starts_with(' ') {
		end += 1;
	}
	Some(Word {
		range: start..end,
		kind,
		query: query.to_lowercase(),
	})
}

/// How well `name`, in lowercase, matches `query`: 0 if it is `query`, 1 if it starts with it and
/// 2 if it has it elsewhere.
fn rank(name: &str, query: &str) -> Option<u8> {
	if name == query {
		Some(0)
	} else if name.starts_with(query) {
		Some(1)
	} else {
		name.contains(query).then_some(2)
	}
}

/// The first of the `ranked` matches, each with its rank and name in lowercase, by rank and then in
/// alphabetical order.
fn best<K: Ord, T>(mut ranked: Vec<(u8, K, T)>) -> Vec<T> {
	ranked.sort_by(|(rank, name, _), (other_rank, other_name, _)| {
		rank.cmp(other_rank).then_with(|| name.cmp(other_name))
	});
	let best = ranked.into_iter().take(MAX_SUGGESTIONS);
	best.map(|(_, _, item)| item).collect()
}

/// Those of `chatters` whose login or name has `query`, the first of each login.
fn mentions<'a>(
	chatters: impl Iterator<Item = Mentionable<'a>>, query: &str,
) -> Vec<Mentionable<'a>> {
	let mut logins = HashSet::new();
	let ranked = chatters.filter_map(|chatter| {
		let login = chatter.login();
		if !logins.insert(login) {
			return None;
		}
		let name = chatter.display_name().to_lowercase();
		let rank = rank(login, query).into_iter().chain(rank(&name, query));
		Some((rank.min()?, login, chatter))
	});
	best(ranked.collect())
}

/// Those of `emotes` whose token has `query`, the first of each token.
fn emotes<'a>(emotes: impl Iterator<Item = &'a ChatEmote>, query: &str) -> Vec<&'a ChatEmote> {
	let mut tokens = HashSet::new();
	let ranked = emotes.filter_map(|emote| {
		if !tokens.insert(emote.token.as_str()) {
			return None;
		}
		let token = emote.token.to_lowercase();
		Some((rank(&token, query)?, token, emote))
	});
	best(ranked.collect())
}

/// The logins of everybody in `chatters`.
fn listed_logins(chatters: &ChatterList) -> impl Iterator<Item = &str> {
	let groups = [
		&chatters.broadcasters,
		&chatters.moderators,
		&chatters.vips,
		&chatters.staff,
		&chatters.chatbots,
		&chatters.viewers,
	];
	groups.into_iter().flatten().map(String::as_str)
}

#[cfg(test)]
mod tests {
	use super::super::super::assets::Provider;
	use super::super::super::message::Chatter;
	use super::*;

	fn word(text: &str, cursor: usize) -> Option<(Range<usize>, WordKind, String)> {
		let word = word_at(text, cursor..cursor)?;
		Some((word.range, word.kind, word.query))
	}

	fn known(login: &str, display_name: &str, color: Option<u32>) -> KnownChatter {
		let chatter = Chatter {
			id: format!("id-{login}"),
			login: login.to_owned(),
			display_name: display_name.to_owned(),
		};
		KnownChatter { chatter, color }
	}

	fn logins<'a>(found: &[Mentionable<'a>]) -> Vec<&'a str> {
		found.iter().map(|chatter| chatter.login()).collect()
	}

	#[test]
	fn the_word_at_the_cursor_is_a_mention_or_an_emote() {
		let mention = |range, query: &str| Some((range, WordKind::Mention, query.to_owned()));
		assert_eq!(word("hi @Bo", 6), mention(3..6, "bo"));
		assert_eq!(word("hi @", 4), mention(3..4, ""));
		assert_eq!(word("héllo @Zoë", 12), mention(7..12, "zoë"));
		assert_eq!(word("hi @bo there", 5), mention(3..7, "b"));
		assert_eq!(
			word(":Ka", 3),
			Some((0..3, WordKind::Emote, "ka".to_owned()))
		);
		assert_eq!(
			word("so LU", 5),
			Some((3..5, WordKind::Emote, "lu".to_owned()))
		);
		for (text, cursor) in [
			("hi K", 4),
			("hi :K", 5),
			("hi ", 3),
			("a:b", 3),
			("x@b", 3),
		] {
			assert_eq!(word(text, cursor), None, "{text:?}");
		}
		assert_eq!(word_at("hi @bo", 4..6), None);
	}

	#[test]
	fn mentions_rank_exact_then_prefix_then_contains_then_alphabetical() {
		let known = [
			known("abob", "abob", None),
			known("carl", "BobCat", None),
			known("bobby", "Bobby", Some(0x00ff_0000)),
			known("bob", "Bob", None),
		];
		let chatters = known
			.iter()
			.map(Mentionable::Known)
			.chain(["bobby", "dave"].map(Mentionable::Listed));
		let found = mentions(chatters, "bob");
		assert_eq!(logins(&found), ["bob", "bobby", "carl", "abob"]);
		assert_eq!(
			found[1],
			Mentionable::Known(&known[2]),
			"one whom the chat knows wins over one whom Twitch lists"
		);
	}

	#[test]
	fn at_most_twenty_chatters_are_suggested() {
		let listed: Vec<String> = (0..30).rev().map(|n| format!("user{n:02}")).collect();
		let chatters = listed.iter().map(|login| Mentionable::Listed(login));
		let found = mentions(chatters, "user");
		let expected: Vec<String> = (0..20).map(|n| format!("user{n:02}")).collect();
		assert_eq!(logins(&found), expected);
	}

	#[test]
	fn emotes_are_ranked_and_the_first_of_a_token_wins() {
		let emote = |provider, token: &str| {
			ChatEmote::hosted(provider, token.to_owned(), String::new(), None)
		};
		let all = [
			emote(Provider::SevenTv, "catJAM"),
			emote(Provider::Bttv, "PopCat"),
			emote(Provider::Ffz, "catJAM"),
			emote(Provider::Bttv, "Cat"),
			emote(Provider::Bttv, "Dog"),
		];
		let found = emotes(all.iter(), "cat");
		let found: Vec<_> = found
			.iter()
			.map(|emote| (emote.token.as_str(), emote.provider))
			.collect();
		assert_eq!(found, [
			("Cat", Provider::Bttv),
			("catJAM", Provider::SevenTv),
			("PopCat", Provider::Bttv),
		]);
	}
}
