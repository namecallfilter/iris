use std::ops::RangeInclusive;

use gpui::android::{AccessibleElement, RippleElement, Role};
use gpui::components::{DropdownMenu, Slider, Theme, TypeStyleExt};
use gpui::material_symbols::{
	ARROW_DROP_DOWN, CHECK, FAVORITE, NOTIFICATIONS, SCHEDULE, STAR, Symbol, TUNE,
};
use gpui::prelude::*;
use gpui::{Entity, Hsla, ReadGlobal, Window, div, px};

use super::change;
use super::row::{Pill, Row};
use crate::settings::{ChatPreferences, PreferencesStore, TimestampFormat};
use crate::ui::{SegmentedGroup, TintedIcon, color_scheme, spacing};

/// The settings of chat, in sections that unfold.
pub(super) struct ChatSettings {
	preferences: Entity<PreferencesStore>,
	/// Which of the [`SECTIONS`] are unfolded.
	unfolded: [bool; SECTIONS.len()],
	/// Whether the menu of timestamp formats is open.
	format_menu: bool,
}

impl ChatSettings {
	pub fn new(preferences: &Entity<PreferencesStore>) -> Self {
		Self {
			preferences: preferences.clone(),
			unfolded: [false; SECTIONS.len()],
			format_menu: false,
		}
	}
}

impl Render for ChatSettings {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let chat = self.preferences.read(cx).preferences().chat;
		let sections = SECTIONS.iter().enumerate().map(|(index, section)| {
			let unfolded = self.unfolded[index];
			let on_click = cx.listener(move |this, _, _, cx| {
				this.unfolded[index] = !unfolded;
				cx.notify();
			});
			div()
				.flex()
				.flex_col()
				.child(
					Row::new(section.title)
						.subtitle(section.subtitle)
						.leading(TintedIcon::secondary(section.icon.svg()))
						.expands(unfolded, on_click),
				)
				.when(unfolded, |section_rows| {
					let settings = section.settings.iter();
					section_rows
						.children(settings.map(|setting| setting.row(chat, self, window, cx)))
				})
		});
		SegmentedGroup::new().children(sections)
	}
}

struct Section {
	title: &'static str,
	subtitle: &'static str,
	icon: Symbol,
	settings: &'static [Setting],
}

struct Setting {
	title: &'static str,
	subtitle: Option<&'static str>,
	control: Control,
	/// Whether the setting does anything, as the others are.
	applies: fn(&ChatPreferences) -> bool,
}

enum Control {
	Switch(fn(&mut ChatPreferences) -> &mut bool),
	Slider {
		field: fn(&mut ChatPreferences) -> &mut f32,
		range: RangeInclusive<f32>,
		/// How many stops there are between the ends.
		steps: u16,
		show: fn(f32) -> String,
	},
	TimestampFormat,
}

impl Setting {
	const fn switch(title: &'static str, field: fn(&mut ChatPreferences) -> &mut bool) -> Self {
		Self::new(title, Control::Switch(field))
	}

	/// A scale from half to twice the size, a tenth at a time.
	const fn scale(title: &'static str, field: fn(&mut ChatPreferences) -> &mut f32) -> Self {
		Self::new(title, Control::Slider {
			field,
			range: 0.5..=2.,
			steps: 14,
			show: |scale| format!("{:.0}%", scale * 100.),
		})
	}

	const fn new(title: &'static str, control: Control) -> Self {
		Self {
			title,
			subtitle: None,
			control,
			applies: |_| true,
		}
	}

	const fn subtitle(self, subtitle: &'static str) -> Self {
		Self {
			subtitle: Some(subtitle),
			..self
		}
	}

	const fn applies_if(self, applies: fn(&ChatPreferences) -> bool) -> Self {
		Self { applies, ..self }
	}

