use std::thread;
use std::time::Duration;

use gpui::android::ImageElement;
use gpui::prelude::*;
use gpui::{
	Bounds, DevicePixels, Img, ObjectFit, Pixels, SharedString, StyledImage, img, point, size,
};
use reqwest::Url;
use serde::Deserialize;
use serde_json::Value;
use tokio::runtime::Builder;
use tokio::sync::oneshot;

use crate::player::hls::client_builder;

/// How long loading a storyboard may take.
const PATIENCE: Duration = Duration::from_secs(10);

/// Pictures of a video at even distances, which Twitch has in a few images with many pictures each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Storyboard {
	/// The addresses of the images, in order.
	images: Vec<SharedString>,
	width: u16,
	height: u16,
	columns: u16,
	rows: u16,
	/// How many pictures there are.
	count: u32,
	interval: Duration,
}

/// Where the picture of a place in the video is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Frame<'a> {
	image: &'a SharedString,
	/// Where in the image the picture is, in its pixels.
	part: Bounds<DevicePixels>,
}

/// A storyboard as Twitch describes it.
#[derive(Deserialize)]
struct Description {
	width: u16,
	height: u16,
	cols: u16,
	rows: u16,
	count: u32,
	/// In seconds.
	interval: f64,
	images: Vec<String>,
}

impl Storyboard {
	/// Loads the storyboard that is described at `url`. There is none while Twitch still processes
	/// the video.
	pub async fn load(url: String) -> Option<Self> {
		let url = Url::parse(&url).ok()?;
		let (sender, loaded) = oneshot::channel();
		let started = thread::Builder::new()
			.name("storyboard".to_owned())
			.spawn(move || {
				let loading = async {
					let client = client_builder().timeout(PATIENCE).build()?;
					let answer = client.get(url.clone()).send().await?.error_for_status()?;
					answer.text().await
				};
				let runtime = match Builder::new_current_thread().enable_all().build() {
					Ok(runtime) => runtime,
					Err(error) => return log::error!("a storyboard cannot be loaded: {error}"),
				};
				match runtime.block_on(loading) {
					// Nobody waits for it once the video is closed.
					Ok(text) => drop(sender.send(Self::parse(&url, &text))),
					Err(error) => log::debug!("a storyboard did not load: {}", error.without_url()),
				}
			});
		if let Err(error) = started {
			log::error!("a storyboard cannot be loaded: {error}");
		}
		loaded.await.ok()?
	}

	/// Reads the storyboard with the largest pictures of those in `text`, which is from `url`.
	fn parse(url: &Url, text: &str) -> Option<Self> {
		let descriptions: Vec<Value> = serde_json::from_str(text).ok()?;
		let storyboards = descriptions.into_iter().filter_map(|description| {
			let described: Description = serde_json::from_value(description).ok()?;
			let interval = Duration::try_from_secs_f64(described.interval).ok()?;
			let is_empty = [described.width, described.height].contains(&0)
				|| [described.cols, described.rows].contains(&0)
				|| described.count == 0
				|| described.images.is_empty()
				|| interval.is_zero();
			if is_empty {
				return None;
			}
			let images = described.images.iter().map(|image| {
				let image = url.join(image).ok()?;
				Some(SharedString::from(image.to_string()))
			});
			Some(Self {
				images: images.collect::<Option<_>>()?,
				width: described.width,
				height: described.height,
				columns: described.cols,
				rows: described.rows,
				count: described.count,
				interval,
			})
		});
		storyboards.max_by_key(|storyboard| storyboard.width)
	}

	fn frame_at(&self, position: Duration) -> Frame<'_> {
		let per_image = u32::from(self.columns) * u32::from(self.rows);
		let images = u32::try_from(self.images.len()).unwrap_or(u32::MAX);
		let last = self.count.min(images.saturating_mul(per_image)) - 1;
		let at = position.as_nanos() / self.interval.as_nanos();
		let at = u32::try_from(at).map_or(last, |at| at.min(last));
		let cell = at % per_image;
		let narrow =
			|number: u32| i32::try_from(number).expect("it is less than the columns or the rows");
		let image = usize::try_from(at / per_image).expect("it is the index of an image");
		let (width, height) = (i32::from(self.width), i32::from(self.height));
		let origin = point(
			width.saturating_mul(narrow(cell % u32::from(self.columns))),
			height.saturating_mul(narrow(cell / u32::from(self.columns))),
		);
		Frame {
			image: &self.images[image],
			part: Bounds::new(origin, size(width, height)).map(DevicePixels),
		}
	}

	/// How high the pictures are at `width`.
	fn height(&self, width: Pixels) -> Pixels {
		width * (f32::from(self.height) / f32::from(self.width))
	}

	/// The picture nearest before `position`, `width` wide.
	pub fn picture(&self, position: Duration, width: Pixels) -> Img {
		let Frame { image, part } = self.frame_at(position);
		img(image.clone())
			.source_rect(part)
			.object_fit(ObjectFit::Fill)
			.w(width)
			.h(self.height(width))
	}
}

#[cfg(test)]
mod tests {
	use serde_json::json;

	use super::*;

	fn storyboard() -> Storyboard {
		let url = Url::parse("https://example.com/boards/vod-info.json").unwrap();
		let text = json!([
			{
				"width": 160, "height": 90, "cols": 5, "rows": 40, "count": 200,
				"interval": 183, "images": ["low.jpg"],
			},
			{
				"width": 220, "height": 124, "cols": 5, "rows": 10, "count": 51,
				"interval": 183, "images": ["high-0.jpg", "https://cdn.example.com/high-1.jpg"],
			},
			{
				"width": 400, "height": 225, "cols": 0, "rows": 10, "count": 51,
				"interval": 0, "images": ["empty.jpg"],
			},
			{"width": "wide"},
		]);
		Storyboard::parse(&url, &text.to_string()).unwrap()
	}

	#[test]
	fn each_place_in_a_video_has_its_picture_in_the_largest_storyboard() {
		let storyboard = storyboard();
		for (seconds, image, x, y) in [
			(0, "https://example.com/boards/high-0.jpg", 0, 0),
			(182, "https://example.com/boards/high-0.jpg", 0, 0),
			(183, "https://example.com/boards/high-0.jpg", 220, 0),
			(
				183 * 49,
				"https://example.com/boards/high-0.jpg",
				880,
				1_116,
			),
			(183 * 50, "https://cdn.example.com/high-1.jpg", 0, 0),
			(u64::MAX, "https://cdn.example.com/high-1.jpg", 0, 0),
		] {
			let frame = storyboard.frame_at(Duration::from_secs(seconds));
			let part = Bounds::new(point(x, y), size(220, 124)).map(DevicePixels);
			assert_eq!(
				(frame.image.as_str(), frame.part),
				(image, part),
				"{seconds}"
			);
		}
	}

	#[test]
	fn what_is_no_storyboard_is_none() {
		let url = Url::parse("https://example.com/vod-info.json").unwrap();
		for text in ["", "{}", "[]", r#"[{"width": 1}]"#] {
			assert_eq!(Storyboard::parse(&url, text), None, "{text}");
		}
	}
}
