//! 7TV's paints, which fill the names of the users who wear them.

use gpui::android::{TextPaint, TextShadow};
use gpui::{HighlightStyle, LinearColorStop, Rgba, SharedUri, linear_color_stop, point, px};
use serde::Deserialize;

use super::https_url;

/// The kinds of pictures that a paint is drawn with.
const DRAWABLE: [&str; 3] = ["image/webp", "image/gif", "image/png"];

/// What fills the name of a user who wears a paint of 7TV, and the shadows that it casts.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(from = "PaintJson")]
pub struct Paint {
	/// That of its top layer which is drawn, if any is.
	fill: Option<Fill>,
	shadows: Vec<TextShadow>,
}

#[derive(Debug, Clone, PartialEq)]
enum Fill {
	Color(Rgba),
	Gradient {
		paint: TextPaint,
		/// That of its first stop that can be seen, opaque, which a text that draws no paint fills
		/// a name with.
		color: Option<Rgba>,
	},
	/// A picture, of which there may be one that plays and one that stands still.
	Image {
		animated: Option<SharedUri>,
		still: Option<SharedUri>,
	},
}

impl Paint {
	/// `name` filled with the paint, which plays if it is animated and `animates`, and casting its
	/// shadows. A gradient gives the name the color of its first stop that can be seen as well,
	/// which a text that draws no paint, such as a text input, fills it with. A name that the paint doesn't fill keeps
	/// its color.
	pub fn style(&self, name: HighlightStyle, animates: bool) -> HighlightStyle {
		let mut style = HighlightStyle {
			shadows: self.shadows.clone(),
			..name
		};
		match &self.fill {
			Some(Fill::Color(color)) => style.color = Some((*color).into()),
			Some(Fill::Gradient { paint, color }) => {
				if let Some(color) = color {
					style.color = Some((*color).into());
				}
				style.paint = Some(paint.clone());
			}
			Some(Fill::Image { animated, still }) => {
				let image = animated.as_ref().filter(|_| animates).or(still.as_ref());
				style.paint = image.map(|image| TextPaint::image(image.clone()));
			}
			None => {}
		}
		style
	}
}

#[derive(Deserialize)]
struct PaintJson {
	data: PaintData,
}

#[derive(Deserialize)]
struct PaintData {
	/// The top one first.
	layers: Vec<Layer>,
	shadows: Vec<ShadowJson>,
}

#[derive(Deserialize)]
struct Layer {
	ty: LayerKind,
}

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum LayerKind {
	#[serde(rename = "PaintLayerTypeSingleColor")]
	Color { color: ColorJson },
	#[serde(rename = "PaintLayerTypeLinearGradient")]
	Linear {
		angle: f32,
		repeating: bool,
		stops: Vec<StopJson>,
	},
	#[serde(rename = "PaintLayerTypeRadialGradient")]
	Radial {
		shape: Shape,
		repeating: bool,
		stops: Vec<StopJson>,
	},
	#[serde(rename = "PaintLayerTypeImage")]
	Image { images: Vec<ImageJson> },
	/// Those that aren't drawn.
	#[serde(other)]
	Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "UPPERCASE")]
enum Shape {
	Circle,
	Ellipse,
}

#[derive(Clone, Copy, Deserialize)]
struct ColorJson {
	r: u8,
	g: u8,
	b: u8,
	a: u8,
}

#[derive(Deserialize)]
struct StopJson {
	at: f32,
	color: ColorJson,
}

#[derive(Deserialize)]
struct ImageJson {
	url: String,
	mime: String,
	scale: Option<u32>,
	#[serde(rename = "frameCount")]
	frame_count: Option<u32>,
}

#[derive(Deserialize)]
struct ShadowJson {
	color: ColorJson,
	#[serde(rename = "offsetX")]
	offset_x: f32,
	#[serde(rename = "offsetY")]
	offset_y: f32,
	blur: f32,
}

