//! Iris's Material 3 theme.

use std::rc::Rc;

use gpui::android::{SystemBarIcons, WindowExt};
use gpui::components::{ColorScheme, Colors, MotionScheme, Shapes, Theme};
use gpui::{App, Hsla, ReadGlobal, Rgba, Window, rgb};
use serde::{Deserialize, Serialize};

use super::{radius, typography};

/// Which of the theme's two color schemes the app is in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
	/// Light or dark, as the system is.
	#[default]
	System,
	Light,
	Dark,
}

/// Makes Iris's [`theme`] in `mode` the app's, and renders its window again.
pub fn set_theme(mode: ThemeMode, cx: &mut App) {
	let mut theme = theme();
	match mode {
		ThemeMode::System => {}
		ThemeMode::Light => theme.colors = Colors::custom(light(), light()),
		ThemeMode::Dark => theme.colors = Colors::custom(dark(), dark()),
	}
	Theme::set(theme, cx);
}

/// Iris's Material 3 Expressive theme, which is light or dark as the system is.
///
/// The color roles are Material's tonal spot schemes of Twitch's purple, `0x9146ff`, on a soft
/// white background in light mode and a black one in dark mode, with surface containers that step
/// apart in tone from each other and from the background, so that cards stand out without borders.
/// The tertiary roles are the primary ones, in place of the pink that Material derives from the
/// purple, so that what a component marks with them, as a menu does its selected item, is purple.
/// Its shapes are the steps of [`radius`], and it moves by Material's expressive springs.
#[must_use]
pub fn theme() -> Theme {
	Theme {
		colors: Colors::custom(light(), dark()),
		typography: typography::type_scale(),
		shapes: Shapes {
			extra_small: radius::XS,
			small: radius::SM,
			medium: radius::MD,
			large: radius::LG,
			extra_large: radius::XL,
			..Shapes::default()
		},
		motion: MotionScheme::expressive(),
	}
}

/// The color roles of the app's theme in `window`'s appearance.
///
/// # Panics
///
/// Panics if the app has not set a [`Theme`].
#[must_use]
pub fn color_scheme(window: &Window, cx: &App) -> Rc<ColorScheme> {
	Theme::global(cx).colors.scheme(window)
}

/// Whether the app's theme is dark in `window`, which the user can choose whatever the system is.
///
/// # Panics
///
/// Panics if the app has not set a [`Theme`].
#[must_use]
pub fn is_dark(window: &Window, cx: &App) -> bool {
	Hsla::from(color_scheme(window, cx).background).l < 0.5
}

/// Gives the system bars the icons that show on what is under them: the theme's background, or,
/// while the window is fullscreen, the player's video, which is dark in both themes.
pub fn show_system_bar_icons(window: &mut Window, cx: &App) {
	let icons = if window.is_fullscreen() || is_dark(window, cx) {
		SystemBarIcons::Light
	} else {
		SystemBarIcons::Dark
	};
	window.set_status_bar_icons(icons);
	window.set_navigation_bar_icons(icons);
}

/// The red of everything that says a channel is live.
#[must_use]
pub fn live_red() -> Rgba {
	rgb(0xf4_4336)
}

