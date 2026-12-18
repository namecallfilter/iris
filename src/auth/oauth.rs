//! Twitch's OAuth implicit grant: the page that asks the user to let Iris in, and what Twitch
//! answers it with.

use gpui_android_webview::UrlRule;
use reqwest::Url;
use thiserror::Error;
use uuid::Uuid;

use crate::api::Secret;

const AUTHORIZE: &str = "https://id.twitch.tv/oauth2/authorize";
/// What Twitch knows the app as, which has `REDIRECT_URI` registered.
const CLIENT_ID: &str = "deh8tdsvcsptv5sby686y9gamadiuo";
const REDIRECT_URI: &str = "https://twitch.tv/login";
const SCOPES: &str = "user:read:follows chat:read chat:edit";

/// The URLs that Twitch answers at. The page that the user logs in on has the same path, so the
/// rules are about what only an answer has.
pub(super) const ANSWERS: [UrlRule<'static>; 2] = [
	UrlRule::Prefix("https://twitch.tv/login#"),
	UrlRule::Prefix("https://twitch.tv/login?error="),
];

/// One request for the user's permission.
pub(super) struct Authorization {
	/// Comes back with the answer, which tells it from one that another page made up.
	state: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub(super) enum OAuthError {
	#[error("Twitch did not give permission")]
	Refused,
	#[error("Twitch's answer is not one to this sign-in")]
	Invalid,
}

impl Authorization {
	pub fn new() -> Self {
		Self {
			state: Uuid::new_v4().simple().to_string(),
		}
	}

	/// The page that asks the user, who can choose another account on it than the one that the
	/// `WebView` has logged in.
	pub fn url(&self) -> String {
		let parameters = [
			("client_id", CLIENT_ID),
			("redirect_uri", REDIRECT_URI),
			("response_type", "token"),
			("scope", SCOPES),
			("force_verify", "true"),
			("state", &self.state),
		];
		Url::parse_with_params(AUTHORIZE, parameters)
			.expect("the URL of the page is one")
			.into()
	}

	/// Returns the token that Twitch answers with at `url`, or `None` if `url` is no answer.
	pub fn answer(&self, url: &str) -> Option<Result<Secret, OAuthError>> {
		let url = Url::parse(url).ok()?;
		let is_redirect = url.scheme() == "https"
			&& matches!(url.host_str(), Some("twitch.tv" | "www.twitch.tv"))
			&& url.path().trim_end_matches('/') == "/login";
		if !is_redirect {
			return None;
		}
		// Twitch puts a token into the fragment and an error into the query.
		let mut fragment = url.clone();
		fragment.set_query(url.fragment());
		let parameter = |name: &str| {
			let mut parameters = url.query_pairs().chain(fragment.query_pairs());
			parameters.find_map(|(key, value)| (key == name).then(|| value.into_owned()))
		};
		if parameter("error").is_some() {
			return Some(Err(OAuthError::Refused));
		}
		let token = parameter("access_token")?;
		let is_ours = parameter("state").as_ref() == Some(&self.state);
		Some(if is_ours && !token.is_empty() {
			Ok(token.into())
		} else {
			Err(OAuthError::Invalid)
		})
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn authorization() -> Authorization {
		Authorization {
			state: "state-1".to_owned(),
		}
	}

	#[test]
	fn the_page_asks_for_a_token_at_the_redirect_uri() {
		let url = Url::parse(&authorization().url()).unwrap();
		assert_eq!(url.host_str(), Some("id.twitch.tv"));
		assert_eq!(url.path(), "/oauth2/authorize");
		let parameters: Vec<_> = url.query_pairs().collect();
		let expected = [
			("client_id", CLIENT_ID),
			("redirect_uri", "https://twitch.tv/login"),
			("response_type", "token"),
			("scope", "user:read:follows chat:read chat:edit"),
			("force_verify", "true"),
			("state", "state-1"),
		];
		assert_eq!(
			parameters,
			expected.map(|(name, value)| (name.into(), value.into()))
		);
		assert_ne!(Authorization::new().state, Authorization::new().state);
	}

	#[test]
	fn a_token_is_taken_from_the_redirect_alone() {
		let answer = |url: &str| authorization().answer(url);
		for url in [
			"https://twitch.tv/login#access_token=s3cret&scope=chat%3Aread&state=state-1&token_type=bearer",
			"https://www.twitch.tv/login/#state=state-1&access_token=s3cret",
		] {
			assert_eq!(answer(url).unwrap().unwrap().expose(), "s3cret", "{url}");
		}
		for url in [
			"https://www.twitch.tv/login?client_id=1&redirect_params=state%3Dstate-1",
			"https://twitch.tv/login",
			"http://twitch.tv/login#access_token=s3cret&state=state-1",
			"https://twitch.tv.example/login#access_token=s3cret&state=state-1",
			"https://twitch.tv/login-help#access_token=s3cret&state=state-1",
			"https://id.twitch.tv/oauth2/authorize?redirect_uri=https%3A%2F%2Ftwitch.tv%2Flogin",
			"about:blank",
			"",
		] {
			assert_eq!(answer(url), None, "{url}");
		}
	}

	#[test]
	fn a_refusal_and_an_answer_to_another_sign_in_give_no_token() {
		let answer = |url: &str| authorization().answer(url).unwrap().unwrap_err();
		assert_eq!(
			answer(
				"https://twitch.tv/login?error=access_denied&error_description=No&state=state-1"
			),
			OAuthError::Refused
		);
		for url in [
			"https://twitch.tv/login#access_token=s3cret&state=state-2",
			"https://twitch.tv/login#access_token=s3cret",
			"https://twitch.tv/login#access_token=&state=state-1",
		] {
			assert_eq!(answer(url), OAuthError::Invalid, "{url}");
		}
	}
}
