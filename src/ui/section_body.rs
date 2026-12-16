//! What a section shows while it loads, when it has nothing, and when it did not load.

use gpui::components::{CircularProgressIndicator, TypeStyleExt};
use gpui::native::{AccessibleElement, LiveRegion};
use gpui::prelude::*;
use gpui::{AnyElement, App, Hsla, SharedString, Window, div, px};

use super::{color_scheme, radius, spacing, typography};

/// How the last load of a section's content went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadState {
	/// The content is loading, for the first time or again.
	Loading,
	/// The content is all there is.
	Loaded,
	/// The content did not load, for the reason that this message gives the user.
	Failed(SharedString),
}

/// The part of a section under its header: its content, or what is shown in its place.
///
/// | state | without content | with content |
/// | --- | --- | --- |
/// | [`Loading`](LoadState::Loading) | the skeleton | the content, then a spinner |
/// | [`Loaded`](LoadState::Loaded) | the empty message | the content |
/// | [`Failed`](LoadState::Failed) | an [`ErrorBanner`] | an [`ErrorBanner`], then the content |
#[derive(Debug, IntoElement)]
#[must_use]
pub struct SectionBody {
	state: LoadState,
	skeleton: AnyElement,
	empty_message: SharedString,
	content: Option<AnyElement>,
}

impl SectionBody {
	/// A section in `state` with no content, which shows `skeleton` while it loads and
	/// `empty_message` if it turns out to have none.
	pub fn new(
		state: LoadState, skeleton: impl IntoElement, empty_message: impl Into<SharedString>,
	) -> Self {
		Self {
			state,
			skeleton: skeleton.into_any_element(),
			empty_message: empty_message.into(),
			content: None,
		}
	}

	/// The content that the section has, if it has any, which stays while it loads again.
	pub fn content(mut self, content: Option<impl IntoElement>) -> Self {
		self.content = content.map(IntoElement::into_any_element);
		self
	}
}

impl RenderOnce for SectionBody {
	fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
		let body = div().flex().flex_col();
		match (self.state, self.content) {
			(LoadState::Loading, None) => body.child(
				div()
					.id("loading")
					.accessibility(|skeleton| skeleton.label("Loading"))
					.child(self.skeleton),
			),
			(LoadState::Loading, Some(content)) => body.child(content).child(
				div().flex().justify_center().p(spacing::LG).child(
					CircularProgressIndicator::indeterminate("loading-more", "Loading")
						.size(px(22.)),
				),
			),
			(LoadState::Loaded, None) => body.child(EmptyMessage::new(self.empty_message)),
			(LoadState::Loaded, Some(content)) => body.child(content),
			(LoadState::Failed(message), content) => body
				.gap(spacing::MD)
				.child(ErrorBanner::new(message))
				.children(content),
		}
	}
}

/// A line that says why there is nothing to show.
#[derive(Debug, IntoElement)]
#[must_use]
pub struct EmptyMessage(SharedString);

impl EmptyMessage {
	/// A line that says `message`.
	pub fn new(message: impl Into<SharedString>) -> Self {
		Self(message.into())
	}
}

impl RenderOnce for EmptyMessage {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		div()
			.w_full()
			.py(spacing::LG)
			.type_style(typography::STATUS)
			.text_center()
			.text_color(Hsla::from(scheme.on_surface).alpha(0.58))
			.child(self.0)
	}
}

/// A panel that says what went wrong, which accessibility services read as it comes.
#[derive(Debug, IntoElement)]
#[must_use]
pub struct ErrorBanner(SharedString);

impl ErrorBanner {
	/// A panel that says `message`.
	pub fn new(message: impl Into<SharedString>) -> Self {
		Self(message.into())
	}
}

impl RenderOnce for ErrorBanner {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		div()
			.w_full()
			.p(spacing::MD)
			.rounded(radius::MD)
			.bg(scheme.error_container.alpha(0.72))
			.type_style(typography::STATUS)
			.text_color(scheme.on_error_container)
			.accessibility(|banner| banner.live_region(LiveRegion::Polite))
			.child(self.0)
	}
}