impl From<PaintJson> for Paint {
	fn from(paint: PaintJson) -> Self {
		let PaintData { layers, shadows } = paint.data;
		let shadows = shadows.into_iter().map(|shadow| TextShadow {
			color: Rgba::from(shadow.color).into(),
			offset: point(px(shadow.offset_x), px(shadow.offset_y)),
			blur_radius: px(shadow.blur),
		});
		Self {
			fill: layers.into_iter().find_map(|layer| layer.ty.fill()),
			shadows: shadows.collect(),
		}
	}
}

impl LayerKind {
	fn fill(self) -> Option<Fill> {
		match self {
			Self::Color { color } => Some(Fill::Color(color.into())),
			Self::Linear {
				angle,
				repeating,
				stops,
			} => gradient(&stops, repeating, |stops| {
				TextPaint::linear_gradient(angle, stops)
			}),
			Self::Radial {
				shape,
				repeating,
				stops,
			} => gradient(&stops, repeating, |stops| {
				// 7TV's are CSS's `radial-gradient(circle, …)` and `radial-gradient(ellipse, …)`,
				// which are centered and reach the farthest corner.
				let circle =
					TextPaint::radial_gradient(point(0.5, 0.5), 1., stops).farthest_corner();
				match shape {
					Shape::Circle => circle,
					Shape::Ellipse => circle.ellipse(),
				}
			}),
			Self::Image { images } => {
				let animated = image_url(&images, /* is_animated= */ true);
				let still = image_url(&images, /* is_animated= */ false);
				(animated.is_some() || still.is_some()).then_some(Fill::Image { animated, still })
			}
			Self::Other => None,
		}
	}
}

/// The fill of a gradient through `stops`, which `draw` makes and which repeats if `repeating`.
/// One stop is a color.
fn gradient(
	stops: &[StopJson], repeating: bool, draw: impl FnOnce(Vec<LinearColorStop>) -> TextPaint,
) -> Option<Fill> {
	match stops {
		[] => None,
		[only] => Some(Fill::Color(only.color.into())),
		_ => {
			let mut colors = stops.iter().map(|stop| Rgba::from(stop.color));
			let seen = colors.find(|color| color.a > 0.);
			// 7TV's stops are CSS's, where one before the stop before it is at that stop.
			let stops = stops.iter().scan(f32::NEG_INFINITY, |furthest, stop| {
				*furthest = furthest.max(stop.at);
				Some(linear_color_stop(Rgba::from(stop.color), *furthest))
			});
			let gradient = draw(stops.collect());
			Some(Fill::Gradient {
				paint: if repeating {
					gradient.repeating()
				} else {
					gradient
				},
				color: seen.map(|color| Rgba { a: 1., ..color }),
			})
		}
	}
}

/// The address of the picture of `images` that plays if `is_animated`, or else stands still,
/// twice as large and a WebP where there is one.
fn image_url(images: &[ImageJson], is_animated: bool) -> Option<SharedUri> {
	let candidates = || {
		images.iter().filter(move |image| {
			let plays = image.frame_count.is_some_and(|frames| frames > 1);
			plays == is_animated && DRAWABLE.contains(&image.mime.as_str())
		})
	};
	let is_double = |image: &&ImageJson| image.scale == Some(2);
	let image = (candidates().find(|image| is_double(image) && image.mime == "image/webp"))
		.or_else(|| candidates().find(is_double))
		.or_else(|| candidates().next())?;
	https_url(&image.url).map(SharedUri::from)
}

impl From<ColorJson> for Rgba {
	fn from(color: ColorJson) -> Self {
		let channel = |value: u8| f32::from(value) / 255.;
		Self {
			r: channel(color.r),
			g: channel(color.g),
			b: channel(color.b),
			a: channel(color.a),
		}
	}
}

#[cfg(test)]
mod tests {
	use gpui::{FontWeight, Hsla};
	use serde_json::{Value, json};

	use super::*;

	fn color(r: u8, g: u8, b: u8) -> Value {
		json!({"r": r, "g": g, "b": b, "a": 255})
	}