fn light() -> ColorScheme {
	ColorScheme {
		primary: rgb(0x69_548d),
		on_primary: rgb(0xff_ffff),
		primary_container: rgb(0xe8_daff),
		on_primary_container: rgb(0x4a_3471),
		inverse_primary: rgb(0xd5_bbfc),
		secondary: rgb(0x64_5b70),
		on_secondary: rgb(0xff_ffff),
		secondary_container: rgb(0xe1_d7ed),
		on_secondary_container: rgb(0x4b_4357),
		tertiary: rgb(0x69_548d),
		on_tertiary: rgb(0xff_ffff),
		tertiary_container: rgb(0xe8_daff),
		on_tertiary_container: rgb(0x4a_3471),
		background: rgb(0xf8_f8f8),
		on_background: rgb(0x1d_1a20),
		surface: rgb(0xfe_f7ff),
		on_surface: rgb(0x1d_1a20),
		surface_variant: rgb(0xe8_e0eb),
		on_surface_variant: rgb(0x49_454e),
		surface_tint: rgb(0x69_548d),
		inverse_surface: rgb(0x32_2f35),
		inverse_on_surface: rgb(0xf6_eef7),
		error: rgb(0xba_1a1a),
		on_error: rgb(0xff_ffff),
		error_container: rgb(0xff_dad6),
		on_error_container: rgb(0x93_000a),
		outline: rgb(0x7b_757f),
		outline_variant: rgb(0xcb_c4cf),
		scrim: rgb(0x00_0000),
		surface_bright: rgb(0xfe_f7ff),
		surface_container: rgb(0xec_e6f0),
		surface_container_high: rgb(0xe6_e0ea),
		surface_container_highest: rgb(0xe0_dae4),
		surface_container_low: rgb(0xf2_ecf6),
		surface_container_lowest: rgb(0xff_ffff),
		surface_dim: rgb(0xde_d8e0),
		primary_fixed: rgb(0xec_dcff),
		primary_fixed_dim: rgb(0xd5_bbfc),
		on_primary_fixed: rgb(0x24_0e45),
		on_primary_fixed_variant: rgb(0x51_3c73),
		secondary_fixed: rgb(0xea_def7),
		secondary_fixed_dim: rgb(0xce_c2db),
		on_secondary_fixed: rgb(0x1f_182a),
		on_secondary_fixed_variant: rgb(0x4b_4357),
		tertiary_fixed: rgb(0xec_dcff),
		tertiary_fixed_dim: rgb(0xd5_bbfc),
		on_tertiary_fixed: rgb(0x24_0e45),
		on_tertiary_fixed_variant: rgb(0x51_3c73),
	}
}

fn dark() -> ColorScheme {
	ColorScheme {
		primary: rgb(0xd5_bbfc),
		on_primary: rgb(0x3a_255b),
		primary_container: rgb(0x55_3b85),
		on_primary_container: rgb(0xec_dcff),
		inverse_primary: rgb(0x69_548d),
		secondary: rgb(0xce_c2db),
		on_secondary: rgb(0x35_2d40),
		secondary_container: rgb(0x3e_3849),
		on_secondary_container: rgb(0xea_def7),
		tertiary: rgb(0xd5_bbfc),
		on_tertiary: rgb(0x3a_255b),
		tertiary_container: rgb(0x55_3b85),
		on_tertiary_container: rgb(0xec_dcff),
		background: rgb(0x00_0000),
		on_background: rgb(0xe7_e0e8),
		surface: rgb(0x15_1218),
		on_surface: rgb(0xe7_e0e8),
		surface_variant: rgb(0x49_454e),
		on_surface_variant: rgb(0xcb_c4cf),
		surface_tint: rgb(0xd5_bbfc),
		inverse_surface: rgb(0xe7_e0e8),
		inverse_on_surface: rgb(0x32_2f35),
		error: rgb(0xff_b4ab),
		on_error: rgb(0x69_0005),
		error_container: rgb(0x93_000a),
		on_error_container: rgb(0xff_dad6),
		outline: rgb(0x95_8e99),
		outline_variant: rgb(0x49_454e),
		scrim: rgb(0x00_0000),
		surface_bright: rgb(0x3b_383e),
		surface_container: rgb(0x1e_1b24),
		surface_container_high: rgb(0x29_2530),
		surface_container_highest: rgb(0x34_303c),
		surface_container_low: rgb(0x16_141a),
		surface_container_lowest: rgb(0x0e_0c12),
		surface_dim: rgb(0x15_1218),
		primary_fixed: rgb(0xec_dcff),
		primary_fixed_dim: rgb(0xd5_bbfc),
		on_primary_fixed: rgb(0x24_0e45),
		on_primary_fixed_variant: rgb(0x51_3c73),
		secondary_fixed: rgb(0xea_def7),
		secondary_fixed_dim: rgb(0xce_c2db),
		on_secondary_fixed: rgb(0x1f_182a),
		on_secondary_fixed_variant: rgb(0x4b_4357),
		tertiary_fixed: rgb(0xec_dcff),
		tertiary_fixed_dim: rgb(0xd5_bbfc),
		on_tertiary_fixed: rgb(0x24_0e45),
		on_tertiary_fixed_variant: rgb(0x51_3c73),
	}
}
