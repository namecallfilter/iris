use std::iter;
use std::ops::Range;

use super::super::assets::ChatEmote;
use super::super::message::{KnownChatter, Media, MessageBody};
use super::links::{is_name_char, links_in};

/// The longest name that is taken for a mention.
const MAX_NAME_CHARACTERS: usize = 25;

/// A part of a message that is more than text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token<'a> {
	/// The bytes of the message's text that it stands in.
	pub range: Range<usize>,
	pub kind: TokenKind<'a>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind<'a> {
	/// One of Twitch's emotes, which Twitch says the message has here.
	Emote {
		id: &'a str,
	},
	/// A word that stands for an emote.
	KnownEmote {
		emote: &'a ChatEmote,
	},
	Gif {
		url: &'a str,
	},
	/// A name after an `@`.
	Mention {
		name: &'a str,
		/// Whom it mentions, if the chat knows them.
		chatter: Option<&'a KnownChatter>,
	},
	/// A word that is the name of a chatter whom the chat knows, which mentions them without an
	/// `@`.
	Name {
		chatter: &'a KnownChatter,
	},
	Link {
		url: String,
	},
}

/// Returns the tokens of `body` in order, which don't overlap. Words that `find_emote` knows are
/// emotes as well as those that Twitch says are, and words that are the names of chatters whom
/// `find_chatter` knows mention them.
pub fn tokens<'a>(
	body: &'a MessageBody, find_emote: impl Fn(&str) -> Option<&'a ChatEmote>,
	find_chatter: impl Fn(&str) -> Option<&'a KnownChatter>,
) -> Vec<Token<'a>> {
	let mut tokens = Vec::new();
	let mut text_start = 0;
	for media in body.media() {
		push_text_tokens(
			&mut tokens,
			body.text(),
			text_start..media.range.start,
			&find_emote,
			&find_chatter,
		);
		text_start = media.range.end;
		let kind = match &media.content {
			Media::Emote { id } => TokenKind::Emote { id },
			Media::Gif { url, .. } => TokenKind::Gif { url },
		};
		tokens.push(Token {
			range: media.range.clone(),
			kind,
		});
	}
	push_text_tokens(
		&mut tokens,
		body.text(),
		text_start..body.text().len(),
		&find_emote,
		&find_chatter,
	);
	tokens
}

fn push_text_tokens<'a>(
	tokens: &mut Vec<Token<'a>>, text: &'a str, range: Range<usize>,
	find_emote: &impl Fn(&str) -> Option<&'a ChatEmote>,
	find_chatter: &impl Fn(&str) -> Option<&'a KnownChatter>,
) {
	let mut start = range.start;
	for piece in text[range].split_inclusive(char::is_whitespace) {
		let word = piece.trim_end();
		if let Some(emote) = find_emote(word) {
			tokens.push(Token {
				range: start..start + word.len(),
				kind: TokenKind::KnownEmote { emote },
			});
		} else {
			let mut rest = 0;
			for link in links_in(word) {
				push_names(tokens, word, rest..link.range.start, start, find_chatter);
				rest = link.range.end;
				tokens.push(Token {
					range: start + link.range.start..start + link.range.end,
					kind: TokenKind::Link { url: link.url },
				});
			}
			push_names(tokens, word, rest..word.len(), start, find_chatter);
		}
		start += piece.len();
	}
}

/// Adds the mentions in `part` of `word`, which is at `start` of the message: names after an `@`,
/// and other words that are the names of chatters whom `find_chatter` knows.
fn push_names<'a>(
	tokens: &mut Vec<Token<'a>>, word: &'a str, part: Range<usize>, start: usize,
	find_chatter: &impl Fn(&str) -> Option<&'a KnownChatter>,
) {
	let offset = part.start;
	for run in name_runs(&word[part]) {
		let run = offset + run.start..offset + run.end;
		let name = &word[run.clone()];
		if name.chars().count() > MAX_NAME_CHARACTERS {
			continue;
		}
		let before = &word[..run.start];
		let after = word[run.end..].chars().next();
		if let Some(at) = before.strip_suffix('@') {
			let is_apart = at.len() >= offset
				&& !at.ends_with(|c| is_name_char(c) || c == '@')
				&& !after.is_some_and(is_name_char);
			if is_apart {
				tokens.push(Token {
					range: start + run.start - 1..start + run.end,
					kind: TokenKind::Mention {
						name,
						chatter: find_chatter(name),
					},
				});
			}
		} else if !before.ends_with(is_bound)
			&& !after.is_some_and(is_bound)
			&& let Some(chatter) = find_chatter(name)
		{
			tokens.push(Token {
				range: start + run.start..start + run.end,
				kind: TokenKind::Name { chatter },
			});
		}
	}
}

/// Whether `c` beside a word keeps it from being a name, as it is in an address or another word.
fn is_bound(c: char) -> bool {
	is_name_char(c) || matches!(c, '@' | '.' | '/' | '-')
}

/// The ranges of the longest runs of the characters of names in `text`.
fn name_runs(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
	let mut rest = 0;
	iter::from_fn(move || {
		let start = rest + text[rest..].find(is_name_char)?;
		let length = text[start..].find(|c| !is_name_char(c));
		let end = length.map_or(text.len(), |length| start + length);
		rest = end;
		Some(start..end)
	})
}

#[cfg(test)]
mod tests {
	use super::super::super::message::{Chatter, InlineMedia};
	use super::*;
	use crate::api::Emote;

