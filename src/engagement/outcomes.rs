//! How the outcomes of a prediction stand, and the tiles that tell all about them.

use std::collections::HashSet;

use gpui::android::{Accessibility, AccessibleElement, RippleElement, Role, WindowExt};
use gpui::components::{RadioButton, Theme, TypeStyleExt};
use gpui::prelude::*;
use gpui::{
	App, Div, ElementId, FontWeight, Hsla, ReadGlobal, Rgba, SharedString, Window, div, px,
	relative, rgb, transparent_black,
};
use jiff::Timestamp;

use super::format::{percent, return_ratio};
use super::parts::{COLORS, ClickHandler, Contender};
use super::predictions::{Phase, phase, time_frame};
use crate::api::{Prediction, PredictionOutcome};
use crate::ui::{color_scheme, grouped, radius, spacing, typography};

/// How the outcomes of `prediction` stand.
pub(super) fn outcomes(prediction: &Prediction, now: Timestamp) -> Vec<Contender> {
	let total = total_points(prediction);
	let placed = prediction.own.as_ref().and_then(|own| own.placed.as_ref());
	let own = placed.and_then(|placed| placed.outcome_id.as_ref());
	let is_resolved = phase(prediction, now) == Phase::Resolved;
	let winner = (prediction.winning_outcome_id.as_ref()).filter(|_| is_resolved);
	let numbered = (1..).zip(&prediction.outcomes);
	numbered
		.zip(outcome_colors(&prediction.outcomes))
		.map(|((number, outcome), color)| Contender {
			title: outcome.title.clone().into(),
			amount: outcome.total_points,
			percent: percent(outcome.total_points, total),
			color: color.into(),
			number: Some(number),
			is_own: own == Some(&outcome.id),
			has_won: winner == Some(&outcome.id),
		})
		.collect()
}

/// What tells `outcomes` apart: the colors that Twitch gives them, or others if it gives several
/// the same one, as it does where there are more than two.
fn outcome_colors(outcomes: &[PredictionOutcome]) -> Vec<Rgba> {
	let mut seen = HashSet::new();
	let are_distinct = outcomes.iter().all(|outcome| seen.insert(&outcome.color));
	let colors = outcomes.iter().zip(COLORS.into_iter().cycle());
	let colors = colors.map(|(outcome, color)| match &*outcome.color {
		"BLUE" if are_distinct => COLORS[0],
		"PINK" if are_distinct => COLORS[1],
		_ => color,
	});
	colors.map(rgb).collect()
}

/// Says how `prediction` stands.
pub(super) fn status(prediction: &Prediction, now: Timestamp) -> SharedString {
	match phase(prediction, now) {
		Phase::Open => time_frame(prediction).countdown(now),
		Phase::Locked => "Closed, waiting for the result".into(),
		Phase::Canceled => "Canceled, all points are returned".into(),
		Phase::Resolved => {
			let mut outcomes = prediction.outcomes.iter();
			let winner = prediction.winning_outcome_id.as_ref();
			match outcomes.find(|outcome| Some(&outcome.id) == winner) {
				Some(winner) => format!("Winner: {}", winner.title).into(),
				None => "Ended".into(),
			}
		}
	}
}

/// The points spent on all outcomes of `prediction`.
pub(super) fn total_points(prediction: &Prediction) -> u64 {
	let points = prediction
		.outcomes
		.iter()
		.map(|outcome| outcome.total_points);
	points.fold(0, u64::saturating_add)
}

/// What Twitch tells of `outcome` apart from its part of all points: each with what it is about.
pub(super) fn facts(
	prediction: &Prediction, outcome: &PredictionOutcome,
) -> Vec<(SharedString, String)> {
	let points = outcome.total_points;
	let top = outcome.top_predictors.iter().max_by_key(|top| top.points);
	let top = top.map(|top| {
		let label = match &top.name {
			Some(name) => format!("Top: {name}").into(),
			None => "Top".into(),
		};
		(label, grouped(top.points))
	});
	let facts = [
		("Points".into(), grouped(points)),
		(
			"Pays".into(),
			return_ratio(points, total_points(prediction)),
		),
		("People".into(), grouped(outcome.total_users)),
	];
	facts.into_iter().chain(top).collect()
}

/// The tiles of all outcomes, two beside each other where there is room.
pub(super) fn outcome_tiles(tiles: impl Iterator<Item = OutcomeTile>) -> Div {
	div().flex().flex_wrap().gap(spacing::SM).children(tiles)
}

/// An outcome with all that Twitch tells of it.
#[derive(IntoElement)]
pub(super) struct OutcomeTile {
	pub id: ElementId,
	pub contender: Contender,
	/// What there is to tell of it, each with what it is about.
	pub facts: Vec<(SharedString, String)>,
	/// Whether it is what the user is about to spend points on.
	pub is_selected: bool,
	/// Is `None` if the user cannot choose it.
	pub on_click: Option<ClickHandler>,
}