	fn paint(layers: &[Value], shadows: &[Value]) -> Paint {
		let layers: Vec<_> = (layers.iter())
			.map(|ty| json!({"id": "l", "opacity": 1.0, "ty": ty}))
			.collect();
		let paint =
			json!({"id": "p", "name": "Paint", "data": {"layers": layers, "shadows": shadows}});
		serde_json::from_value(paint).unwrap()
	}

	fn stops(stops: &[(f32, Value)]) -> Vec<Value> {
		(stops.iter())
			.map(|(at, color)| json!({"at": at, "color": color}))
			.collect()
	}

	fn linear(stops: &[(f32, Value)]) -> Value {
		let stops = self::stops(stops);
		json!({"__typename": "PaintLayerTypeLinearGradient", "angle": 90, "repeating": true, "stops": stops})
	}

	fn radial(shape: &str, repeating: bool, stops: &[(f32, Value)]) -> Value {
		let stops = self::stops(stops);
		json!({"__typename": "PaintLayerTypeRadialGradient", "shape": shape, "repeating": repeating, "stops": stops})
	}

	/// The radial gradient of CSS's `radial-gradient(circle, …)` through `stops`.
	fn farthest_corner_circle(stops: impl IntoIterator<Item = LinearColorStop>) -> TextPaint {
		TextPaint::radial_gradient(point(0.5, 0.5), 1., stops).farthest_corner()
	}

	fn image(url: &str, mime: &str, scale: u32, frames: u32) -> Value {
		json!({"url": url, "mime": mime, "scale": scale, "frameCount": frames})
	}

	fn rgba(r: u8, g: u8, b: u8, a: u8) -> Hsla {
		Rgba::from(ColorJson { r, g, b, a }).into()
	}

	fn rgb(r: u8, g: u8, b: u8) -> Hsla {
		rgba(r, g, b, 255)
	}

	fn name() -> HighlightStyle {
		HighlightStyle {
			color: Some(rgb(1, 2, 3)),
			font_weight: Some(FontWeight::BOLD),
			..HighlightStyle::default()
		}
	}

	#[test]
	fn a_gradient_fills_the_name_and_its_shadows_follow_it() {
		let faded_red = json!({"r": 255, "g": 0, "b": 0, "a": 128});
		let stops = [(0., faded_red), (1., color(0, 0, 255))];
		let shadow = json!({"color": {"r": 0, "g": 0, "b": 0, "a": 128}, "offsetX": 1, "offsetY": 2.5, "blur": 3});
		let style = paint(&[linear(&stops)], &[shadow]).style(name(), true);
		let gradient = [
			linear_color_stop(rgba(255, 0, 0, 128), 0.),
			linear_color_stop(rgb(0, 0, 255), 1.),
		];
		assert_eq!(style, HighlightStyle {
			color: Some(rgb(255, 0, 0)),
			paint: Some(TextPaint::linear_gradient(90., gradient).repeating()),
			shadows: vec![TextShadow {
				color: rgba(0, 0, 0, 128),
				offset: point(px(1.), px(2.5)),
				blur_radius: px(3.),
			}],
			..name()
		});
	}

	#[test]
	fn a_radial_gradient_reaches_from_the_middle_to_the_farthest_corner() {
		let stops = [(0., color(255, 0, 0)), (1., color(0, 0, 255))];
		let shadow = json!({"color": {"r": 0, "g": 0, "b": 0, "a": 128}, "offsetX": -1, "offsetY": 2, "blur": 0.5});
		let painted = paint(&[radial("CIRCLE", false, &stops)], &[shadow]);
		let gradient = [
			linear_color_stop(rgb(255, 0, 0), 0.),
			linear_color_stop(rgb(0, 0, 255), 1.),
		];
		let filled = HighlightStyle {
			color: Some(rgb(255, 0, 0)),
			paint: Some(farthest_corner_circle(gradient)),
			shadows: vec![TextShadow {
				color: rgba(0, 0, 0, 128),
				offset: point(px(-1.), px(2.)),
				blur_radius: px(0.5),
			}],
			..name()
		};
		assert_eq!(painted.style(name(), true), filled);
		assert_eq!(
			painted.style(name(), false),
			filled,
			"a gradient doesn't play"
		);
	}

