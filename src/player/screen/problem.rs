use gpui::SharedString;
use gpui_android_video::PlaybackError;

use super::watching::Show;
use crate::api::ApiError;
use crate::player::PlayerError;

/// What Media3 calls an HTTP status that says that there is nothing, which is what Twitch answers
/// for the stream of a channel that is not live.
// https://developer.android.com/reference/androidx/media3/common/PlaybackException#ERROR_CODE_IO_BAD_HTTP_STATUS()
const BAD_HTTP_STATUS: i32 = 2004;

/// Why a program does not play, for the user.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Problem {
	pub title: SharedString,
	pub advice: &'static str,
}

impl Problem {
	pub fn of(error: &PlayerError, show: &Show) -> Self {
		let (title, advice): (SharedString, _) = match (error, show) {
			(
				PlayerError::Playback(PlaybackError {
					code: BAD_HTTP_STATUS,
					..
				}),
				Show::Live(channel),
			) => (
				format!("{} is offline", channel.name()).into(),
				"The stream has ended or has not started yet.",
			),
			(PlayerError::Access(ApiError::Rejected { .. } | ApiError::NotFound(_)), _) => (
				"You can't watch this".into(),
				"It may be gone, or only for the channel's subscribers.",
			),
			(PlayerError::Access(ApiError::Transport(_)), _) => (
				"Twitch can't be reached".into(),
				"Check your connection and try again.",
			),
			_ => (
				"The playback stopped".into(),
				"Something went wrong. Try again.",
			),
		};
		Self { title, advice }
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::ui::StreamChannel;

	#[test]
	fn a_channel_without_a_stream_is_offline_but_a_video_is_not() {
		let gone = || {
			PlayerError::Playback(PlaybackError {
				code: BAD_HTTP_STATUS,
				message: "ERROR_CODE_IO_BAD_HTTP_STATUS".to_owned(),
			})
		};
		let live = Show::Live(StreamChannel {
			login: "ann".into(),
			display_name: "Ann".into(),
			..StreamChannel::default()
		});
		assert_eq!(Problem::of(&gone(), &live).title, "Ann is offline");
		let video = Show::linked_video("1");
		assert_eq!(Problem::of(&gone(), &video).title, "The playback stopped");
	}
}