	fn row(
		&self, mut chat: ChatPreferences, settings: &ChatSettings, window: &Window,
		cx: &Context<ChatSettings>,
	) -> Row {
		let disabled = !(self.applies)(&chat);
		let preferences = settings.preferences.clone();
		let mut row = Row::new(self.title).disabled(disabled);
		if let Some(subtitle) = self.subtitle {
			row = row.subtitle(subtitle);
		}
		match &self.control {
			&Control::Switch(field) => row.toggle(*field(&mut chat), move |on, cx| {
				change(&preferences, |changed| *field(&mut changed.chat) = on, cx);
			}),
			&Control::Slider {
				field,
				ref range,
				steps,
				show,
			} => {
				let value = *field(&mut chat);
				row.trailing(Pill::new(show(value))).below(
					Slider::new("slider", self.title, value)
						.range(range.clone())
						.steps(steps)
						.disabled(disabled)
						.on_change(move |&value, _, cx| {
							change(
								&preferences,
								|changed| *field(&mut changed.chat) = value,
								cx,
							);
						}),
				)
			}
			Control::TimestampFormat => {
				let chosen = chat.timestamp_format;
				let open = settings.format_menu;
				let menu = open.then(|| {
					let scheme = color_scheme(window, cx);
					let on_surface = Hsla::from(scheme.on_surface);
					let option = |format| {
						let preferences = preferences.clone();
						let is_chosen = format == chosen;
						div()
							.id(format_name(format))
							.flex()
							.items_center()
							.gap(spacing::MD)
							.min_w(px(112.))
							.min_h(px(48.))
							.px(spacing::MD)
							.type_style(Theme::global(cx).typography.label_large)
							.text_color(on_surface)
							.ripple(on_surface.alpha(0.1))
							.accessibility(|option| option.role(Role::Button).selected(is_chosen))
							.on_click(cx.listener(move |this, _, _, cx| {
								this.format_menu = false;
								change(
									&preferences,
									|changed| changed.chat.timestamp_format = format,
									cx,
								);
								cx.notify();
							}))
							.child(div().flex_1().child(format_name(format)))
							.children(is_chosen.then(|| {
								CHECK
									.svg()
									.flex_none()
									.size(px(24.))
									.text_color(scheme.on_surface_variant)
							}))
					};
					let close = cx.listener(|this, _, _, cx| {
						this.format_menu = false;
						cx.notify();
					});
					DropdownMenu::new("formats", close)
						.child(option(TimestampFormat::TwentyFourHour))
						.child(option(TimestampFormat::TwelveHour))
				});
				let shown = Pill::new(format_name(chosen)).icon(ARROW_DROP_DOWN.svg());
				row.trailing(div().child(shown).children(menu)).expands(
					open,
					cx.listener(move |this, _, _, cx| {
						this.format_menu = !open;
						cx.notify();
					}),
				)
			}
		}
	}
}

/// What the user calls `format`.
const fn format_name(format: TimestampFormat) -> &'static str {
	match format {
		TimestampFormat::TwentyFourHour => "24-hour",
		TimestampFormat::TwelveHour => "12-hour",
	}
}

