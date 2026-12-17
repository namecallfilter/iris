//! The parts of the pages of a report that have nothing to tap but links.

use gpui::components::{Button, Theme, TypeStyleExt};
use gpui::material_symbols::OPEN_IN_NEW;
use gpui::native::{AccessibleElement, Role};
use gpui::prelude::*;
use gpui::{App, Div, Hsla, ReadGlobal, Window, div};

use super::draft::Answers;
use super::operations::DeadEnd;
use crate::ui::{color_scheme, radius, spacing, typography};

pub fn column() -> Div {
	div().flex().flex_col().gap(spacing::MD)
}

pub fn title(text: &'static str, window: &Window, cx: &App) -> Div {
	div()
		.type_style(Theme::global(cx).typography.headline_small)
		.text_color(color_scheme(window, cx).on_surface)
		.accessibility(|title| title.role(Role::Heading))
		.child(text)
}

pub fn paragraph(text: &'static str, window: &Window, cx: &App) -> Div {
	div()
		.type_style(Theme::global(cx).typography.body_medium)
		.text_color(color_scheme(window, cx).on_surface_variant)
		.child(text)
}

pub fn question(text: &'static str, window: &Window, cx: &App) -> Div {
	column().child(title(text, window, cx))
}

/// The answers that the user gave.
pub fn summary(answers: Answers<'_>, window: &Window, cx: &App) -> Div {
	let scheme = color_scheme(window, cx);
	let reason = [Some(answers.reason), answers.detail].into_iter().flatten();
	let lines = [answers.content.label()]
		.into_iter()
		.chain(reason.map(|reason| reason.title.clone()));
	div()
		.flex()
		.flex_col()
		.gap(spacing::XS)
		.p(spacing::MD)
		.rounded(radius::MD)
		.bg(scheme.surface_container_high)
		.type_style(typography::STATUS)
		.text_color(Hsla::from(scheme.on_surface).alpha(0.78))
		.children(lines)
}

/// What a user is told instead of being asked more.
pub fn dead_end_page(dead_end: DeadEnd, window: &Window, cx: &App) -> Div {
	let (text, links): (_, &[(&str, &str)]) = match dead_end {
		DeadEnd::IntellectualProperty => (
			"You can report a violation of your intellectual property rights by following the \
			 steps listed on the relevant page below.",
			&[
				(
					"Report a copyright violation",
					"https://legal.twitch.com/en/legal/dmca-guidelines/",
				),
				(
					"Report a trademark violation",
					"https://legal.twitch.com/legal/trademark-policy/",
				),
			],
		),
		DeadEnd::OffPlatform => (
			"If you are at a Twitch in-person event and need support, please contact event staff \
			 or security. To report misconduct that happened off Twitch, follow the instructions \
			 of the Off-Service Conduct Policy.",
			&[
				(
					"Events Code of Conduct",
					"https://www.twitch.tv/p/legal/events-code-of-conduct/",
				),
				(
					"Off-Service Conduct Policy",
					"https://link.twitch.tv/off-service-conduct",
				),
			],
		),
		DeadEnd::OtherPlace => (
			"To help improve accuracy in Twitch safety reports, please go directly to the clip or \
			 video you wish to report and report it from there.",
			&[],
		),
		DeadEnd::Misinformation => (
			"The persistent spreading of misinformation goes against Twitch's Terms of Service. \
			 To report it, please review the information on this page.",
			&[(
				"Misinformation Policy",
				"https://safety.twitch.tv/s/safety-news/detail?language=en&post=Preventing-Misinformation-Actors-from-Using-Twitch",
			)],
		),
		DeadEnd::Unknown => (
			"Twitch takes this report only on its website or in its own app.",
			&[],
		),
	};
	let links = links.iter().enumerate().map(|(at, &(label, url))| {
		Button::tonal(("link", at), label)
			.icon(OPEN_IN_NEW.svg())
			.on_click(move |_, _, cx| cx.open_url(url))
	});
	question("Thank you for your concern", window, cx)
		.child(paragraph(text, window, cx))
		.children(links)
}
