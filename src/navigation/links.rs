use gpui::SharedString;
use gpui::components::{LinkParams, Links};

const CHANNELS: [&str; 3] = [
	"https://twitch.tv/{login}",
	"https://www.twitch.tv/{login}",
	"https://m.twitch.tv/{login}",
];
const VIDEOS: [&str; 3] = [
	"https://twitch.tv/videos/{id}",
	"https://www.twitch.tv/videos/{id}",
	"https://m.twitch.tv/videos/{id}",
];

/// Pages of Twitch's own whose URLs look like a channel's.
const NOT_CHANNELS: [&str; 16] = [
	"directory",
	"downloads",
	"drops",
	"friends",
	"inventory",
	"jobs",
	"login",
	"prime",
	"search",
	"settings",
	"signup",
	"store",
	"subscriptions",
	"turbo",
	"videos",
	"wallet",
];

/// What a link to Twitch opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
	Channel { login: SharedString },
	Video { id: SharedString },
}

/// The links to Twitch that open the app: a channel's page and a video's, on twitch.tv and its
/// `www` and `m` hosts.
#[must_use]
pub fn links() -> Links<Link> {
	let links = CHANNELS
		.into_iter()
		.fold(Links::new(), |links, pattern| links.link(pattern, channel));
	VIDEOS
		.into_iter()
		.fold(links, |links, pattern| links.link(pattern, video))
}

fn channel(link: &LinkParams<'_>) -> Option<Link> {
	let login = link.get("login")?.to_ascii_lowercase();
	let is_login = (1..=25).contains(&login.len())
		&& login
			.bytes()
			.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
		&& !NOT_CHANNELS.contains(&login.as_str());
	is_login.then(|| Link::Channel {
		login: login.into(),
	})
}

fn video(link: &LinkParams<'_>) -> Option<Link> {
	let id = link.get("id")?;
	let is_id = !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit());
	is_id.then(|| Link::Video {
		id: id.into_owned().into(),
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	fn channel_of(login: &'static str) -> Link {
		Link::Channel {
			login: login.into(),
		}
	}

	fn video_of(id: &'static str) -> Link {
		Link::Video { id: id.into() }
	}

	#[test]
	fn a_link_opens_the_channel_or_the_video_that_it_names() {
		let links = links();
		for (url, link) in [
			("https://twitch.tv/shroud", channel_of("shroud")),
			("https://m.twitch.tv/shroud", channel_of("shroud")),
			(
				"https://www.twitch.tv/Some_Name1/",
				channel_of("some_name1"),
			),
			(
				"HTTPS://WWW.Twitch.TV/shroud?sr=a#chat",
				channel_of("shroud"),
			),
			(
				"https://twitch.tv/videos/2345678901",
				video_of("2345678901"),
			),
			("https://m.twitch.tv/videos/1?t=1h2m3s", video_of("1")),
		] {
			assert_eq!(links.route(url), Some(link), "{url}");
		}
	}

	#[test]
	fn a_malformed_or_unsupported_link_opens_nothing() {
		let links = links();
		for url in [
			"",
			"https://",
			"https:twitch.tv/shroud",
			"https://twitch.tv",
			"https://twitch.tv//",
			"https://twitch.tv/%FF%FE",
			"https://twitch.tv/%",
			"https://twitch.tv/a%2Fb",
			"https://twitch.tv/shroud%20",
			"https://twitch.tv/sh\u{130}roud",
			"https://twitch.tv/abcdefghijklmnopqrstuvwxyz",
			"https://twitch.tv/shroud/clip/abc",
			"https://twitch.tv/directory",
			"https://twitch.tv/videos",
			"https://twitch.tv/videos/",
			"https://twitch.tv/videos/abc",
			"https://twitch.tv/videos/-1",
			"https://twitch.tv/videos/12/34",
			"https://twitch.tv.example.com/shroud",
			"https://example.com/shroud",
			"intent://twitch.tv/shroud",
		] {
			assert_eq!(links.route(url), None, "{url}");
		}
	}
}