const SECTIONS: [Section; 5] = [
	Section {
		title: "Text",
		subtitle: "Text size, spacing and timestamps",
		icon: TUNE,
		settings: &[
			Setting::new("Font size", Control::Slider {
				field: |chat| &mut chat.font_size,
				range: 10.0..=24.,
				steps: 13,
				show: |size| format!("{size:.0}"),
			}),
			Setting::scale("Message scale", |chat| &mut chat.message_scale),
			Setting::new("Message spacing", Control::Slider {
				field: |chat| &mut chat.message_spacing,
				range: 0.0..=16.,
				steps: 15,
				show: |spacing| format!("{spacing:.0}"),
			}),
			Setting::switch("Timestamps", |chat| &mut chat.show_timestamps),
			Setting::new("Timestamp format", Control::TimestampFormat)
				.applies_if(|chat| chat.show_timestamps),
			Setting::switch("Show deleted messages", |chat| {
				&mut chat.show_deleted_messages
			}),
		],
	},
	Section {
		title: "Timing",
		subtitle: "Sync and message delay",
		icon: SCHEDULE,
		settings: &[
			Setting::switch("Auto-sync chat", |chat| &mut chat.auto_sync)
				.subtitle("Match messages to video playback."),
			Setting::new("Manual chat delay", Control::Slider {
				field: |chat| &mut chat.manual_delay_seconds,
				range: 0.0..=30.,
				steps: 29,
				show: |seconds| format!("{seconds:.0} s"),
			})
			.applies_if(|chat| !chat.auto_sync),
		],
	},
	Section {
		title: "Alerts",
		subtitle: "Mentions, channel points and notices",
		icon: NOTIFICATIONS,
		settings: &[
			Setting::switch("Highlight mentions and replies", |chat| {
				&mut chat.highlight_mentions
			}),
			Setting::switch("Mention and reply sounds", |chat| &mut chat.mention_sounds),
			Setting::switch("Auto claim channel points", |chat| {
				&mut chat.auto_claim_channel_points
			}),
			Setting::switch("Watch streak popups", |chat| {
				&mut chat.show_watch_streak_popups
			}),
			Setting::switch("Highlight first-time chatters", |chat| {
				&mut chat.highlight_first_messages
			}),
			Setting::switch("Subscription notices", |chat| {
				&mut chat.show_subscription_notices
			}),
			Setting::switch("Announcements", |chat| &mut chat.show_announcements),
			Setting::switch("Raid notices", |chat| &mut chat.show_raid_notices),
			Setting::switch("Timeouts and bans", |chat| {
				&mut chat.show_moderation_notices
			}),
		],
	},
	Section {
		title: "Emotes",
		subtitle: "Size, autocomplete and providers",
		icon: FAVORITE,
		settings: &[
			Setting::switch("Emote autocomplete", |chat| &mut chat.emote_autocomplete)
				.subtitle("Suggest emotes while typing."),
			Setting::switch("Show emotes", |chat| &mut chat.show_emotes),
			Setting::scale("Emote scale", |chat| &mut chat.emote_scale)
				.applies_if(|chat| chat.show_emotes),
			Setting::switch("Twitch emotes", |chat| &mut chat.twitch_emotes)
				.applies_if(|chat| chat.show_emotes),
			Setting::switch("7TV emotes", |chat| &mut chat.seven_tv_emotes)
				.applies_if(|chat| chat.show_emotes),
			Setting::switch("BetterTTV emotes", |chat| &mut chat.bttv_emotes)
				.applies_if(|chat| chat.show_emotes),
			Setting::switch("FrankerFaceZ emotes", |chat| &mut chat.ffz_emotes)
				.applies_if(|chat| chat.show_emotes),
		],
	},
	Section {
		title: "Badges and paints",
		subtitle: "Size, providers and animations",
		icon: STAR,
		settings: &[
			Setting::switch("Show badges", |chat| &mut chat.show_badges),
			Setting::scale("Badge scale", |chat| &mut chat.badge_scale)
				.applies_if(|chat| chat.show_badges),
			Setting::switch("Twitch badges", |chat| &mut chat.twitch_badges)
				.applies_if(|chat| chat.show_badges),
			Setting::switch("7TV badges", |chat| &mut chat.seven_tv_badges)
				.applies_if(|chat| chat.show_badges),
			Setting::switch("BetterTTV badges", |chat| &mut chat.bttv_badges)
				.applies_if(|chat| chat.show_badges),
			Setting::switch("FrankerFaceZ badges", |chat| &mut chat.ffz_badges)
				.applies_if(|chat| chat.show_badges),
			Setting::switch("7TV paints", |chat| &mut chat.seven_tv_paints),
			Setting::switch("Animated paints", |chat| &mut chat.animated_paints)
				.applies_if(|chat| chat.seven_tv_paints),
		],
	},
];
