//! How fast a low-latency stream plays to stay close to the live edge.

use std::time::{Duration, Instant};

use gpui_native_video::Buffering;

/// Keeps little loaded, for a latency below two seconds. Media3 stops loading at `max` and goes on
/// only below `min`. With both the same, only the connection keeps it from having that loaded.
pub(super) const LOW_LATENCY_BUFFERING: Buffering = Buffering {
	min: Duration::from_secs(6),
	max: Duration::from_secs(6),
	for_playback: Duration::from_secs(1),
	after_rebuffer: Duration::from_millis(1500),
};
/// With this many seconds loaded, the player may have stopped loading because it has enough, which
/// tells nothing of the connection. It is a segment less than [`LOW_LATENCY_BUFFERING`] allows.
const MAYBE_FULL: f32 = 4.;
/// The latency that the control aims for where the connection allows it, in seconds.
const IDEAL_LATENCY: f32 = 1.6;
/// The control does not slow a stream down that is further behind than this.
const MAX_SLOWED_LATENCY: f32 = 3.5;
const MIN_SPEED: f32 = 0.97;
const MAX_SPEED: f32 = 1.1;
/// How much faster the stream plays for each second that it is behind the target. Together with the
/// seconds between two measurements of the latency this is low enough to not overshoot.
const GAIN: f32 = 0.1;
/// A smaller change of the speed is not worth it, since each can be heard.
const SPEED_STEP: f32 = 0.01;
/// The smallest change from the stream's own speed, which lets the latency drift by 0.2 seconds
/// before the control acts. It is more than [`SPEED_STEP`] so that what varies by itself does not
/// turn the control on and off.
const FIRST_STEP: f32 = 0.02;
const MIN_INTERVAL: Duration = Duration::from_secs(1);
/// How much of the safe latency's past is left after a second.
const MEMORY: f32 = 0.9;

/// Sets the speed of a low-latency stream by its latency and by how much of it is loaded.
///
/// Like Media3's `DefaultLivePlaybackSpeedControl`, which needs a latency that only Twitch's own
/// metadata has.
#[derive(Debug)]
pub(super) struct SpeedControl {
	speed: f32,
	changed_at: Option<Instant>,
	safe: Option<SafeLatency>,
}

/// The latency below which the stream would stop for loading. All are in seconds.
#[derive(Debug)]
struct SafeLatency {
	/// The latency that nothing loaded ahead would have now, as far as that is known.
	latest: f32,
	/// The same, or more if it was just more.
	floor: f32,
	/// How much that varies.
	deviation: f32,
	at: Instant,
}

impl SafeLatency {
	fn observe(&mut self, latency: f32, ahead: f32, now: Instant) {
		let floor = if ahead < MAYBE_FULL {
			latency - ahead
		} else {
			self.floor.min(latency - ahead)
		};
		let memory = MEMORY.powf(now.saturating_duration_since(self.at).as_secs_f32());
		let smooth = |past: f32, new: f32| past * memory + new * (1. - memory);
		self.floor = floor.max(smooth(self.floor, floor));
		self.deviation = smooth(self.deviation, (floor - self.floor).abs());
		self.latest = floor;
		self.at = now;
	}
}

impl SpeedControl {
	pub(super) fn new() -> Self {
		Self {
			speed: 1.,
			changed_at: None,
			safe: None,
		}
	}

	/// The latency that the control aims for.
	fn target(&self) -> Duration {
		let safe = self.safe.as_ref();
		let safe = safe.map_or(0., |safe| safe.floor + 3. * safe.deviation);
		Duration::from_secs_f32(safe.max(IDEAL_LATENCY))
	}

	/// The lowest latency that the stream can go to at once and then play on.
	pub(super) fn nearest(&self) -> Duration {
		let latest = self.safe.as_ref().map_or(0., |safe| safe.latest);
		let playable = latest + LOW_LATENCY_BUFFERING.for_playback.as_secs_f32();
		Duration::from_secs_f32(playable.max(IDEAL_LATENCY))
	}