	#[test]
	fn a_gradient_gives_the_name_the_color_of_its_first_stop_that_can_be_seen() {
		let clear = json!({"r": 9, "g": 9, "b": 9, "a": 0});
		let fill = |stops: &[(f32, Value)]| paint(&[linear(stops)], &[]).style(name(), true).color;
		let stops = [
			(0., clear.clone()),
			(0.5, color(0, 255, 0)),
			(1., color(0, 0, 255)),
		];
		assert_eq!(fill(&stops), Some(rgb(0, 255, 0)));
		assert_eq!(
			fill(&[(0., clear.clone()), (1., clear)]),
			name().color,
			"the name keeps its color"
		);
	}

	#[test]
	fn a_stop_before_the_one_before_it_is_moved_up_to_it() {
		let stops = [
			(0., color(255, 0, 0)),
			(0.5, color(0, 255, 0)),
			(0.2, color(0, 0, 255)),
		];
		let gradient = [
			linear_color_stop(rgb(255, 0, 0), 0.),
			linear_color_stop(rgb(0, 255, 0), 0.5),
			linear_color_stop(rgb(0, 0, 255), 0.5),
		];
		let fill = |layer: Value| paint(&[layer], &[]).style(name(), true).paint;
		let linear_gradient = TextPaint::linear_gradient(90., gradient).repeating();
		assert_eq!(fill(linear(&stops)), Some(linear_gradient));
		let ellipse = farthest_corner_circle(gradient).ellipse().repeating();
		assert_eq!(fill(radial("ELLIPSE", true, &stops)), Some(ellipse));
	}

	#[test]
	fn the_top_layer_that_is_drawn_fills_the_name() {
		let single = json!({"__typename": "PaintLayerTypeSingleColor", "color": color(0, 255, 0)});
		let unknown = json!({"__typename": "PaintLayerTypeNoise"});
		let one_stop = linear(&[(0.5, color(9, 9, 9))]);
		let no_stops = radial("ELLIPSE", false, &[]);
		let fill = |layers: &[Value]| paint(layers, &[]).style(name(), true);
		assert_eq!(fill(&[one_stop]).color, Some(rgb(9, 9, 9)));
		assert_eq!(
			fill(&[linear(&[]), no_stops, unknown.clone(), single]).color,
			Some(rgb(0, 255, 0))
		);
		assert_eq!(fill(&[unknown]), name(), "an unknown layer is not drawn");
		assert_eq!(fill(&[]), name());
	}

	#[test]
	fn an_image_plays_only_if_paints_are_animated() {
		let layer = json!({"__typename": "PaintLayerTypeImage", "images": [
			image("https://cdn.7tv.app/paint/p/1x.webp", "image/webp", 1, 1),
			image("https://cdn.7tv.app/paint/p/2x.avif", "image/avif", 2, 1),
			image("https://cdn.7tv.app/paint/p/2x.webp", "image/webp", 2, 1),
			image("https://cdn.7tv.app/paint/p/2x.gif", "image/gif", 2, 12),
			image("//cdn.7tv.app/paint/p/2x_anim.webp", "image/webp", 2, 12),
		]});
		let painted = paint(&[layer], &[]);
		let fill = |animates| painted.style(name(), animates).paint;
		let url = |url: &str| Some(TextPaint::image(SharedUri::from(url)));
		assert_eq!(fill(true), url("https://cdn.7tv.app/paint/p/2x_anim.webp"));
		assert_eq!(fill(false), url("https://cdn.7tv.app/paint/p/2x.webp"));

		let only_animated = json!({"__typename": "PaintLayerTypeImage", "images": [
			image("https://cdn.7tv.app/paint/a/1x.gif", "image/gif", 1, 30),
		]});
		let painted = paint(&[only_animated], &[]);
		assert_eq!(painted.style(name(), false), name(), "nothing plays");
	}
}
