use gpui::components::{IconButton, TypeStyleExt};
use gpui::material_symbols::{CLOSE, PAUSE, PLAY_ARROW};
use gpui::native::{AccessibleElement, Role, WindowExt};
use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, Entity, Pixels, Window, div, px};

use super::watching::Show;
use crate::player::{PlayerController, PlayerState};
use crate::ui::{color_scheme, spacing, typography};

/// How high the docked bar of a player is at least.
const BAR: Pixels = px(64.);

/// How high the docked bar of a player is: high enough for both lines of what it has beside the
/// video at the window's font scale.
pub(super) fn bar_height(window: &Window) -> Pixels {
	let lines = typography::CARD_NAME.line_height + typography::CARD_DETAIL.line_height;
	BAR.max(lines * window.font_scale() + spacing::LG)
}

/// What the docked bar of a player has beside the video, from left to right.
pub(super) fn mini_player(
	show: &Show, player: &Entity<PlayerController>,
	on_expand: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
	on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static, window: &Window, cx: &App,
) -> [AnyElement; 3] {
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
		.accessibility(|details| details.role(Role::Button).click_label("Expand player"))
		.on_click(on_expand)
		.child(
			div()
				.type_style(typography::CARD_NAME)
				.truncate()
				.child(show.title()),
		)
		.children(name.map(|name| {
			div()
				.type_style(typography::CARD_DETAIL)
				.text_color(color_scheme(window, cx).on_surface_variant)
				.truncate()
				.child(name)
		}));
	let plays = matches!(
		player.read(cx).state(cx),
		Some(PlayerState::Playing | PlayerState::Buffering)
	);
	let (label, icon) = if plays {
		("Pause", PAUSE)
	} else {
		("Play", PLAY_ARROW)
	};
	let player = player.clone();
	let play = IconButton::standard("mini-play", label, icon.filled())
		.on_click(move |_, _, cx| player.update(cx, PlayerController::toggle_playing));
	let close = IconButton::standard("mini-close", "Close player", CLOSE.svg()).on_click(on_close);
	[
		details.into_any_element(),
		play.into_any_element(),
		close.into_any_element(),
	]
}
