use std::rc::Rc;

use gpui::components::{ColorScheme, IconButton};
use gpui::material_symbols::{CLOSE, EXPAND_LESS, EXPAND_MORE};
use gpui::native::{AccessibleElement, LiveRegion};
use gpui::prelude::*;
use gpui::{
	App, ClickEvent, Div, FontWeight, HighlightStyle, SharedString, Stateful, Window, div, px, svg,
};

use super::super::live::{Raid, RaidPhase};
use super::super::source::PinnedMessage;
use super::handlers::Handlers;
use super::message_row::MessageLook;
use super::notice_text::{counted, display_name, sender_name};
use super::rich_text::{RichText, Target};
use crate::ui::{AvatarRing, radius, spacing};

/// A message that stays above the chat, whole if it `is_expanded`.
pub fn pin_banner(
	look: &MessageLook<'_>, pin: &PinnedMessage, is_expanded: bool,
	on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
	on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
	let title = pin.pinned_by.as_ref().map_or_else(
		|| "Pinned message".to_owned(),
		|chatter| format!("Pinned by {}", display_name(chatter)),
	);
	let message = &pin.message;
	let content = if is_expanded {
		look.row(message).px(px(0.)).into_any_element()
	} else {
		look.restriction(message).unwrap_or_else(|| {
			let prefix = format!("{}: ", sender_name(message));
			look.preview("pinned", &prefix, message.reply.as_ref(), &message.body)
		})
	};
	let (label, icon) = if is_expanded {
		("Show less of the pinned message", EXPAND_LESS)
	} else {
		("Show the whole pinned message", EXPAND_MORE)
	};
	banner("pin", &look.scheme)
		.items_start()
		.child(
			div()
				.flex()
				.flex_col()
				.flex_1()
				.min_w(px(0.))
				.py(spacing::SM)
				.child(look.marked(
					svg().data(include_bytes!("icons/push_pin.svg")),
					look.label(&title),
				))
				.child(content),
		)
		.child(IconButton::standard("toggle-pin", label, icon.svg()).on_click(on_toggle))
		.child(
			IconButton::standard("close-pin", "Hide the pinned message", CLOSE.svg())
				.on_click(on_close),
		)
}

/// Says where the viewers of `channel` are sent.
pub fn raid_banner(
	scheme: &Rc<ColorScheme>, channel: &str, raid: &Raid, handlers: &Handlers,
	on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
	let target = display_name(&raid.target);
	let mut text = RichText::default();
	text.push(match raid.phase {
		RaidPhase::Gathering => channel,
		RaidPhase::Going { .. } => "The raid on ",
	});
	if raid.phase == RaidPhase::Gathering {
		text.push(" is raiding ");
	}
	let name = HighlightStyle {
		font_weight: Some(FontWeight::BOLD),
		..HighlightStyle::default()
	};
	text.push_target(&target, name, Target::User(raid.target.login.clone()));
	let viewers = counted(raid.viewer_count, "viewer");
	text.push(&match raid.phase {
		RaidPhase::Gathering => format!(" with {viewers}."),
		RaidPhase::Going { .. } => format!(" has started with {viewers}."),
	});
	let image_url = raid.target_image_url.clone().map(SharedString::from);
	banner("raid", scheme)
		.items_center()
		.child(AvatarRing::new(target, px(36.)).image_url(image_url))
		.child(
			div()
				.flex_1()
				.min_w(px(0.))
				.py(spacing::SM)
				.child(text.into_element("raid-text", handlers)),
		)
		.child(IconButton::standard("close-raid", "Hide the raid", CLOSE.svg()).on_click(on_close))
}

fn banner(id: &'static str, scheme: &ColorScheme) -> Stateful<Div> {
	div()
		.id(id)
		.test_tag(id)
		.flex()
		.gap(spacing::SM)
		.mx(spacing::SM)
		.mt(spacing::SM)
		.pl(spacing::MD)
		.rounded(radius::LG)
		.bg(scheme.surface_container)
		.text_color(scheme.on_surface)
		.accessibility(|banner| banner.live_region(LiveRegion::Polite))
}
