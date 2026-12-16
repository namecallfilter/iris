use std::fmt::{self, Debug, Formatter};

use thiserror::Error;

/// A channel whose chat can be joined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
	pub(super) id: String,
	pub(super) login: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the channel has no valid login")]
pub struct InvalidChannel;

impl Channel {
	/// # Errors
	///
	/// Returns an error if Twitch doesn't allow `login`.
	pub fn new(id: &str, login: &str) -> Result<Self, InvalidChannel> {
		Ok(Self {
			id: id.to_owned(),
			login: normalized_login(login).ok_or(InvalidChannel)?,
		})
	}
}

/// The OAuth token of a user. Its `Debug` output doesn't contain it.
#[derive(Clone)]
pub struct AccessToken(String);

impl AccessToken {
	pub(super) fn expose(&self) -> &str {
		&self.0
	}
}

impl Debug for AccessToken {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.write_str("AccessToken(<redacted>)")
	}
}

/// The user who chats. The `Debug` output says neither who it is nor what the token is.
#[derive(Clone)]
pub struct ChatAccount {
	pub(super) user_id: String,
	pub(super) login: String,
	pub(super) display_name: String,
	pub(super) token: AccessToken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the account has no valid login or token")]
pub struct InvalidAccount;

impl ChatAccount {
	/// Takes the `token` of a Twitch web session without its `OAuth` scheme.
	///
	/// # Errors
	///
	/// Returns an error if Twitch doesn't allow `login`, or if `token` is empty or has characters
	/// that would end the line it is sent in.
	pub fn new(
		user_id: &str, login: &str, display_name: &str, token: &str,
	) -> Result<Self, InvalidAccount> {
		let is_token = !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_graphic());
		if !is_token {
			return Err(InvalidAccount);
		}
		Ok(Self {
			user_id: user_id.to_owned(),
			login: normalized_login(login).ok_or(InvalidAccount)?,
			display_name: display_name.to_owned(),
			token: AccessToken(token.to_owned()),
		})
	}
}

impl Debug for ChatAccount {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("ChatAccount").finish_non_exhaustive()
	}
}

/// Returns `login` as IRC spells it, or `None` if it could carry more than a login.
fn normalized_login(login: &str) -> Option<String> {
	let login = login.trim().to_ascii_lowercase();
	let is_login = (1..=25).contains(&login.len())
		&& login
			.bytes()
			.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
	is_login.then_some(login)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn logins_and_tokens_cannot_carry_irc_commands() {
		assert_eq!(Channel::new("1", " Some_One ").unwrap().login, "some_one");
		for login in ["", "a b", "a\r\nJOIN #b", "ünï", &"a".repeat(26)] {
			assert_eq!(Channel::new("1", login), Err(InvalidChannel), "{login:?}");
			assert!(ChatAccount::new("1", login, "Name", "token").is_err());
		}
		for token in ["", " ", "token\r\nJOIN #b", "to ken"] {
			assert!(ChatAccount::new("1", "login", "Name", token).is_err());
		}
	}

	#[test]
	fn debug_output_has_no_credentials() {
		let account = ChatAccount::new("77", "some_login", "Some Name", "s3cret").unwrap();
		let output = format!("{account:?} {:?}", account.token);
		for secret in ["s3cret", "77", "some_login", "Some Name"] {
			assert!(!output.contains(secret), "{output}");
		}
	}
}