	/// Adjusts to the stream, which plays on with `latency` and with `ahead` loaded. Returns the new
	/// speed if it changes.
	pub(super) fn adjust(
		&mut self, latency: Duration, ahead: Duration, now: Instant,
	) -> Option<f32> {
		let latency = latency.as_secs_f32();
		self.safe
			.get_or_insert(SafeLatency {
				latest: 0.,
				floor: 0.,
				deviation: 0.,
				at: now,
			})
			.observe(latency, ahead.as_secs_f32(), now);
		let is_settling = self
			.changed_at
			.is_some_and(|at| now.saturating_duration_since(at) < MIN_INTERVAL);
		if is_settling {
			return None;
		}
		let behind = latency - self.target().as_secs_f32();
		let slowest = if latency > MAX_SLOWED_LATENCY {
			1.
		} else {
			MIN_SPEED
		};
		let wanted = (1. + GAIN * behind).clamp(slowest, MAX_SPEED);
		let step = if self.is_adjusted() {
			SPEED_STEP
		} else {
			FIRST_STEP
		};
		if (wanted - self.speed).abs() < step {
			return None;
		}
		self.changed_at = Some(now);
		self.speed = if (wanted - 1.).abs() < SPEED_STEP {
			1.
		} else {
			wanted
		};
		Some(self.speed)
	}

	/// Returns to the stream's own speed, as the stream does not play on or its latency is not
	/// known, and gives that speed if it is a change. What the control learned about the connection
	/// stays.
	pub(super) fn suspend(&mut self) -> Option<f32> {
		self.changed_at = None;
		let was_adjusted = self.is_adjusted();
		self.speed = 1.;
		was_adjusted.then_some(1.)
	}