impl RenderOnce for OutcomeTile {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		/// The least width of a tile beside another, at a font scale of 1.
		const LEAST_WIDTH: f32 = 110.;
		let scheme = color_scheme(window, cx);
		let type_scale = &Theme::global(cx).typography;
		let Self {
			id,
			contender,
			facts,
			is_selected,
			on_click,
		} = self;
		let title = contender.title.clone();
		let spoken: Vec<_> = facts
			.iter()
			.map(|(about, fact)| format!("{about} {fact}"))
			.collect();
		let state = contender.state(&spoken.join(", "));
		let radio =
			(on_click.is_some()).then(|| RadioButton::new("choice", title.clone(), is_selected));
		let name = div()
			.flex()
			.items_center()
			.gap(spacing::SM)
			.type_style(type_scale.label_large)
			.children(contender.badge(window, cx))
			.child(div().flex_1().min_w_0().child(title.clone()))
			.children(contender.mark(window, cx))
			.children(radio);
		let percent = div()
			.type_style(typography::SECTION_TITLE)
			.child(format!("{}%", contender.percent));
		let bar = div()
			.h(px(6.))
			.rounded(radius::PILL)
			.overflow_hidden()
			.bg(scheme.surface_container_highest)
			.child(
				div()
					.h_full()
					.w(relative(f32::from(contender.percent) / 100.))
					.rounded(radius::PILL)
					.bg(contender.color),
			);
		let content = div()
			.flex()
			.flex_col()
			.gap(spacing::SM)
			.accessibility(Accessibility::hidden)
			.child(name)
			.child(percent)
			.child(bar)
			.child(Facts(facts));
		let (border, background) = if is_selected {
			let container = Hsla::from(scheme.surface_container_high);
			let tinted = container.blend(contender.color.alpha(0.14));
			(contender.color, tinted)
		} else {
			(transparent_black(), scheme.surface_container_high.into())
		};
		div()
			.id(id)
			.flex_grow(1.)
			// Three do not fit beside each other.
			.flex_basis(relative(0.34))
			.min_w(px(LEAST_WIDTH * window.font_scale()))
			.p(spacing::MD)
			.rounded(radius::MD)
			.bg(background)
			.border_2()
			.border_color(border)
			.text_color(scheme.on_surface)
			.accessibility(|node| {
				let node = node.label(title).state_description(state);
				if on_click.is_some() {
					node.role(Role::RadioButton).selected(is_selected)
				} else {
					node
				}
			})
			.child(content)
			.when_some(on_click, |tile, on_click| {
				tile.ripple(Hsla::from(scheme.on_surface).alpha(0.1))
					.on_click(on_click)
			})
	}
}

/// Lines that each have what they are about at their start and what there is to tell at their end,
/// two beside each other where that would leave them far apart.
#[derive(IntoElement)]
struct Facts(Vec<(SharedString, String)>);

impl RenderOnce for Facts {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		/// The width that a line takes before one goes beside it, at a font scale of 1.
		const LINE_WIDTH: f32 = 140.;
		let muted = color_scheme(window, cx).on_surface_variant;
		let line_width = px(LINE_WIDTH * window.font_scale());
		let lines = self.0.into_iter().map(|(about, fact)| {
			let fact = div()
				.ml_auto()
				.font_weight(FontWeight::SEMIBOLD)
				.child(fact);
			div()
				.flex()
				.flex_wrap()
				.flex_grow(1.)
				.flex_basis(line_width)
				.min_w_0()
				.gap_x(spacing::SM)
				.child(div().max_w_full().text_color(muted).child(about))
				.child(fact)
		});
		div()
			.flex()
			.flex_wrap()
			.gap_x(spacing::LG)
			.gap_y(px(2.))
			.type_style(Theme::global(cx).typography.body_small)
			.children(lines)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn outcomes_have_the_colors_of_twitch_unless_two_share_one() {
		let colors = |names: &[&str]| {
			let outcomes = names.iter().map(|&color| PredictionOutcome {
				id: String::new(),
				title: String::new(),
				color: color.to_owned(),
				total_points: 0,
				total_users: 0,
				top_predictors: Vec::new(),
			});
			outcome_colors(&outcomes.collect::<Vec<_>>())
		};
		let (blue, pink) = (rgb(0x55_afff), rgb(0xe4_6bd4));
		assert_eq!(colors(&["BLUE", "PINK"]), [blue, pink]);
		assert_eq!(colors(&["PINK", "BLUE"]), [pink, blue]);
		let shared = colors(&["BLUE"; 10]);
		for (at, color) in shared.iter().enumerate() {
			assert!(!shared[..at].contains(color), "{at}");
		}
	}
}
