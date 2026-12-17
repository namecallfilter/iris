//! Reports the time that the user watches live streams, which Twitch counts for watch streaks and
//! Channel Points.

use std::time::Duration;

use gpui::{App, AsyncApp, Task};

use crate::api::TwitchClient;

/// Reports each full minute that a signed-in user watches of one live stream.
#[derive(Debug)]
pub(super) struct WatchTime {
	client: TwitchClient,
	minute: Duration,
	counting: Option<Counting>,
}

#[derive(Debug)]
struct Counting {
	login: String,
	_reports: Task<()>,
}

impl WatchTime {
	/// `minute` is how long a minute takes.
	pub(super) fn new(client: TwitchClient, minute: Duration) -> Self {
		Self {
			client,
			minute,
			counting: None,
		}
	}

	/// Counts on while the live stream of the channel `login` plays, or starts to. `None`, another
	/// channel and a user who has signed out drop what was counted of a minute.
	pub(super) fn watch(&mut self, login: Option<&str>, cx: &App) {
		let login = login.filter(|_| self.client.is_signed_in());
		if self.counting.as_ref().map(|counting| &*counting.login) == login {
			return;
		}
		self.counting = login.map(|login| {
			let (client, minute) = (self.client.clone(), self.minute);
			let watched = login.to_owned();
			Counting {
				login: login.to_owned(),
				_reports: cx.spawn(async move |cx| report(&client, &watched, minute, cx).await),
			}
		});
	}
}

async fn report(client: &TwitchClient, login: &str, minute: Duration, cx: &AsyncApp) {
	let executor = cx.background_executor();
	let mut timer = executor.timer(minute);
	loop {
		timer.await;
		// The user watches on during the report.
		timer = executor.timer(minute);
		if let Err(error) = client.report_minute_watched(login).await {
			log::warn!("a watched minute is not reported: {error}");
		}
	}
}
