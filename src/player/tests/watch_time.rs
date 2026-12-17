//! The minutes that Twitch is told the user watched.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::phone::{Phone, access_token, live, video};
use crate::api::test_server::{Reply, Server};
use crate::api::{Session, TwitchClient};
use crate::player::watch_time::WatchTime;
use crate::player::{PlayerController, PlayerState};

/// How long a minute takes in these tests.
const MINUTE: Duration = Duration::from_millis(600);
const PART_OF_A_MINUTE: Duration = MINUTE.checked_div(4).unwrap();
const PATIENCE: Duration = Duration::from_secs(10);

/// A phone whose user watches Twitch, which notes the reports of that.
struct Viewer {
	phone: Phone,
	reports: Receiver<Report>,
}

struct Report {
	at: Instant,
	channel: String,
}

impl Viewer {
	/// A user who is signed out, and whose reports Twitch answers with `status`.
	fn new(status: u16) -> Self {
		let (reported, reports) = mpsc::channel();
		let twitch = Server::start(move |request| {
			match request.body["operationName"].as_str() {
				Some("CurrentUser") => Reply::data(&json!({
					"currentUser": {
						"id": "1",
						"login": "viewer",
						"displayName": "Viewer",
						"isPartner": null,
						"profileImageURL": null,
					},
				})),
				Some("Users") => {
					let login = request.body["variables"]["logins"][0].as_str().unwrap();
					Reply::live_channel(login, &Value::Null)
				}
				Some(_) => access_token(request),
				None => {
					let channel = &request.body[0]["properties"]["channel"];
					// A test that has ended reads no reports.
					let _ = reported.send(Report {
						at: Instant::now(),
						channel: channel.as_str().unwrap().to_owned(),
					});
					Reply::Status(status)
				}
			}
		});
		let mut phone = Phone::with_twitch(twitch);
		let watch_time = WatchTime::new(phone.client.clone(), MINUTE);
		phone.update(|player, _| player.watch_time = watch_time);
		Self { phone, reports }
	}

	fn signed_in() -> Self {
		let viewer = Self::new(204);
		sign_in(&viewer.phone.client);
		viewer
	}

	fn run(&mut self, time: Duration) {
		let start = Instant::now();
		while start.elapsed() < time {
			self.phone.host.run();
		}
	}

	fn next_report(&mut self) -> Report {
		let start = Instant::now();
		loop {
			if let Ok(report) = self.reports.try_recv() {
				return report;
			}
			assert!(start.elapsed() < PATIENCE, "the player reports no minute");
			self.phone.host.run();
		}
	}

	fn assert_reports_nothing(&mut self) {
		self.run(MINUTE + PART_OF_A_MINUTE);
		assert!(self.reports.try_recv().is_err());
	}
}

fn sign_in(client: &TwitchClient) {
	let no_grant = Arc::new(|| Box::pin(async { None }) as _);
	client.sign_in(Session::new("token", None, no_grant).unwrap());
}

/// Checks that the user who goes on after `interrupt` with `resume` has to watch a whole minute
/// again, and that nothing is reported between the two.
#[track_caller]
fn assert_starts_over(interrupt: impl FnOnce(&mut Phone), resume: impl FnOnce(&mut Phone)) {
	let mut viewer = Viewer::signed_in();
	viewer.phone.watch(live("chess"));
	viewer.run(PART_OF_A_MINUTE);
	interrupt(&mut viewer.phone);
	viewer.assert_reports_nothing();

	let resumed_at = Instant::now();
	resume(&mut viewer.phone);
	assert_eq!(viewer.phone.state(), Some(PlayerState::Playing));
	assert!(viewer.next_report().at - resumed_at >= MINUTE);
}

