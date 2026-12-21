use gpui::android::{AccessibleElement, Role, WindowExt};
use gpui::components::{ColorScheme, IconButton, TypeStyleExt};
use gpui::material_symbols::{CLOSE, PAUSE, PLAY_ARROW};
use gpui::prelude::*;
use gpui::{App, Bounds, ClickEvent, Div, Entity, Pixels, Window, black, div, point, px, size};

use super::watching::Show;
use crate::player::{PlayerController, PlayerState};
use crate::ui::{radius, spacing, typography};

/// How wide a video is for its height.
pub(super) const VIDEO_ASPECT: f32 = 16. / 9.;
/// How high the video of the docked player is at least.
const VIDEO: Pixels = px(56.);
/// The space between the edges of the docked player's card and what it holds.
const PADDING: Pixels = spacing::SM;

/// How high the card of the docked player is: high enough for both lines of what it has beside the
/// video at the window's font scale.
pub(super) fn bar_height(window: &Window) -> Pixels {
	let lines = typography::CARD_NAME.line_height + typography::CARD_DETAIL.line_height;
	VIDEO.max(lines * window.font_scale()) + PADDING * 2.
}

/// Where the video is in the card of the docked player, which is at `card`.
pub(super) fn video_in(card: Bounds<Pixels>) -> Bounds<Pixels> {
	let height = card.size.height - PADDING * 2.;
	let origin = card.origin + point(PADDING, PADDING);
	Bounds::new(origin, size(height * VIDEO_ASPECT, height))
}

/// The card of the docked player, which leaves a dark frame for the video at its start. It does
/// nothing yet unless it `takes_taps`.
pub(super) fn mini_player(
	show: &Show, player: &Entity<PlayerController>, state: Option<PlayerState>, takes_taps: bool,
	on_expand: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
	on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static, scheme: &ColorScheme,
) -> Div {
	let name = show.channel().map(|channel| channel.name().clone());
	let details = div()
		.id("expand")
		.test_tag("mini-player")
		.flex()
		.flex_col()
		.flex_1()
		.min_w_0()
		.h_full()
		.justify_center()
		.px(spacing::MD)
		.when(takes_taps, |details| {
			details
				.accessibility(|details| details.role(Role::Button).click_label("Expand player"))
				.on_click(on_expand)
		})
		.child(
			div()
				.type_style(typography::CARD_NAME)
				.text_color(scheme.on_surface)
				.truncate()
				.child(show.title()),
		)
		.children(name.map(|name| {
			div()
				.type_style(typography::CARD_DETAIL)
				.text_color(scheme.on_surface_variant)
				.truncate()
				.child(name)
		}));
	let plays = matches!(state, Some(PlayerState::Playing | PlayerState::Buffering));
	let (label, icon) = if plays {
		("Pause", PAUSE)
	} else {
		("Play", PLAY_ARROW)
	};
	let player = player.clone();
	let play = IconButton::tonal("mini-play", label, icon.svg_filled());
	let close = IconButton::standard("mini-close", "Close player", CLOSE.svg());
	let (play, close) = if takes_taps {
		let toggle = move |_: &_, _: &mut _, cx: &mut App| {
			player.update(cx, PlayerController::toggle_playing);
		};
		(play.on_click(toggle), close.on_click(on_close))
	} else {
		(play, close)
	};
	let frame = div()
		.test_tag("mini-player-video")
		.flex_none()
		.h_full()
		.aspect_ratio(VIDEO_ASPECT)
		.rounded(radius::SM)
		.bg(black());
	div()
		.flex()
		.items_center()
		.p(PADDING)
		.pr(spacing::XS)
		.rounded(radius::LG)
		.bg(scheme.surface_container_high)
		.shadow_md()
		.child(frame)
		.child(details)
		.child(play)
		.child(close)
}
