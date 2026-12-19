//! What 7TV, BetterTTV and FrankerFaceZ add to chats: emotes, the badges of their users, and
//! servers that tell of changes to the emotes.

mod bttv;
mod client;
mod ffz;
mod live;
mod paint;
mod seven_tv;
mod source;
mod step;
mod user_badges;

pub use client::Providers;
pub(super) use client::{ProviderClient, ProviderError};
pub(super) use live::LiveServer;
pub(super) use paint::Paint;
use reqwest::Url;
pub(super) use seven_tv::{Cosmetics, Subscription};
pub(super) use source::{Source, SourceEmotes};
pub(super) use user_badges::{BadgeList, UserBadges};

/// `origin` with `segments` after its path.
fn at(origin: &Url, segments: &[&str]) -> Url {
	let mut url = origin.clone();
	url.path_segments_mut()
		.expect("an HTTP address has a path")
		.pop_if_empty()
		.extend(segments);
	url
}

/// The HTTPS address that a provider gives as `url`, which may leave out the scheme.
fn https_url(url: &str) -> Option<String> {
	let url = Url::parse(url).or_else(|_| Url::parse(&format!("https:{url}")));
	url.ok()
		.filter(|url| {
			url.scheme() == "https" && url.host_str().is_some_and(|host| !host.is_empty())
		})
		.map(String::from)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn only_https_addresses_are_loaded() {
		for (given, taken) in [
			("//cdn.7tv.app/emote/1", Some("https://cdn.7tv.app/emote/1")),
			("https://cdn.test/a.png", Some("https://cdn.test/a.png")),
			("http://cdn.test/a.png", None),
			("file:///a.png", None),
			("", None),
		] {
			assert_eq!(https_url(given).as_deref(), taken, "{given}");
		}
	}

	#[test]
	fn segments_follow_the_path_of_the_origin() {
		for (origin, path) in [
			("https://7tv.io", "/v4/gql"),
			("https://7tv.io/", "/v4/gql"),
			("http://127.0.0.1:1/7tv", "/7tv/v4/gql"),
		] {
			let url = at(&Url::parse(origin).unwrap(), &["v4", "gql"]);
			assert_eq!(url.path(), path, "{origin}");
		}
	}
}
