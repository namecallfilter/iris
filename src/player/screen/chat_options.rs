//! The options of a chat, which the button beside where the user writes opens.

use std::rc::Rc;

use gpui::android::{Accessibility, AccessibleElement, RippleElement, Role};
use gpui::components::{ModalBottomSheet, SheetState, Theme, TypeStyleExt};
use gpui::material_symbols::{CACHED, CHAT, GROUP, MONITOR, REFRESH, RULE, SETTINGS, Symbol};
use gpui::prelude::*;
use gpui::{App, Entity, Hsla, ReadGlobal, Window, div, px};

use crate::chat::StatusChip;
use crate::ui::{color_scheme, radius, spacing};

/// What the user can do from the options of a chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChatOption {
	ToggleChatOnly,
	RefreshAssets,
	Reconnect,
	Chatters,
	Rules,
	Settings,
}

/// What the option for the video does, as the player shows it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum VideoOption {
	/// Has the chat take the screen while the video waits.
	#[default]
	ChatOnly,
	/// Shows the video in place of a chat that has the screen.
	ShowVideo,
	/// Has no video to show in place of a chat that has the screen, as the stream ended.
	NoVideo,
}

/// What the options of a chat offer.
pub(super) struct ChatOptions {
	pub video: VideoOption,
	/// What only a live chat has.
	pub live: Option<LiveOptions>,
}

pub(super) struct LiveOptions {
	/// The room modes, and how far behind the broadcast the chat waits for the video.
	pub chips: Vec<StatusChip>,
	/// Whether the chat can connect anew, as it is available.
	pub can_reconnect: bool,
	/// Whether the chat has rules to read again.
	pub has_rules: bool,
}

/// An option as the sheet shows it.
struct Row {
	option: ChatOption,
	label: &'static str,
	icon: Symbol,
	is_enabled: bool,
}

impl ChatOptions {
	fn rows(&self) -> Vec<Row> {
		let row = |option, label, icon, is_enabled| Row {
			option,
			label,
			icon,
			is_enabled,
		};
		let toggle = ChatOption::ToggleChatOnly;
		let video = match self.video {
			VideoOption::ChatOnly => row(toggle, "Chat only", CHAT, true),
			VideoOption::ShowVideo => row(toggle, "Show video", MONITOR, true),
			VideoOption::NoVideo => row(toggle, "Show video", MONITOR, false),
		};
		let refresh = "Refresh emotes and badges";
		let mut rows = vec![video, row(ChatOption::RefreshAssets, refresh, CACHED, true)];
		if let Some(live) = &self.live {
			rows.push(row(
				ChatOption::Reconnect,
				"Reconnect",
				REFRESH,
				live.can_reconnect,
			));
			rows.push(row(ChatOption::Chatters, "Chatters", GROUP, true));
			if live.has_rules {
				rows.push(row(ChatOption::Rules, "Chat rules", RULE, true));
			}
		}
		rows.push(row(ChatOption::Settings, "Settings", SETTINGS, true));
		rows
	}
}

/// A sheet with what holds a chat back over what the user can do with it, which calls `on_pick`
/// with what the user picks.
pub(super) fn chat_options_sheet(
	state: &Entity<SheetState>, options: &ChatOptions,
	on_pick: impl Fn(ChatOption, &mut Window, &mut App) + 'static,
	on_dismiss: impl Fn(&mut Window, &mut App) + 'static, window: &Window, cx: &App,
) -> ModalBottomSheet {
	let scheme = color_scheme(window, cx);
	let body_large = Theme::global(cx).typography.body_large;
	let on_pick = Rc::new(on_pick);
	let chips = options.live.as_ref().map_or(&[][..], |live| &live.chips);
	let modes = (!chips.is_empty()).then(|| {
		div()
			.test_tag("chat-options-modes")
			.flex()
			.flex_wrap()
			.gap(spacing::SM)
			.px(spacing::SM)
			.pb(spacing::MD)
			.children(chips.iter().map(|chip| chip.render(window, cx)))
	});
	let rows = options.rows().into_iter().map(
		|Row {
		     option,
		     label,
		     icon,
		     is_enabled,
		 }| {
			let on_pick = Rc::clone(&on_pick);
			div()
				.id(label)
				.flex()
				.items_center()
				.gap(spacing::LG)
				.min_h(px(56.))
				.px(spacing::XL)
				.rounded(radius::MD)
				.bg(scheme.surface_container_low)
				.type_style(body_large)
				.text_color(scheme.on_surface)
				.when(!is_enabled, |row| row.opacity(0.38))
				.accessibility(|row| row.role(Role::Button).disabled(!is_enabled))
				.when(is_enabled, |row| {
					row.ripple(Hsla::from(scheme.on_surface).alpha(0.1))
						.on_click(move |_, window, cx| on_pick(option, window, cx))
				})
				.child(
					div()
						.flex_none()
						.accessibility(Accessibility::hidden)
						.child(
							icon.svg()
								.size(px(24.))
								.text_color(scheme.on_surface_variant),
						),
				)
				.child(div().flex_1().min_w_0().child(label))
		},
	);
	ModalBottomSheet::new(state, move |_, window, cx| on_dismiss(window, cx))
		.pane_title("Chat options")
		.child(
			div()
				.id("chat-options")
				.test_tag("chat-options")
				.min_h_0()
				.overflow_y_scroll()
				.child(
					div()
						.flex()
						.flex_col()
						.gap(spacing::XS)
						.px(spacing::LG)
						.pb(spacing::LG)
						.children(modes)
						.children(rows),
				),
		)
}
