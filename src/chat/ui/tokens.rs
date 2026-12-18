use std::ops::Range;

use super::super::assets::ChatEmote;
use super::super::message::{Media, MessageBody};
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
	},
	Link {
		url: String,
	},
}

/// Returns the tokens of `body` in order, which don't overlap. Words that `find_emote` knows are
/// emotes as well as those that Twitch says are.
pub fn tokens<'a>(
	body: &'a MessageBody, find_emote: impl Fn(&str) -> Option<&'a ChatEmote>,
) -> Vec<Token<'a>> {
	let mut tokens = Vec::new();
	let mut text_start = 0;
	for media in body.media() {
		push_text_tokens(
			&mut tokens,
			body.text(),
			text_start..media.range.start,
			&find_emote,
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
	);
	tokens
}

fn push_text_tokens<'a>(
	tokens: &mut Vec<Token<'a>>, text: &'a str, range: Range<usize>,
	find_emote: &impl Fn(&str) -> Option<&'a ChatEmote>,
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
				push_mentions(tokens, &word[rest..link.range.start], start + rest);
				rest = link.range.end;
				tokens.push(Token {
					range: start + link.range.start..start + link.range.end,
					kind: TokenKind::Link { url: link.url },
				});
			}
			push_mentions(tokens, &word[rest..], start + rest);
		}
		start += piece.len();
	}
}

/// Adds the mentions in `part`, which is at `start` of the message.
fn push_mentions<'a>(tokens: &mut Vec<Token<'a>>, part: &'a str, start: usize) {
	for (at, _) in part.match_indices('@') {
		let after = &part[at + 1..];
		let length = after.find(|c| !is_name_char(c)).unwrap_or(after.len());
		let name = &after[..length];
		let is_apart = !part[..at].ends_with(|c| is_name_char(c) || c == '@');
		if is_apart && (1..=MAX_NAME_CHARACTERS).contains(&name.chars().count()) {
			tokens.push(Token {
				range: start + at..start + at + 1 + length,
				kind: TokenKind::Mention { name },
			});
		}
	}
}

#[cfg(test)]
mod tests {
	use super::super::super::message::InlineMedia;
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
			kind: TokenKind::Mention { name },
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
		let found = tokens(&body, |_| None);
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
			let names = tokens(&body, |_| None)
				.into_iter()
				.filter_map(|token| match token.kind {
					TokenKind::Mention { name } => Some(name.to_owned()),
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
		let found = tokens(&body, |token| (token == kappa.token).then_some(&kappa));
		let known = |range| Token {
			range,
			kind: TokenKind::KnownEmote { emote: &kappa },
		};
		assert_eq!(found, [known(0..5), known(24..29)]);
	}

	#[test]
	fn media_of_twitch_are_not_split() {
		let content = Media::Emote { id: "1".to_owned() };
		let media = vec![InlineMedia {
			range: 0..9,
			content,
		}];
		let body = MessageBody::new("twitch.tv".to_owned(), media);
		assert_eq!(tokens(&body, |_| None), [emote(0..9, "1")]);
	}
}
