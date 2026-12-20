//! Pictures from Twitch's servers, and what is shown in the place of one.

use gpui::android::{ImageCachePolicy, ImageElement};
use gpui::prelude::*;
use gpui::{
	AnyElement, Background, ObjectFit, SharedString, hsla, img, linear_color_stop, linear_gradient,
};

use super::Skeleton;

/// The picture at `url`, covering its parent and kept in `cache`, or `fallback` if there is none or
/// it does not load.
pub fn remote_image(
	url: Option<SharedString>, cache: ImageCachePolicy, fallback: impl Fn() -> AnyElement + 'static,
) -> AnyElement {
	let Some(url) = url.filter(|url| !url.is_empty()) else {
		return fallback();
	};
	img(url)
		.size_full()
		.cache_policy(cache)
		.object_fit(ObjectFit::Cover)
		.with_loading(|| {
			Skeleton::new()
				.size_full()
				.rounded_none()
				.into_any_element()
		})
		.with_fallback(fallback)
		.into_any_element()
}

/// The address of the picture that `url` names, at `width` by `height` pixels.
///
/// Twitch gives either a template with `{width}` and `{height}` in it, or the address of the
/// picture at some size, as in `33214-52x72.jpg`.
#[must_use]
pub fn sized_url(url: &str, width: u16, height: u16) -> String {
	let templated = url
		.replace("{width}", &width.to_string())
		.replace("{height}", &height.to_string());
	if templated != url {
		return templated;
	}
	let (path, query) = url.split_at(url.find(['?', '#']).unwrap_or(url.len()));
	let sized = path.rsplit_once('-').and_then(|(stem, rest)| {
		let (size, extension) = rest.split_once('.')?;
		let (old_width, old_height) = size.split_once('x')?;
		old_width.parse::<u16>().ok()?;
		old_height.parse::<u16>().ok()?;
		Some(format!("{stem}-{width}x{height}.{extension}{query}"))
	});
	sized.unwrap_or(templated)
}

/// `url` with `stamp` in its query, so that the phone loads again the picture of something that
/// changes at one address, as a live stream's does, in place of the one that it keeps for the
/// address.
#[must_use]
pub fn stamped_url(url: &str, stamp: i64) -> String {
	let separator = if url.contains('?') { '&' } else { '?' };
	format!("{url}{separator}t={stamp}")
}

/// The background of a picture that is missing, whose colors `seed` picks, so that one channel or
/// category always has the same.
pub(super) fn placeholder_background(seed: &str) -> Background {
	let sum: u32 = seed.encode_utf16().map(u32::from).sum();
	let color = |turn: u32, lightness| {
		let degrees =
			u16::try_from((sum % 360 * 37 + turn) % 360).expect("a remainder of 360 fits");
		hsla(f32::from(degrees) / 360., 0.72, lightness, 1.)
	};
	linear_gradient(
		135.,
		linear_color_stop(color(0, 0.42), 0.),
		linear_color_stop(color(52, 0.58), 1.),
	)
}

#[cfg(test)]
mod tests {
	use super::{sized_url, stamped_url};

	#[test]
	fn a_picture_is_asked_for_at_the_size_it_is_shown() {
		for (url, sized) in [
			(
				"https://cdn/live_ann-{width}x{height}.jpg",
				"https://cdn/live_ann-320x180.jpg",
			),
			(
				"https://cdn/boxart/33214-52x72.jpg?v=2",
				"https://cdn/boxart/33214-320x180.jpg?v=2",
			),
			("https://cdn/boxart/a-b.jpg", "https://cdn/boxart/a-b.jpg"),
		] {
			assert_eq!(sized_url(url, 320, 180), sized);
		}
	}

	#[test]
	fn a_stamped_picture_is_asked_for_at_the_size_it_is_shown() {
		for (url, stamped) in [
			(
				"https://cdn/live_ann-{width}x{height}.jpg",
				"https://cdn/live_ann-320x180.jpg?t=7",
			),
			(
				"https://cdn/live_ann-52x72.jpg?v=2",
				"https://cdn/live_ann-320x180.jpg?v=2&t=7",
			),
		] {
			assert_eq!(sized_url(&stamped_url(url, 7), 320, 180), stamped);
		}
	}
}
