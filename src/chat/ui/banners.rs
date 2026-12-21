use gpui::components::TypeStyleExt;
use gpui::material_symbols::PUSH_PIN;
use gpui::prelude::*;
use gpui::{App, ClickEvent, Div, FontWeight, HighlightStyle, SharedString, Window, div, px};

use super::super::live::{Raid, RaidPhase};
use super::super::message::Chatter;
use super::super::source::PinnedMessage;
use super::handlers::Handlers;
use super::message_row::MessageLook;
use super::notice_text::{counted, display_name};
use super::rich_text::{RichText, Target};
use crate::ui::{AvatarRing, Highlight, HighlightCard, spacing, typography};

/// A message that stays above the chat, whole if it `is_expanded`.
pub fn pin_highlight(
	look: &MessageLook<'_>, pin: &PinnedMessage, is_expanded: bool,
	on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
	on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Highlight {
	let background = look.scheme.surface_container;
	let icon = PUSH_PIN.svg_filled().size(px(20.));
	let card = match &pin.pinned_by {
		Some(chatter) => {
			let title = format!("Pinned by {}", display_name(chatter));
			HighlightCard::new("pin", title).title_look(pinned_by(look, chatter))
		}
		None => HighlightCard::new("pin", "Pinned message"),
	};
	let toggle = if is_expanded {
		"Show less of the pinned message"
	} else {
		"Show the whole pinned message"
	};
	let card = card
		.leading(icon.text_color(look.scheme.primary))
		.on_toggle(toggle, on_toggle)
		.on_close("Hide the pinned message", on_close)
		.summary(look.opening(&pin.message, background))
		.when(is_expanded, |card| {
			card.body(look.whole(&pin.message, background))
		})
		.when_some(pin.ends_at, |card, ends_at| {
			card.time(pin.starts_at..ends_at)
		})
		.announced();
	Highlight {
		key: format!("pin-{}", pin.id).into(),
		since: None,
		card,
	}
}

/// Says on one line that `chatter` pinned a message, or only who did where there is no room for
/// both.
fn pinned_by(look: &MessageLook<'_>, chatter: &Chatter) -> Div {
	let line = typography::STATUS.line_height * look.font_scale;
	let name = div()
		.max_w_full()
		.truncate()
		.font_weight(FontWeight::BOLD)
		.child(look.pinner(chatter));
	div()
		.flex()
		.flex_wrap()
		// The name wraps to a second line where it does not fit beside what is before it, and only
		// the last line is in sight.
		.content_end()
		.gap_y(line)
		.gap_x(spacing::XS)
		.h(line)
		.overflow_hidden()
		.type_style(typography::STATUS)
		.child(
			div()
				.text_color(look.scheme.on_surface_variant)
				.child("Pinned by"),
		)
		.child(name)
}

/// Says where the viewers of `channel` are sent.
pub fn raid_highlight(
	channel: &str, raid: &Raid, handlers: &Handlers,
	on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Highlight {
	let target = display_name(&raid.target);
	let news = |handlers| raid_news(channel, raid, &target).into_element("raid-text", handlers);
	let image_url = raid.target_image_url.clone().map(SharedString::from);
	let picture = AvatarRing::new(raid.target.display_name.clone(), px(32.)).image_url(image_url);
	let card = HighlightCard::new("raid", format!("Raid on {target}"))
		.leading(picture)
		.on_close("Hide the raid", on_close)
		.summary(news(&Handlers::default()))
		.body(news(handlers))
		.announced();
	Highlight {
		key: format!("raid-{}", raid.id).into(),
		since: None,
		card,
	}
}

/// How the `raid` of the viewers of `channel` on `target` stands.
fn raid_news(channel: &str, raid: &Raid, target: &str) -> RichText {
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
	text.push_target(target, name, Target::User(raid.target.login.clone()));
	let viewers = counted(raid.viewer_count, "viewer");
	text.push(&match raid.phase {
		RaidPhase::Gathering => format!(" with {viewers}."),
		RaidPhase::Going { .. } => format!(" has started with {viewers}."),
	});
	text
}
