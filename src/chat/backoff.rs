use std::time::Duration;

/// How long to wait between failed attempts: 1, 2, 4, 8 and 16 seconds, then 30.
#[derive(Debug, Default)]
pub struct Backoff {
	failures: u32,
}

impl Backoff {
	const LIMIT: Duration = Duration::from_secs(30);

	pub fn next_delay(&mut self) -> Duration {
		let delay = Duration::from_secs(1) * 2_u32.pow(self.failures);
		if delay >= Self::LIMIT {
			return Self::LIMIT;
		}
		self.failures += 1;
		delay
	}

	pub const fn reset(&mut self) {
		self.failures = 0;
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn delays_double_up_to_the_limit_until_a_success() {
		let mut backoff = Backoff::default();
		let delays = [(); 8].map(|()| backoff.next_delay().as_secs());
		assert_eq!(delays, [1, 2, 4, 8, 16, 30, 30, 30]);
		backoff.reset();
		assert_eq!(backoff.next_delay().as_secs(), 1);
	}
}
