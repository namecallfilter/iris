use std::ops::RangeInclusive;

use gpui::android::{
	AccessibleElement, Bound, Drag, DragEnded, DrivenElement, DrivenValue, KeyboardAvoidingElement,
	RangeAction, Role, SafeAreaElement, Sides,
};
use gpui::components::Theme;
use gpui::prelude::*;
use gpui::{Axis, Div, Entity, Pixels, ReadGlobal, Stateful, Subscription, Window, div, px};

use super::chat_side::ChatSide;
use crate::settings::PreferencesStore;
use crate::ui::color_scheme;

/// The room that the video keeps, if the window has it.
const VIDEO_MIN: Pixels = px(320.);
/// How wide the handle is, as far over the video as over the chat.
const HANDLE: Pixels = px(24.);
/// How wide the line is that the handle shows at the edge while the finger holds it.
const EDGE: Pixels = px(2.);
/// How far a step of an accessibility service moves the handle.
const STEP: f32 = 24.;

/// The chat beside a landscape video. The user drags the handle between the two, and the part of the
/// window that they leave the chat is kept in the preferences.
pub(super) struct ChatDrawer {
	preferences: Entity<PreferencesStore>,
	chat: Option<Entity<ChatSide>>,
	/// How wide the chat is, in dp, which the finger moves.
	width: Entity<DrivenValue>,
	/// How far the line at the edge is shown, which is all the way while the finger holds the
	/// handle.
	held: Entity<DrivenValue>,
	/// The window's width, and the part of it that the user chose, that `width` was last put for.
	fitted: (Pixels, Option<f32>),
	_subscriptions: [Subscription; 2],
}

impl ChatDrawer {
	pub fn new(preferences: Entity<PreferencesStore>, cx: &mut Context<Self>) -> Self {
		let width = cx.new(|cx| DrivenValue::free(0., cx));
		let held = cx.new(|cx| {
			let fade = Theme::global(cx).motion.fast_effects;
			DrivenValue::pressed(fade, fade, cx)
		});
		Self {
			chat: None,
			fitted: (px(0.), None),
			_subscriptions: [
				cx.subscribe(&width, |this, _, ended: &DragEnded, cx| {
					this.keep(ended.number(), cx);
				}),
				cx.observe(&preferences, |_, _, cx| cx.notify()),
			],
			preferences,
			width,
			held,
		}
	}

	pub fn set_chat(&mut self, chat: Option<Entity<ChatSide>>, cx: &mut Context<Self>) {
		self.chat = chat;
		cx.notify();
	}

	fn fit(&mut self, window: &Window, cx: &mut Context<Self>) {
		let window_width = window.viewport_size().width;
		let preferences = self.preferences.read(cx).preferences();
		let part = preferences.playback.landscape_chat_width;
		if self.fitted != (window_width, part) {
			self.fitted = (window_width, part);
			let width = chat_width(window_width, part).as_f32();
			self.width.update(cx, |value, cx| value.set(width, cx));
		}
	}

	fn keep(&self, width: f32, cx: &mut Context<Self>) {
		let (window_width, _) = self.fitted;
		let (least, most) = limits(window_width).into_inner();
		let width = width.clamp(least.as_f32(), most.as_f32());
		self.preferences.update(cx, |preferences, cx| {
			preferences.update(
				|changed| {
					changed.playback.landscape_chat_width = Some(width / window_width.as_f32());
				},
				cx,
			);
		});
	}

	fn handle(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
		let scheme = color_scheme(window, cx);
		let (least, most) = limits(self.fitted.0).into_inner();
		let range = least.as_f32()..=most.as_f32();
		let width = self.width.read(cx).number();
		let asked = cx.listener(move |this, action: &RangeAction, _, cx| match action {
			RangeAction::Set(width) => this.keep(*width, cx),
			RangeAction::Increment => this.keep(width + STEP, cx),
			RangeAction::Decrement => this.keep(width - STEP, cx),
			_ => {}
		});
		div()
			.id("chat-handle")
			.test_tag("chat-handle")
			.absolute()
			.top_0()
			.bottom_0()
			.left_0()
			.flex()
			.justify_center()
			.w(HANDLE)
			.when(least < most, |handle| {
				let drag = Drag::new(Axis::Horizontal, &self.width)
					.bounds(range.clone())
					.travel(least - most)
					.presses(&self.held);
				handle.presses(&self.held).drag(drag).on_range_action(asked)
			})
			.accessibility(|handle| {
				handle
					.role(Role::Slider)
					.label("Width of the chat")
					.range(range, width)
					.disabled(least >= most)
			})
			.child(
				div()
					.w(EDGE)
					.h_full()
					.bg(scheme.primary)
					.bind(&self.held, Bound::opacity([(0., 0.), (1., 1.)])),
			)
	}
}

/// How narrow and how wide the chat can be in a window that is `window_width` wide.
fn limits(window_width: Pixels) -> RangeInclusive<Pixels> {
	let most = (window_width - VIDEO_MIN)
		.min(window_width * 0.6)
		.clamp(px(0.), px(480.));
	px(220.).min(most)..=most
}

/// How wide the chat is in a window that is `window_width` wide, of which the user left it `part`.
fn chat_width(window_width: Pixels, part: Option<f32>) -> Pixels {
	let width = part.map_or_else(
		|| (window_width * 0.36).clamp(px(280.), px(360.)),
		|part| window_width * part,
	);
	let (least, most) = limits(window_width).into_inner();
	width.clamp(least, most)
}

impl Render for ChatDrawer {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		self.fit(window, cx);
		let (least, most) = limits(self.fitted.0).into_inner();
		let drawer = div().flex_none().h_full();
		let drawer = if least < most {
			let widths = [least, most].map(|width| (width.as_f32(), width));
			drawer.bind(&self.width, Bound::width(widths))
		} else {
			drawer.w(most)
		};
		// Android gives a view no touch outside its parent, so the drawer reaches under the half of
		// the handle that is over the video, without taking that room from the video.
		div()
			.relative()
			.flex()
			.flex_none()
			.h_full()
			.ml(-HANDLE / 2.)
			.pl(HANDLE / 2.)
			.child(
				drawer.bg(color_scheme(window, cx).background).child(
					div()
						.size_full()
						.safe_area_padding_at(Sides::RIGHT | Sides::TOP | Sides::BOTTOM)
						.avoid_keyboard()
						.children(self.chat.clone()),
				),
			)
			.child(self.handle(window, cx))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_chat_leaves_the_video_its_room() {
		for (window, part, width) in [
			(800., None, 288.),
			(640., None, 280.),
			(1600., None, 360.),
			(800., Some(0.5), 400.),
			(800., Some(0.9), 480.),
			(800., Some(0.1), 220.),
			(600., Some(0.9), 280.),
			(400., Some(0.5), 80.),
			(300., None, 0.),
		] {
			assert_eq!(
				chat_width(px(window), part),
				px(width),
				"{part:?} of {window}"
			);
		}
	}
}
