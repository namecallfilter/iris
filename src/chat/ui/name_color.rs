use gpui::{Hsla, Rgba, black, rgb, white};

/// The least contrast that text needs to be legible.
// https://www.w3.org/TR/WCAG22/#contrast-minimum
const MIN_CONTRAST: f32 = 4.5;
/// How often the range that the lightness of a legible color is in is halved. That leaves less than
/// one step of an 8-bit color.
const SEARCH_STEPS: u32 = 8;

/// The colors that Twitch offers everybody, which those who haven't chosen one are given.
// https://dev.twitch.tv/docs/api/reference/#update-user-chat-color
const DEFAULT_COLORS: [u32; 15] = [
	0xff_0000, 0x00_00ff, 0x00_8000, 0xb2_2222, 0xff_7f50, 0x9a_cd32, 0xff_4500, 0x2e_8b57,
	0xda_a520, 0xd2_691e, 0x5f_9ea0, 0x1e_90ff, 0xff_69b4, 0x8a_2be2, 0x00_ff7f,
];

/// The color to write the name of `login` in: the one that they chose, if any, made lighter or
/// darker until it is legible on `background`.
pub fn name_color(chosen: Option<u32>, login: &str, background: Rgba) -> Rgba {
	let color = chosen.unwrap_or_else(|| {
		let sum: usize = login.bytes().map(usize::from).sum();
		DEFAULT_COLORS[sum % DEFAULT_COLORS.len()]
	});
	legible(rgb(color), background)
}

fn legible(color: Rgba, background: Rgba) -> Rgba {
	let is_legible = |color: Rgba| contrast(color, background) >= MIN_CONTRAST;
	if is_legible(color) {
		return color;
	}
	let color = Hsla::from(color);
	let with_lightness = |l| Rgba::from(Hsla { l, ..color });
	let mut illegible = color.l;
	let mut legible = if contrast(white().into(), background) > contrast(black().into(), background)
	{
		1.
	} else {
		0.
	};
	for _ in 0..SEARCH_STEPS {
		let middle = f32::midpoint(illegible, legible);
		if is_legible(with_lightness(middle)) {
			legible = middle;
		} else {
			illegible = middle;
		}
	}
	with_lightness(legible)
}

// https://www.w3.org/TR/WCAG22/#dfn-contrast-ratio
fn contrast(one: Rgba, other: Rgba) -> f32 {
	let (one, other) = (luminance(one), luminance(other));
	(one.max(other) + 0.05) / (one.min(other) + 0.05)
}

// https://www.w3.org/TR/WCAG22/#dfn-relative-luminance
fn luminance(color: Rgba) -> f32 {
	let linear = |channel: f32| {
		if channel <= 0.04045 {
			channel / 12.92
		} else {
			((channel + 0.055) / 1.055).powf(2.4)
		}
	};
	0.2126_f32.mul_add(
		linear(color.r),
		0.7152_f32.mul_add(linear(color.g), 0.0722 * linear(color.b)),
	)
}

#[cfg(test)]
mod tests {
	use super::*;

	const LIGHT: u32 = 0xf8_f8f8;
	const DARK: u32 = 0x00_0000;

	#[test]
	fn every_color_is_legible_on_light_and_dark() {
		let channels = [0, 36, 85, 128, 170, 219, 255];
		for background in [LIGHT, DARK, 0x24_1b34, 0xf2_ebfb].map(rgb) {
			for red in channels {
				for green in channels {
					for blue in channels {
						let chosen = red << 16 | green << 8 | blue;
						let color = name_color(Some(chosen), "", background);
						let contrast = contrast(color, background);
						assert!(contrast >= MIN_CONTRAST, "{chosen:06x}: {contrast}");
					}
				}
			}
		}
	}

	#[test]
	fn a_legible_color_is_left_as_it_was_chosen() {
		assert_eq!(name_color(Some(0x1e_90ff), "", rgb(DARK)), rgb(0x1e_90ff));
		assert_eq!(name_color(Some(0x00_0080), "", rgb(LIGHT)), rgb(0x00_0080));
	}

	#[test]
	fn an_illegible_color_changes_no_more_than_it_has_to() {
		let blue = name_color(Some(0x00_00ff), "", rgb(DARK));
		assert!(contrast(blue, rgb(DARK)) < MIN_CONTRAST + 0.2, "{blue:?}");
		let (before, after) = (Hsla::from(rgb(0x00_00ff)), Hsla::from(blue));
		assert!((before.h - after.h).abs() < 0.01, "{blue:?} is still blue");
	}

	#[test]
	fn names_without_a_color_keep_the_one_they_are_given() {
		let background = rgb(DARK);
		let color = name_color(None, "some_one", background);
		assert_eq!(color, name_color(None, "some_one", background));
		assert_ne!(color, name_color(None, "some_two", background));
	}
}
