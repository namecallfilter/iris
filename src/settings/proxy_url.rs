use std::fmt;
use std::str::FromStr;

use reqwest::Url;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The URL of an HTTP proxy, such as `http://user:password@proxy.example:8080`.
///
/// Two spellings of one URL are equal. Its `Debug` leaves out the user's name and password.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProxyUrl(String);

/// A text that is not the URL of an HTTP proxy. It does not say which, since the text can have a
/// password.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("not the URL of an HTTP proxy")]
pub struct InvalidProxyUrl;

impl ProxyUrl {
	#[must_use]
	pub fn as_str(&self) -> &str {
		&self.0
	}

	/// The proxy's host, and its port unless it is 80, without the user's name and password.
	#[must_use]
	pub fn address(&self) -> &str {
		let authority = &self.0[SCHEME.len()..];
		authority
			.rsplit_once('@')
			.map_or(authority, |(_, address)| address)
	}
}

const SCHEME: &str = "http://";

impl FromStr for ProxyUrl {
	type Err = InvalidProxyUrl;

	fn from_str(typed: &str) -> Result<Self, Self::Err> {
		let typed = typed.trim();
		// `Url` follows browsers, which make a URL of what only resembles one, such as
		// `http:/proxy.example`, and leave tabs and newlines out.
		let authority = typed
			.split_at_checked(SCHEME.len())
			.filter(|(scheme, _)| scheme.eq_ignore_ascii_case(SCHEME))
			.map(|(_, authority)| authority);
		if authority.is_none_or(|authority| authority.starts_with('/'))
			|| typed.contains(|c: char| c == '\\' || c.is_ascii_control())
		{
			return Err(InvalidProxyUrl);
		}
		let url = Url::parse(typed).map_err(|_| InvalidProxyUrl)?;
		if url.port() == Some(0)
			|| url.path() != "/"
			|| url.query().is_some()
			|| url.fragment().is_some()
			|| (url.username().is_empty() && typed.contains('@'))
		{
			return Err(InvalidProxyUrl);
		}
		Ok(Self(url.as_str().trim_end_matches('/').to_owned()))
	}
}

impl TryFrom<String> for ProxyUrl {
	type Error = InvalidProxyUrl;

	fn try_from(url: String) -> Result<Self, Self::Error> {
		url.parse()
	}
}

impl From<ProxyUrl> for String {
	fn from(url: ProxyUrl) -> Self {
		url.0
	}
}

impl fmt::Debug for ProxyUrl {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_tuple("ProxyUrl").field(&self.address()).finish()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_url_of_an_http_proxy_is_kept_in_one_spelling() {
		for (typed, kept) in [
			("http://proxy.example:8080", "http://proxy.example:8080"),
			(
				"  http://proxy.example:8080/\n",
				"http://proxy.example:8080",
			),
			("HTTP://Proxy.Example:80", "http://proxy.example"),
			("http://192.168.1.2:3128", "http://192.168.1.2:3128"),
			("http://[::1]:8080", "http://[::1]:8080"),
			("http://user@proxy.example", "http://user@proxy.example"),
			(
				"http://user:p@ss@proxy.example:65535",
				"http://user:p%40ss@proxy.example:65535",
			),
		] {
			let url: ProxyUrl = typed.parse().unwrap();
			assert_eq!(url.as_str(), kept);
		}
	}

	#[test]
	fn anything_else_is_not_the_url_of_a_proxy() {
		for typed in [
			"",
			"proxy.example:8080",
			"https://proxy.example:8080",
			"socks5://proxy.example:1080",
			"http://",
			"http:///proxy.example",
			"http:proxy.example",
			"http:/proxy.example",
			"http:\\\\proxy.example",
			"http://proxy.example\\",
			"http://proxy.\texample",
			"http://proxy example",
			"http://:8080",
			"http://proxy.example:0",
			"http://proxy.example:65536",
			"http://proxy.example:port",
			"http://proxy.example/path",
			"http://proxy.example?query",
			"http://proxy.example/#fragment",
			"http://@proxy.example",
			"http://:password@proxy.example",
			"http://a.example http://b.example",
		] {
			assert_eq!(typed.parse::<ProxyUrl>(), Err(InvalidProxyUrl), "{typed}");
		}
	}

	#[test]
	fn the_address_and_debug_have_no_name_or_password() {
		let url: ProxyUrl = "http://user:secret@proxy.example:8080".parse().unwrap();
		assert_eq!(url.address(), "proxy.example:8080");
		assert_eq!(format!("{url:?}"), r#"ProxyUrl("proxy.example:8080")"#);
		let url: ProxyUrl = "http://proxy.example".parse().unwrap();
		assert_eq!(url.address(), "proxy.example");
	}
}