	fn is_adjusted(&self) -> bool {
		(self.speed - 1.).abs() >= SPEED_STEP
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	const TICK: Duration = Duration::from_millis(500);
	/// The ticks between two measurements of the latency.
	const MEASURED_EVERY: usize = 4;
	const SEGMENT: f32 = 2.;

	/// A live stream that plays under the control. All times are in seconds.
	struct Simulation {
		control: SpeedControl,
		now: Instant,
		ticks: usize,
		latency: f32,
		measured: f32,
		ahead: f32,
		is_loading: bool,
		speed: f32,
		/// The speed after each change.
		changes: Vec<f32>,
	}

	impl Simulation {
		fn new(latency: f32) -> Self {
			Self {
				control: SpeedControl::new(),
				now: Instant::now(),
				ticks: 0,
				latency,
				measured: latency,
				ahead: latency.min(LOW_LATENCY_BUFFERING.max.as_secs_f32()),
				is_loading: true,
				speed: 1.,
				changes: Vec::new(),
			}
		}

		/// Plays for `seconds` over a connection that takes `delay` to load what is broadcast, which
		/// varies by up to `jitter`, as does what the stream tells about its latency.
		fn play(&mut self, seconds: usize, delay: f32, jitter: f32) {
			// Golden ratio steps spread evenly, and unlike random numbers give each run the same.
			const STEP: f32 = 0.618_034;
			self.changes.clear();
			for _ in 0..seconds * 2 {
				self.ticks += 1;
				self.now += TICK;
				self.latency -= (self.speed - 1.) * TICK.as_secs_f32();
				self.ahead -= self.speed * TICK.as_secs_f32();
				let noise = f32::from(u16::try_from(self.ticks % 1000).unwrap()) * STEP % 1.;
				let floor = delay + jitter * noise;
				assert!(self.latency > floor, "the stream stops at {}", self.latency);
				self.load(self.latency - floor);
				if self.ticks.is_multiple_of(MEASURED_EVERY) {
					self.measured = self.latency + (noise - 0.5) * jitter / 2.;
				}
				let changed = self.control.adjust(
					Duration::from_secs_f32(self.measured),
					Duration::from_secs_f32(self.ahead),
					self.now,
				);
				if let Some(speed) = changed {
					assert!((MIN_SPEED..=MAX_SPEED).contains(&speed), "{speed}");
					self.speed = speed;
					self.changes.push(speed);
				}
			}
		}

		/// Loads up to a segment of the `available` seconds, when Media3's `DefaultLoadControl` does.
		fn load(&mut self, available: f32) {
			if self.ahead < LOW_LATENCY_BUFFERING.min.as_secs_f32() {
				self.is_loading = true;
			} else if self.ahead >= LOW_LATENCY_BUFFERING.max.as_secs_f32() {
				self.is_loading = false;
			}
			if self.is_loading {
				self.ahead += SEGMENT;
			}
			self.ahead = self.ahead.min(available);
		}

		fn assert_latency(&self, expected: f32) {
			let latency = self.latency;
			assert!((latency - expected).abs() < 0.15, "{latency} is {expected}");
		}
	}

	#[test]
	fn catches_up_with_the_live_edge_without_overshooting() {
		let mut stream = Simulation::new(5.);
		stream.play(90, 0.9, 0.);
		assert_eq!(stream.changes.first(), Some(&MAX_SPEED));
		assert_eq!(stream.changes.last(), Some(&1.));
		assert!(stream.changes.is_sorted_by(|before, after| before > after));
		stream.assert_latency(1.6);

		stream.play(600, 0.9, 0.);
		assert_eq!(stream.changes, [0.; 0]);
	}

	#[test]
	fn a_full_buffer_does_not_keep_the_stream_behind() {
		for latency in [7., 10., 20.] {
			let mut stream = Simulation::new(latency);
			stream.play(300, 0.9, 0.2);
			stream.assert_latency(1.6);
		}
	}

	#[test]
	fn can_go_to_the_live_edge_soon_after_the_connection_was_gone() {
		let mut stream = Simulation::new(1.6);
		stream.play(60, 0.9, 0.);
		stream.control.suspend();
		stream.latency = 7.;
		stream.measured = 7.;
		stream.ahead = LOW_LATENCY_BUFFERING.after_rebuffer.as_secs_f32();
		stream.play(3, 0.9, 0.);
		let nearest = stream.control.nearest().as_secs_f32();
		assert!((1.6..2.5).contains(&nearest), "{nearest}");
	}

	#[test]
	fn falls_back_from_too_close_to_the_live_edge() {
		let mut stream = Simulation::new(1.2);
		stream.play(60, 0.5, 0.);
		assert_eq!(stream.changes.first(), Some(&MIN_SPEED));
		assert_eq!(stream.changes.last(), Some(&1.));
		assert!(stream.changes.is_sorted());
		stream.assert_latency(1.6);
	}

	#[test]
	fn does_not_oscillate_on_an_uneven_connection() {
		for (delay, jitter) in [(1., 0.2), (2.2, 0.2), (1.5, 0.5)] {
			let mut stream = Simulation::new(4.5);
			stream.play(300, delay, jitter);
			let target = stream.control.target().as_secs_f32();
			assert!((IDEAL_LATENCY..=3.).contains(&target), "{target}");
			stream.assert_latency(target);

			// A single correction in ten minutes.
			stream.play(600, delay, jitter);
			assert!(stream.changes.len() <= 2, "{:?}", stream.changes);
		}
	}

	#[test]
	fn a_broadcast_with_a_high_latency_keeps_what_it_has_loaded() {
		let mut stream = Simulation::new(9.);
		stream.play(600, 5., 0.5);
		stream.assert_latency(stream.control.target().as_secs_f32());
		// Further behind than that, the control would not make it wait.
		assert!(stream.changes.iter().all(|speed| *speed >= 1.));
	}

	#[test]
	fn waits_between_two_changes() {
		let mut control = SpeedControl::new();
		let now = Instant::now();
		let mut adjust = |latency: u64, after: u64| {
			control.adjust(
				Duration::from_millis(latency),
				Duration::from_secs(1),
				now + Duration::from_millis(after),
			)
		};
		assert_eq!(adjust(1_650, 0), None);
		assert_eq!(adjust(60_000, 0), Some(MAX_SPEED));
		assert_eq!(adjust(1_600, 999), None);
	}

	#[test]
	fn returns_to_the_streams_own_speed_while_it_does_not_play_on() {
		let mut control = SpeedControl::new();
		assert_eq!(control.suspend(), None);
		let (latency, ahead) = (Duration::from_secs(4), Duration::from_secs(3));
		let now = Instant::now();
		assert!(control.adjust(latency, ahead, now).is_some());
		assert_eq!(control.suspend(), Some(1.));
		assert_eq!(control.suspend(), None);
		assert!(control.adjust(latency, ahead, now).is_some());
	}
}