#[test]
fn each_minute_of_a_live_stream_is_reported_once() {
	let mut viewer = Viewer::signed_in();
	let start = Instant::now();
	viewer.phone.watch(live("chess"));
	for minute in 1..=3 {
		let report = viewer.next_report();
		assert_eq!(report.channel, "chess");
		assert!(report.at - start >= MINUTE * minute, "minute {minute}");
	}
}

#[test]
fn a_minute_whose_report_fails_is_left_out() {
	let mut viewer = Viewer::new(503);
	sign_in(&viewer.phone.client);
	let start = Instant::now();
	viewer.phone.watch(live("chess"));
	for minute in 1..=2 {
		assert!(viewer.next_report().at - start >= MINUTE * minute);
		assert_eq!(viewer.phone.state(), Some(PlayerState::Playing));
	}
}

#[test]
fn a_timer_that_is_late_reports_one_minute() {
	let mut viewer = Viewer::signed_in();
	viewer.phone.watch(live("chess"));
	thread::sleep(MINUTE * 3);
	let woken_at = Instant::now();
	viewer.next_report();
	assert!(viewer.next_report().at - woken_at >= MINUTE);
}

#[test]
fn nothing_is_reported_of_a_video_or_without_a_user() {
	let mut viewer = Viewer::signed_in();
	viewer.phone.watch(video(Duration::ZERO));
	viewer.assert_reports_nothing();

	let mut viewer = Viewer::new(204);
	viewer.phone.watch(live("chess"));
	viewer.assert_reports_nothing();
}

#[test]
fn pausing_drops_the_part_of_a_minute() {
	let set_playing = |phone: &mut Phone, playing: bool| {
		phone.update(|player, cx| player.set_playing(playing, cx));
		(phone.host).plays(&json!({"playing": playing, "is_playing": playing}));
	};
	assert_starts_over(
		|phone| set_playing(phone, false),
		|phone| set_playing(phone, true),
	);
}

#[test]
fn buffering_drops_the_part_of_a_minute() {
	assert_starts_over(
		|phone| {
			(phone.host).plays(&json!({"state": "buffering", "is_playing": false}));
		},
		|phone| {
			(phone.host).plays(&json!({"state": "ready", "is_playing": true}));
		},
	);
}

#[test]
fn a_failure_drops_the_part_of_a_minute() {
	assert_starts_over(
		|phone| {
			let error = json!({"code": 2001, "message": "offline"});
			phone.host.plays(&json!({"error": error}));
			assert_eq!(phone.state(), Some(PlayerState::Failed));
		},
		|phone| {
			phone.host.playback["error"] = Value::Null;
			phone.watch(live("chess"));
		},
	);
}

#[test]
fn closing_drops_the_part_of_a_minute() {
	assert_starts_over(
		|phone| phone.update(PlayerController::close),
		|phone| phone.watch(live("chess")),
	);
}

#[test]
fn signing_out_drops_the_part_of_a_minute() {
	assert_starts_over(
		|phone| {
			phone.client.sign_out();
			phone.host.plays(&json!({}));
		},
		|phone| {
			sign_in(&phone.client);
			phone.host.plays(&json!({}));
		},
	);
}

#[test]
fn another_stream_starts_with_a_whole_minute() {
	let mut viewer = Viewer::signed_in();
	viewer.phone.watch(live("chess"));
	viewer.run(PART_OF_A_MINUTE);
	let switched_at = Instant::now();
	viewer.phone.watch(live("go"));
	let report = viewer.next_report();
	assert_eq!(report.channel, "go");
	assert!(report.at - switched_at >= MINUTE);

	viewer.phone.watch(video(Duration::ZERO));
	viewer.assert_reports_nothing();
}

#[test]
fn a_controller_that_is_dropped_reports_nothing() {
	let mut viewer = Viewer::signed_in();
	viewer.phone.watch(live("chess"));
	viewer.run(PART_OF_A_MINUTE);
	viewer.phone.controller = None;
	viewer.phone.host.app.update(|_| {});
	viewer.assert_reports_nothing();
}
