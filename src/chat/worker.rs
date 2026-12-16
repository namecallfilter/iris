//! The threads that chats run on.

use std::convert::Infallible;
use std::{io, thread};

use tokio::runtime::Builder;
use tokio::select;
use tokio::sync::oneshot;

/// Ends the work that it belongs to when it is dropped.
pub struct StopOnDrop(
	#[expect(dead_code, reason = "held only to be dropped")] oneshot::Sender<Infallible>,
);

/// Makes `work` end early once the returned guard is dropped. That drops everything `work` owns,
/// such as its connections.
pub fn stoppable(
	work: impl Future<Output = ()> + Send + 'static,
) -> (StopOnDrop, impl Future<Output = ()> + Send + 'static) {
	let (stop, stopped) = oneshot::channel();
	let work = async move {
		select! {
			biased;
			_ = stopped => {}
			() = work => {}
		}
	};
	(StopOnDrop(stop), work)
}

/// Runs `work` on a new thread.
pub fn spawn(name: &str, work: impl Future<Output = ()> + Send + 'static) -> io::Result<()> {
	let runtime = Builder::new_current_thread().enable_all().build()?;
	thread::Builder::new()
		.name(name.to_owned())
		.spawn(move || {
			runtime.block_on(work);
			// Doesn't wait for a lookup of a host name, which can't be cancelled.
			runtime.shutdown_background();
		})?;
	Ok(())
}

#[cfg(test)]
mod tests {
	use std::future::pending;
	use std::sync::mpsc;
	use std::time::Duration;

	use super::*;

	#[test]
	fn dropping_the_guard_ends_the_thread() {
		let (held, dropped) = mpsc::channel::<Infallible>();
		let (guard, work) = stoppable(async move {
			pending::<()>().await;
			drop(held);
		});
		spawn("worker-test", work).unwrap();
		let limit = Duration::from_millis(50);
		assert_eq!(
			dropped.recv_timeout(limit),
			Err(mpsc::RecvTimeoutError::Timeout)
		);
		drop(guard);
		let limit = Duration::from_secs(10);
		assert_eq!(
			dropped.recv_timeout(limit),
			Err(mpsc::RecvTimeoutError::Disconnected)
		);
	}
}
