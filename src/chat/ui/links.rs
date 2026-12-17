use std::ops::Range;

const TOP_LEVEL_DOMAINS: &str = include_str!("tlds.txt");
/// The longest name that DNS allows.
const MAX_HOST_LENGTH: usize = 253;
const MAX_LABEL_LENGTH: usize = 63;

/// A part of a word that names a website.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
	pub range: Range<usize>,
	/// An HTTP or HTTPS address.
	pub url: String,
}

/// Finds the addresses in `word`, which has no whitespace. Those without a scheme count if they
/// start with a domain that can exist, and lead to its HTTPS site.
pub fn links_in(word: &str) -> Vec<Link> {
	if let Some((start, host)) = scheme_in(word) {
		let address = without_trailing_punctuation(&word[start..]);
		let is_link = address.get(host - start..).is_some_and(has_public_host);
		return is_link
			.then(|| Link {
				range: start..start + address.len(),
				url: address.to_owned(),
			})
			.into_iter()
			.collect();
	}
	let mut links = Vec::new();
	let mut rest = 0;
	while let Some(start) = word[rest..].find(is_host_char).map(|at| rest + at) {
		let end = word[start..].find(|c| !is_host_char(c));
		let end = end.map_or(word.len(), |length| start + length);
		rest = end;
		if word[..start].ends_with(|c| is_name_char(c) || c == '@') {
			continue;
		}
		let host_end = start + word[start..end].trim_end_matches('.').len();
		let length = if host_end == end {
			after_host(&word[end..])
		} else {
			Some(0)
		};
		let Some(length) = length else {
			continue;
		};
		let address = without_trailing_punctuation(&word[start..host_end + length]);
		if is_public(&word[start..host_end]) {
			let range = start..start + address.len();
			rest = range.end;
			links.push(Link {
				range,
				url: format!("https://{address}"),
			});
		}
	}
	links
}

/// Whether `c` can be in the name of a user.
pub fn is_name_char(c: char) -> bool {
	c.is_alphanumeric() || c == '_'
}

const fn is_host_char(c: char) -> bool {
	c.is_ascii_alphanumeric() || matches!(c, '.' | '-')
}

/// Where in `word` an address starts that has a scheme, and where its host does.
fn scheme_in(word: &str) -> Option<(usize, usize)> {
	let word = word.to_ascii_lowercase();
	let schemes = ["https://", "http://"].into_iter();
	schemes
		.filter_map(|scheme| word.find(scheme).map(|start| (start, start + scheme.len())))
		.min()
}

/// Whether `address`, which has no scheme, starts with a domain and no more than a port after it.
fn has_public_host(address: &str) -> bool {
	let authority = address.split(['/', '?', '#']).next().unwrap_or(address);
	let (host, port) = authority.split_once(':').unwrap_or((authority, ""));
	is_public(host) && port.bytes().all(|byte| byte.is_ascii_digit())
}

/// Returns how much of `rest`, which follows a host, belongs to the address, or `None` if the host
/// is a part of something else.
fn after_host(rest: &str) -> Option<usize> {
	if rest.starts_with(|c| is_name_char(c) || c == '@') {
		return None;
	}
	let port = rest.strip_prefix(':').map_or(0, |port| {
		let digits = port.find(|c: char| !c.is_ascii_digit());
		match digits.unwrap_or(port.len()) {
			digits @ 1..=5 => digits + 1,
			_ => 0,
		}
	});
	let has_path = rest[port..].starts_with(['/', '?', '#']);
	Some(if has_path { rest.len() } else { port })
}

fn without_trailing_punctuation(mut address: &str) -> &str {
	loop {
		address = address.trim_end_matches(['.', ',', '!', '?', ';', ':', '"', '\'']);
		let (opening, closing) = match address.chars().next_back() {
			Some(')') => ('(', ')'),
			Some(']') => ('[', ']'),
			Some('}') => ('{', '}'),
			_ => return address,
		};
		if address.matches(closing).count() <= address.matches(opening).count() {
			return address;
		}
		address = &address[..address.len() - 1];
	}
}

