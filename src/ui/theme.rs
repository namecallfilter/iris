//! Iris's Material 3 theme.

use std::rc::Rc;

use gpui::components::{ColorScheme, Colors, Shapes, Theme};
use gpui::{App, Hsla, ReadGlobal, Rgba, Window, px, rgb};
use serde::{Deserialize, Serialize};

use super::typography;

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

/// Iris's theme, which is light or dark as the system is.
///
/// The color roles are Material's tonal spot schemes of Twitch's purple, `0x9146ff`, on a black
/// background in dark mode.
#[must_use]
pub fn theme() -> Theme {
	Theme {
		colors: Colors::custom(light(), dark()),
		typography: typography::type_scale(),
		shapes: Shapes {
			extra_small: px(12.),
			..Shapes::default()
		},
		..Theme::default()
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

/// The red of everything that says a channel is live.
#[must_use]
pub fn live_red() -> Rgba {
	rgb(0xf4_4336)
}

fn light() -> ColorScheme {
	ColorScheme {
		primary: rgb(0x69_548d),
		on_primary: rgb(0xff_ffff),
		primary_container: rgb(0xec_dcff),
		on_primary_container: rgb(0x51_3c73),
		inverse_primary: rgb(0xd5_bbfc),
		secondary: rgb(0x64_5b70),
		on_secondary: rgb(0xff_ffff),
		secondary_container: rgb(0xea_def7),
		on_secondary_container: rgb(0x4b_4357),
		tertiary: rgb(0x7f_525c),
		on_tertiary: rgb(0xff_ffff),
		tertiary_container: rgb(0xff_d9e0),
		on_tertiary_container: rgb(0x64_3b45),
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
		surface_container: rgb(0xf3_ecf4),
		surface_container_high: rgb(0xed_e6ee),
		surface_container_highest: rgb(0xe7_e0e8),
		surface_container_low: rgb(0xf8_f1f9),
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
		tertiary_fixed: rgb(0xff_d9e0),
		tertiary_fixed_dim: rgb(0xf1_b7c3),
		on_tertiary_fixed: rgb(0x32_101a),
		on_tertiary_fixed_variant: rgb(0x64_3b45),
	}
}

fn dark() -> ColorScheme {
	ColorScheme {
		primary: rgb(0xd5_bbfc),
		on_primary: rgb(0x3a_255b),
		primary_container: rgb(0x51_3c73),
		on_primary_container: rgb(0xec_dcff),
		inverse_primary: rgb(0x69_548d),
		secondary: rgb(0xce_c2db),
		on_secondary: rgb(0x35_2d40),
		secondary_container: rgb(0x4b_4357),
		on_secondary_container: rgb(0xea_def7),
		tertiary: rgb(0xf1_b7c3),
		on_tertiary: rgb(0x4b_252f),
		tertiary_container: rgb(0x64_3b45),
		on_tertiary_container: rgb(0xff_d9e0),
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
		surface_container: rgb(0x21_1e24),
		surface_container_high: rgb(0x2c_292f),
		surface_container_highest: rgb(0x37_333a),
		surface_container_low: rgb(0x1d_1a20),
		surface_container_lowest: rgb(0x0f_0d12),
		surface_dim: rgb(0x15_1218),
		primary_fixed: rgb(0xec_dcff),
		primary_fixed_dim: rgb(0xd5_bbfc),
		on_primary_fixed: rgb(0x24_0e45),
		on_primary_fixed_variant: rgb(0x51_3c73),
		secondary_fixed: rgb(0xea_def7),
		secondary_fixed_dim: rgb(0xce_c2db),
		on_secondary_fixed: rgb(0x1f_182a),
		on_secondary_fixed_variant: rgb(0x4b_4357),
		tertiary_fixed: rgb(0xff_d9e0),
		tertiary_fixed_dim: rgb(0xf1_b7c3),
		on_tertiary_fixed: rgb(0x32_101a),
		on_tertiary_fixed_variant: rgb(0x64_3b45),
	}
}
