use std::time::{Duration, SystemTime};

use gpui::android::{ContextExt, WindowExt};
use gpui::{App, Context, Subscription, Task, Window};

/// Renders the view that is being rendered again at each whole second after `since` while the
/// Activity that shows the window is started, and once as it starts again.
pub fn tick_each_second(since: SystemTime, window: &mut Window, cx: &mut App) {
	window.use_keyed_state("tick", cx, |window, cx| Ticks::new(since, window, cx));
}

/// What notifies at each whole second after `since` while the Activity that shows the window is
/// started, and once as it starts again.
struct Ticks {
	since: SystemTime,
	ticking: Option<Task<()>>,
	_start: Subscription,
}

impl Ticks {
	fn new(since: SystemTime, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let mut ticks = Self {
			since,
			ticking: None,
			_start: cx.observe_activity_start(window, |ticks, window, cx| {
				let started = window.is_activity_started();
				ticks.tick_while(started, cx);
				if started {
					cx.notify();
				}
			}),
		};
		ticks.tick_while(window.is_activity_started(), cx);
		ticks
	}

	fn tick_while(&mut self, started: bool, cx: &mut Context<Self>) {
		const SECOND: Duration = Duration::from_secs(1);
		let since = self.since;
		self.ticking = started.then(|| {
			cx.spawn(async move |ticks, cx| {
				loop {
					let elapsed = SystemTime::now().duration_since(since).unwrap_or_default();
					let into_second = Duration::from_nanos(elapsed.subsec_nanos().into());
					(cx.background_executor())
						.timer(SECOND.saturating_sub(into_second))
						.await;
					// The ticks end with the view that they are for.
					if ticks.update(cx, |_, cx| cx.notify()).is_err() {
						return;
					}
				}
			})
		});
	}
}