/// Whether `host` is a domain under a top-level domain that exists.
fn is_public(host: &str) -> bool {
	let is_label = |label: &str| {
		(1..=MAX_LABEL_LENGTH).contains(&label.len())
			&& !label.starts_with('-')
			&& !label.ends_with('-')
			&& label
				.bytes()
				.all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
	};
	let Some((_, top_level)) = host.rsplit_once('.') else {
		return false;
	};
	host.len() <= MAX_HOST_LENGTH
		&& host.split('.').all(is_label)
		&& TOP_LEVEL_DOMAINS
			.lines()
			.any(|domain| domain.eq_ignore_ascii_case(top_level))
}

#[cfg(test)]
mod tests {
	use super::*;

	fn urls(word: &str) -> Vec<(&str, String)> {
		let links = links_in(word).into_iter();
		links.map(|link| (&word[link.range], link.url)).collect()
	}

	#[test]
	fn addresses_are_links_with_and_without_a_scheme() {
		for (word, label, url) in [
			(
				"https://example.com",
				"https://example.com",
				"https://example.com",
			),
			(
				"HTTP://Example.com/A",
				"HTTP://Example.com/A",
				"HTTP://Example.com/A",
			),
			("twitch.tv", "twitch.tv", "https://twitch.tv"),
			(
				"clips.twitch.tv/Some-Clip?x=1#y",
				"clips.twitch.tv/Some-Clip?x=1#y",
				"https://clips.twitch.tv/Some-Clip?x=1#y",
			),
			(
				"example.com:8080/a",
				"example.com:8080/a",
				"https://example.com:8080/a",
			),
			(
				"https://example.com:8080",
				"https://example.com:8080",
				"https://example.com:8080",
			),
			(
				"link:https://example.com/a",
				"https://example.com/a",
				"https://example.com/a",
			),
			(
				"xn--bcher-kva.example.com",
				"xn--bcher-kva.example.com",
				"https://xn--bcher-kva.example.com",
			),
		] {
			assert_eq!(urls(word), [(label, url.to_owned())], "{word}");
		}
	}

	#[test]
	fn punctuation_around_an_address_is_not_part_of_it() {
		for (word, label) in [
			("twitch.tv.", "twitch.tv"),
			("twitch.tv/a?!", "twitch.tv/a"),
			("(twitch.tv)", "twitch.tv"),
			("(https://example.com/a),", "https://example.com/a"),
			("https://example.com/a_(b)", "https://example.com/a_(b)"),
			("https://example.com/a_(b))", "https://example.com/a_(b)"),
			("\"https://example.com/a\"", "https://example.com/a"),
			("[twitch.tv/a]...", "twitch.tv/a"),
			("twitch.tv:", "twitch.tv"),
		] {
			let links: Vec<_> = urls(word).into_iter().map(|(label, _)| label).collect();
			assert_eq!(links, [label], "{word}");
		}
	}

	#[test]
	fn a_word_can_have_several_addresses() {
		let links: Vec<_> = urls("twitch.tv,example.com")
			.into_iter()
			.map(|(label, _)| label)
			.collect();
		assert_eq!(links, ["twitch.tv", "example.com"]);
	}

	#[test]
	fn other_words_are_not_links() {
		let long_label = format!("{}.com", "a".repeat(64));
		for word in [
			"",
			"hello",
			"hello.",
			"1.5",
			"v1.2.3",
			"wait...what",
			"file.notatld",
			"someone@example.com",
			"@example.com",
			"_example.com",
			"example.com_",
			"-example.com",
			"example-.com",
			".com",
			"https://",
			"https://localhost",
			"https://user:password@example.com",
			"https://example.com@evil.com",
			"https://example.com\\@evil.com",
			"https://127.0.0.1",
			"javascript:alert(1)",
			"ex\u{430}mple.com",
			&long_label,
		] {
			assert_eq!(urls(word), [], "{word}");
		}
	}
}
