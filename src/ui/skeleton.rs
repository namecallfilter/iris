//! The placeholder of content that is loading.

use std::time::Duration;

use gpui::android::{Bound, DrivenElement, DrivenValue, Repeat};
use gpui::prelude::*;
use gpui::{
	App, Entity, Global, Hsla, Refineable, StyleRefinement, Window, div, linear_color_stop,
	linear_gradient, relative,
};

use super::{color_scheme, radius};

const PERIOD: Duration = Duration::from_millis(1200);

/// A block that stands in for a piece of content while it loads, and that a light sweeps across.
///
/// The app's style sizes it. Every skeleton sweeps in step, and none does while the system's
/// animations are off.
#[derive(Debug, Default, IntoElement)]
#[must_use]
pub struct Skeleton {
	style: StyleRefinement,
}

impl Skeleton {
	/// A block with the corners of a thumbnail, unless the app's style gives it others.
	pub fn new() -> Self {
		Self::default()
	}
}

impl Styled for Skeleton {
	fn style(&mut self) -> &mut StyleRefinement {
		&mut self.style
	}
}

impl RenderOnce for Skeleton {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let light = Hsla::from(scheme.on_surface).alpha(0.1);
		let half = |from: Hsla, to: Hsla| {
			div().h_full().flex_1().bg(linear_gradient(
				90.,
				linear_color_stop(from, 0.),
				linear_color_stop(to, 1.),
			))
		};
		let sweep = Bound::translate_x([(0., relative(-1.)), (1., relative(1.))]);
		let mut block = div()
			.rounded(radius::SM)
			.bg(scheme.surface_container_highest.alpha(0.72))
			.overflow_hidden()
			.child(
				div()
					.flex()
					.size_full()
					.bind(&shimmer(cx), sweep)
					.child(half(light.alpha(0.), light))
					.child(half(light, light.alpha(0.))),
			);
		block.style().refine(&self.style);
		block
	}
}

struct Shimmer(Entity<DrivenValue>);

impl Global for Shimmer {}

fn shimmer(cx: &mut App) -> Entity<DrivenValue> {
	if let Some(shimmer) = cx.try_global::<Shimmer>() {
		return shimmer.0.clone();
	}
	let value = cx.new(|cx| DrivenValue::looping(PERIOD, Repeat::Restart, cx));
	cx.set_global(Shimmer(value.clone()));
	value
}
