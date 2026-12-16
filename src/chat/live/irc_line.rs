use std::borrow::Cow;
use std::str::FromStr;

/// One line of IRC, with the tags that Twitch puts in front.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IrcLine<'a> {
	tags: &'a str,
	pub prefix: &'a str,
	pub command: &'a str,
	middle: &'a str,
	/// The last parameter if it can have spaces, and otherwise empty.
	pub trailing: &'a str,
}

impl<'a> IrcLine<'a> {
	pub fn parse(line: &'a str) -> Option<Self> {
		let (tags, rest) = leading_word(line, '@');
		let (prefix, rest) = leading_word(rest, ':');
		let (command, parameters) = rest.split_once(' ').unwrap_or((rest, ""));
		let (middle, trailing) = match parameters.strip_prefix(':') {
			Some(trailing) => ("", trailing),
			None => parameters.split_once(" :").unwrap_or((parameters, "")),
		};
		(!command.is_empty()).then_some(Self {
			tags,
			prefix,
			command,
			middle,
			trailing,
		})
	}

	pub fn parameters(&self) -> impl Iterator<Item = &'a str> {
		self.middle
			.split(' ')
			.filter(|parameter| !parameter.is_empty())
	}

	/// Returns the value of a tag, or `None` if it is missing or empty.
	pub fn tag(&self, name: &str) -> Option<Cow<'a, str>> {
		let mut tags = self.tags.split(';').filter_map(|tag| tag.split_once('='));
		let (_, value) = tags.find(|(tag, _)| *tag == name)?;
		(!value.is_empty()).then(|| unescape(value))
	}

	pub fn owned_tag(&self, name: &str) -> Option<String> {
		self.tag(name).map(Cow::into_owned)
	}

	pub fn number<N: FromStr>(&self, name: &str) -> Option<N> {
		self.tag(name)?.parse().ok()
	}

	pub fn flag(&self, name: &str) -> bool {
		self.tag(name).is_some_and(|value| value == "1")
	}
}

/// Splits off the first word if it starts with `marker`.
fn leading_word(line: &str, marker: char) -> (&str, &str) {
	line.strip_prefix(marker).map_or(("", line), |line| {
		line.split_once(' ').unwrap_or((line, ""))
	})
}

// https://ircv3.net/specs/extensions/message-tags.html#escaping-values
fn unescape(value: &str) -> Cow<'_, str> {
	if !value.contains('\\') {
		return Cow::Borrowed(value);
	}
	let mut unescaped = String::with_capacity(value.len());
	let mut characters = value.chars();
	while let Some(character) = characters.next() {
		if character != '\\' {
			unescaped.push(character);
			continue;
		}
		match characters.next() {
			Some(':') => unescaped.push(';'),
			Some('s') => unescaped.push(' '),
			Some('r') => unescaped.push('\r'),
			Some('n') => unescaped.push('\n'),
			Some(other) => unescaped.push(other),
			None => {}
		}
	}
	Cow::Owned(unescaped)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn splits_tags_prefix_command_and_parameters() {
		let line = "@id=1;empty=;flag :nick!user@host PRIVMSG #channel :hello :) world";
		let line = IrcLine::parse(line).unwrap();
		assert_eq!(line.tag("id").as_deref(), Some("1"));
		assert_eq!(line.tag("empty"), None);
		assert_eq!(line.tag("missing"), None);
		assert_eq!(line.prefix, "nick!user@host");
		assert_eq!(line.command, "PRIVMSG");
		assert_eq!(line.parameters().collect::<Vec<_>>(), ["#channel"]);
		assert_eq!(line.trailing, "hello :) world");
	}

	#[test]
	fn accepts_lines_with_fewer_parts() {
		let ping = IrcLine::parse("PING :tmi.twitch.tv").unwrap();
		assert_eq!((ping.command, ping.trailing), ("PING", "tmi.twitch.tv"));
		assert_eq!(ping.parameters().count(), 0);
		let names = IrcLine::parse(":host 366 nick #channel :End of /NAMES list").unwrap();
		assert_eq!(names.parameters().collect::<Vec<_>>(), ["nick", "#channel"]);
		assert_eq!(IrcLine::parse("RECONNECT").unwrap().command, "RECONNECT");
		for line in ["", "@id=1", "@id=1 :host", ":host "] {
			assert_eq!(IrcLine::parse(line), None, "{line:?}");
		}
	}

	#[test]
	fn tag_values_are_unescaped() {
		let line = IrcLine::parse(r"@a=one\stwo\:\\three\r\n\x;b=end\ PING").unwrap();
		assert_eq!(line.tag("a").unwrap(), "one two;\\three\r\nx");
		assert_eq!(line.tag("b").unwrap(), "end");
	}
}
