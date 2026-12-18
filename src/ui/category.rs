//! The categories that channels stream in, and their tiles.

use std::fmt;

use gpui::android::{Accessibility, AccessibleElement, ImageCachePolicy, RippleElement, Role};
use gpui::components::TypeStyleExt;
use gpui::prelude::*;
use gpui::{App, ClickEvent, Div, Hsla, SharedString, Window, div, px, relative, white};

use super::remote_image::{placeholder_background, remote_image, sized_url};
use super::viewers::{compact_count, live_dot};
use super::{Skeleton, color_scheme, radius, spacing, typography};

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A category that channels stream in, as Twitch gives it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrowseCategory {
	/// The category's id.
	pub id: SharedString,
	/// What the category is called.
	pub name: SharedString,
	/// The address of the category's box art, as a template or at some size.
	pub box_art_url: Option<SharedString>,
	/// How many are watching the category's streams.
	pub viewer_count: u64,
}

/// A category in a grid: its box art with round corners, its name and its viewers under it.
#[derive(IntoElement)]
#[must_use]
pub struct CategoryCard {
	category: BrowseCategory,
	on_click: ClickHandler,
}

impl fmt::Debug for CategoryCard {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("CategoryCard")
			.field("category", &self.category)
			.finish_non_exhaustive()
	}
}

impl CategoryCard {
	/// The tile of `category`, which calls `on_click` to open it.
	pub fn new(
		category: BrowseCategory, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
	) -> Self {
		Self {
			category,
			on_click: Box::new(on_click),
		}
	}
}

impl RenderOnce for CategoryCard {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let on_surface = Hsla::from(scheme.on_surface);
		let BrowseCategory {
			id,
			name,
			box_art_url,
			viewer_count,
		} = self.category;
		let label = |text: SharedString| {
			div()
				.type_style(typography::TILE_LABEL)
				.text_center()
				.text_ellipsis()
				.child(text)
		};
		let missing = name.clone();
		let art = remote_image(
			box_art_url.map(|url| sized_url(&url, 300, 400).into()),
			ImageCachePolicy::MemoryAndDisk,
			move || {
				div()
					.flex()
					.items_center()
					.justify_center()
					.size_full()
					.p(spacing::SM)
					.bg(placeholder_background(&missing))
					.text_color(white())
					.child(label(missing.clone()).line_clamp(2))
					.into_any_element()
			},
		);
		div()
			.id(id)
			.flex()
			.flex_col()
			.w_full()
			.rounded(radius::MD)
			.ripple(on_surface.alpha(0.1))
			.accessibility(|tile| tile.role(Role::Button).click_label("Open category"))
			.on_click(self.on_click)
			.child(art_frame().accessibility(Accessibility::hidden).child(art))
			.child(
				label(name)
					.mt(spacing::SM)
					.line_clamp(2)
					.text_color(on_surface),
			)
			.child(
				div()
					.flex()
					.items_center()
					.justify_center()
					.gap(px(5.))
					.mt(spacing::XS)
					.child(live_dot(px(8.)))
					.child(
						label(compact_count(viewer_count).into())
							.text_color(scheme.on_surface_variant)
							.accessibility(|viewers| {
								viewers.label(format!("{viewer_count} viewers"))
							}),
					),
			)
	}
}

/// The placeholder of a [`CategoryCard`] while a grid loads.
#[derive(Debug, Default, IntoElement)]
#[must_use]
pub struct CategoryCardSkeleton;

impl RenderOnce for CategoryCardSkeleton {
	fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
		div()
			.flex()
			.flex_col()
			.items_center()
			.gap(spacing::SM)
			.w_full()
			.child(art_frame().child(Skeleton::new().size_full()))
			.child(Skeleton::new().w(relative(0.82)).h(px(12.)).rounded_full())
			.child(Skeleton::new().w(relative(0.58)).h(px(10.)).rounded_full())
	}
}

/// The box art's place, 3 by 4, which cuts what is in it to its round corners.
fn art_frame() -> Div {
	div()
		.w_full()
		.aspect_ratio(3. / 4.)
		.rounded(radius::MD)
		.overflow_hidden()
}