	const fn link(range: Range<usize>, url: String) -> Token<'static> {
		Token {
			range,
			kind: TokenKind::Link { url },
		}
	}

	const fn mention(range: Range<usize>, name: &str) -> Token<'_> {
		Token {
			range,
			kind: TokenKind::Mention {
				name,
				chatter: None,
			},
		}
	}

	const fn emote(range: Range<usize>, id: &str) -> Token<'_> {
		Token {
			range,
			kind: TokenKind::Emote { id },
		}
	}

	fn text(text: &str) -> MessageBody {
		MessageBody::new(text.to_owned(), Vec::new())
	}

	#[test]
	fn links_and_mentions_are_found_between_media() {
		let body = MessageBody::from_fragments([
			("😀 @bob, see twitch.tv/a ", None),
			(
				"Kappa",
				Some(Media::Emote {
					id: "25".to_owned(),
				}),
			),
			(
				"@not",
				Some(Media::Emote {
					id: "26".to_owned(),
				}),
			),
			(" (@Zoë) ", None),
			(
				"[GIF]",
				Some(Media::Gif {
					id: "g".to_owned(),
					url: "https://images.test/g.gif".to_owned(),
				}),
			),
		]);
		let found = tokens(&body, |_| None, |_| None);
		let gif = TokenKind::Gif {
			url: "https://images.test/g.gif",
		};
		assert_eq!(found, [
			mention(5..9, "bob"),
			link(15..26, "https://twitch.tv/a".to_owned()),
			emote(27..32, "25"),
			emote(32..36, "26"),
			mention(38..43, "Zoë"),
			Token {
				range: 45..50,
				kind: gif,
			},
		]);
	}

	#[test]
	fn mentions_stand_apart_and_are_not_part_of_links() {
		let names = |text: &str| {
			let body = MessageBody::new(text.to_owned(), Vec::new());
			let names =
				tokens(&body, |_| None, |_| None)
					.into_iter()
					.filter_map(|token| match token.kind {
						TokenKind::Mention { name, .. } => Some(name.to_owned()),
						_ => None,
					});
			names.collect::<Vec<_>>()
		};
		assert_eq!(names("@a @b_1! (@c)@d"), ["a", "b_1", "c", "d"]);
		let long = format!("@{}", "a".repeat(MAX_NAME_CHARACTERS + 1));
		for text in [
			"a@b.com",
			"@",
			"@@a",
			"@ a",
			"https://youtube.com/@a",
			&long,
		] {
			assert!(names(text).is_empty(), "{text}");
		}
	}

	#[test]
	fn known_emotes_are_whole_words() {
		let kappa = ChatEmote::twitch(Emote {
			id: "25".to_owned(),
			token: "Kappa".to_owned(),
		});
		let body = text("Kappa KappaHD\tKappa, \u{3000}Kappa");
		let found = tokens(
			&body,
			|token| (token == kappa.token).then_some(&kappa),
			|_| None,
		);
		let known = |range| Token {
			range,
			kind: TokenKind::KnownEmote { emote: &kappa },
		};
		assert_eq!(found, [known(0..5), known(24..29)]);
	}

	fn known(id: &str, login: &str, display_name: &str) -> KnownChatter {
		let chatter = Chatter {
			id: id.to_owned(),
			login: login.to_owned(),
			display_name: display_name.to_owned(),
		};
		KnownChatter {
			chatter,
			color: None,
		}
	}

	#[test]
	fn words_that_are_names_of_known_chatters_mention_them_where_they_stand_apart() {
		let bob = known("5", "bob", "Bob");
		let zoe = known("6", "zoe", "Zoë");
		let kappa = ChatEmote::twitch(Emote {
			id: "25".to_owned(),
			token: "bob".to_owned(),
		});
		let found = |message: &str, emote: Option<&str>| {
			let body = text(message);
			let tokens = tokens(
				&body,
				|word| (Some(word) == emote).then_some(&kappa),
				|name| {
					[&bob, &zoe]
						.into_iter()
						.find(|known| known.chatter.is_named(name))
				},
			);
			let names = tokens.into_iter().map(|token| {
				let label = &body.text()[token.range];
				match token.kind {
					TokenKind::Name { chatter } => format!("{label}={}", chatter.chatter.id),
					TokenKind::Mention { chatter, .. } => {
						let id = chatter.map_or("?", |known| known.chatter.id.as_str());
						format!("{label}@{id}")
					}
					_ => label.to_owned(),
				}
			});
			names.collect::<Vec<_>>()
		};
		assert_eq!(found("BOB, zoë! (bob) #bob alice", None), [
			"BOB=5", "zoë=6", "bob=5", "bob=5"
		]);
		assert_eq!(found("@Bob @alice @Zoë.", None), [
			"@Bob@5", "@alice@?", "@Zoë@6"
		]);
		for text in [
			"bob.tv",
			"x.bob",
			"a/bob",
			"bob-cat",
			"x-bob",
			"bobby",
			"bob@zoe",
			"@@bob",
			"_bob",
			"twitch.tv/bob",
		] {
			assert!(
				found(text, None).iter().all(|label| !label.contains('=')),
				"{text}"
			);
		}
		assert_eq!(found("hi bob", Some("bob")), ["bob"], "an emote is no name");
	}

	#[test]
	fn media_of_twitch_are_not_split() {
		let content = Media::Emote { id: "1".to_owned() };
		let media = vec![InlineMedia {
			range: 0..9,
			content,
		}];
		let body = MessageBody::new("twitch.tv".to_owned(), media);
		assert_eq!(tokens(&body, |_| None, |_| None), [emote(0..9, "1")]);
	}
}
