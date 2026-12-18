//! What a section shows while it loads, when it has nothing, and when it did not load.

use gpui::android::{AccessibleElement, LiveRegion};
use gpui::components::{LoadingIndicator, TypeStyleExt};
use gpui::material_symbols::ERROR;
use gpui::prelude::*;
use gpui::{AnyElement, App, Div, ElementId, SharedString, Window, div, px};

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
/// | [`Loading`](LoadState::Loading) | the skeleton | the content, then a [`loading_row`] |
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
			(LoadState::Loading, Some(content)) => body
				.child(content)
				.child(loading_row("loading-more", "Loading")),
			(LoadState::Loaded, None) => body.child(EmptyMessage::new(self.empty_message)),
			(LoadState::Loaded, Some(content)) => body.child(content),
			(LoadState::Failed(message), content) => body
				.gap(spacing::MD)
				.child(ErrorBanner::new(message))
				.children(content),
		}
	}
}

/// Material's expressive loading indicator, which morphs from shape to shape, in the middle of a
/// row as wide as its parent, as at the end of a list that loads more. Accessibility services read
/// `label`, and its `id` keeps its motion.
pub fn loading_row(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Div {
	div()
		.flex()
		.justify_center()
		.w_full()
		.py(spacing::MD)
		.child(LoadingIndicator::indeterminate(id, label))
}

/// A panel that says why there is nothing to show.
#[derive(Debug, IntoElement)]
#[must_use]
pub struct EmptyMessage(SharedString);

impl EmptyMessage {
	/// A panel that says `message`.
	pub fn new(message: impl Into<SharedString>) -> Self {
		Self(message.into())
	}
}

impl RenderOnce for EmptyMessage {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		div()
			.w_full()
			.p(spacing::XL)
			.rounded(radius::LG)
			.bg(scheme.surface_container_low)
			.type_style(typography::STATUS)
			.text_center()
			.text_color(scheme.on_surface_variant)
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
			.flex()
			.items_start()
			.gap(spacing::MD)
			.w_full()
			.px(spacing::LG)
			.py(spacing::MD)
			.rounded(radius::LG)
			.bg(scheme.error_container)
			.type_style(typography::STATUS)
			.text_color(scheme.on_error_container)
			.accessibility(|banner| banner.live_region(LiveRegion::Polite))
			.child(
				ERROR
					.svg()
					.flex_none()
					.size(px(20.))
					.text_color(scheme.on_error_container),
			)
			.child(div().flex_1().min_w_0().child(self.0))
	}
}
