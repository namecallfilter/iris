use gpui::android::{AccessibleElement, LiveRegion};
use gpui::components::{ColorScheme, IconButton};
use gpui::material_symbols::{CLOSE, EXPAND_LESS, EXPAND_MORE, GROUPS, PUSH_PIN};
use gpui::prelude::*;
use gpui::{
	App, ClickEvent, Div, FontWeight, HighlightStyle, SharedString, Stateful, Window, div, px,
};

use super::super::live::{Raid, RaidPhase};
use super::super::source::PinnedMessage;
use super::handlers::Handlers;
use super::message_row::MessageLook;
use super::notice_text::{counted, display_name, sender_name};
use super::rich_text::{RichText, Target};
use crate::ui::{AvatarRing, Highlight, highlight_card, spacing};

/// A message that stays above the chat, whole if it `is_expanded`.
pub fn pin_highlight(
	look: &MessageLook<'_>, pin: &PinnedMessage, is_expanded: bool,
	on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
	on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Highlight {
	let title = pin.pinned_by.as_ref().map_or_else(
		|| "Pinned message".to_owned(),
		|chatter| format!("Pinned by {}", display_name(chatter)),
	);
	let message = &pin.message;
	let preview = || {
		look.restriction(message).unwrap_or_else(|| {
			let prefix = format!("{}: ", sender_name(message));
			look.preview("pinned", &prefix, message.reply.as_ref(), &message.body)
		})
	};
	let content = if is_expanded {
		look.row(message).px(px(0.)).into_any_element()
	} else {
		preview()
	};
	let (label, icon) = if is_expanded {
		("Show less of the pinned message", EXPAND_LESS)
	} else {
		("Show the whole pinned message", EXPAND_MORE)
	};
	let card = banner("pin", &look.scheme)
		.items_start()
		.child(
			div()
				.flex()
				.flex_col()
				.flex_1()
				.min_w(px(0.))
				.gap(spacing::XS)
				.py(spacing::MD)
				.child(look.marked(PUSH_PIN.svg_filled(), look.label(&title)))
				.child(content),
		)
		.child(IconButton::standard("toggle-pin", label, icon.svg()).on_click(on_toggle))
		.child(
			IconButton::standard("close-pin", "Hide the pinned message", CLOSE.svg())
				.on_click(on_close),
		);
	Highlight {
		key: format!("pin-{}", pin.id).into(),
		since: None,
		icon: PUSH_PIN,
		title: title.into(),
		detail: preview(),
		card: card.into_any_element(),
	}
}

/// Says where the viewers of `channel` are sent.
pub fn raid_highlight(
	scheme: &ColorScheme, channel: &str, raid: &Raid, handlers: &Handlers,
	on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Highlight {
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
	let detail = match raid.phase {
		RaidPhase::Gathering => format!("Starting soon · {viewers}"),
		RaidPhase::Going { .. } => format!("Started · {viewers}"),
	};
	let title = format!("Raid on {target}").into();
	let image_url = raid.target_image_url.clone().map(SharedString::from);
	let card = banner("raid", scheme)
		.items_center()
		.child(AvatarRing::new(raid.target.display_name.clone(), px(36.)).image_url(image_url))
		.child(
			div()
				.flex_1()
				.min_w(px(0.))
				.py(spacing::MD)
				.child(text.into_element("raid-text", handlers)),
		)
		.child(IconButton::standard("close-raid", "Hide the raid", CLOSE.svg()).on_click(on_close));
	Highlight {
		key: format!("raid-{}", raid.id).into(),
		since: None,
		icon: GROUPS,
		title,
		detail: detail.into_any_element(),
		card: card.into_any_element(),
	}
}

fn banner(id: &'static str, scheme: &ColorScheme) -> Stateful<Div> {
	highlight_card(id, scheme)
		.flex()
		.gap(spacing::SM)
		.pl(spacing::MD)
		.accessibility(|banner| banner.live_region(LiveRegion::Polite))
}
