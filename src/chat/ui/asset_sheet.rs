use std::rc::Rc;

use gpui::android::{Accessibility, AccessibleElement, AppExt, Role, ToastDuration};
use gpui::components::{ListItem, ModalBottomSheet, SheetState, Theme, TypeStyleExt};
use gpui::material_symbols::{BROKEN_IMAGE, CONTENT_COPY, LINK, OPEN_IN_NEW};
use gpui::prelude::*;
use gpui::{App, ClipboardItem, Entity, Pixels, ReadGlobal, Window, div, img, px, rgb};

use super::super::assets::AssetInfo;
use super::handlers::Handler;
use crate::ui::{color_scheme, spacing};

const PICTURE: Pixels = px(144.);

/// A sheet that tells of a badge or an emote that the user tapped, and copies its name or the
/// address of its picture, or opens the picture.
///
/// It is shown as long as it is rendered.
pub struct AssetSheet {
	asset: AssetInfo,
	sheet: Entity<SheetState>,
	on_close: Handler,
}

impl AssetSheet {
	/// The sheet of `asset`, which calls `on_close` once the user has dismissed it.
	pub fn new(
		asset: AssetInfo, on_close: impl Fn(&mut Window, &mut App) + 'static,
		cx: &mut Context<Self>,
	) -> Self {
		Self {
			asset,
			sheet: cx.new(|cx| SheetState::new(cx).skip_partially_expanded()),
			on_close: Rc::new(on_close),
		}
	}

	fn picture(&self, window: &Window, cx: &App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let broken = move || {
			BROKEN_IMAGE
				.svg()
				.size(px(64.))
				.text_color(scheme.on_surface_variant)
				.into_any_element()
		};
		div()
			.flex()
			.items_center()
			.justify_center()
			.size(PICTURE)
			.accessibility(Accessibility::hidden)
			.when_some(self.asset.background, |picture, color| {
				picture.bg(rgb(color))
			})
			.child(
				img(self.asset.url.clone())
					.size(PICTURE)
					.with_fallback(broken),
			)
	}

	fn actions(&self) -> [ListItem; 3] {
		let copy = |id, label, text: &str, copied| {
			let text = text.to_owned();
			ListItem::new(id, label).on_click(move |_, _, cx| {
				cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
				cx.show_toast(copied, ToastDuration::Short);
			})
		};
		let url = self.asset.url.clone();
		[
			copy("copy-name", "Copy name", &self.asset.name, "Name copied")
				.leading(CONTENT_COPY.svg()),
			copy(
				"copy-image-url",
				"Copy image URL",
				&self.asset.url,
				"Image URL copied",
			)
			.leading(LINK.svg()),
			ListItem::new("open-in-browser", "Open in browser")
				.leading(OPEN_IN_NEW.svg())
				.on_click(move |_, _, cx| cx.open_url(&url)),
		]
	}
}

impl Render for AssetSheet {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let typography = &Theme::global(cx).typography;
		let asset = &self.asset;
		let line = |text: String| div().type_style(typography.body_medium).child(text);
		let content = div()
			.id("asset")
			.flex()
			.flex_col()
			.items_center()
			.min_h_0()
			.overflow_y_scroll()
			.px(spacing::LG)
			.pt(spacing::SM)
			.pb(spacing::LG)
			.text_color(color_scheme(window, cx).on_surface)
			.child(self.picture(window, cx))
			.child(
				div()
					.pt(spacing::LG)
					.type_style(typography.title_large)
					.text_center()
					.accessibility(|title| title.role(Role::Heading))
					.child(asset.name.clone()),
			)
			.child(line(asset.origin()))
			.children(
				(asset.original_name.clone()).map(|name| line(format!("Original name: {name}"))),
			)
			.children(
				asset
					.author
					.clone()
					.map(|author| line(format!("By {author}"))),
			)
			.child(
				div()
					.flex()
					.flex_col()
					.w_full()
					.pt(spacing::MD)
					.children(self.actions()),
			);
		let on_close = Rc::clone(&self.on_close);
		ModalBottomSheet::new(&self.sheet, move |_, window, cx| on_close(window, cx))
			.pane_title(asset.name.clone())
			.child(content)
	}
}

#[cfg(test)]
mod tests {
	use gpui::WindowAppearance;

	use super::super::super::assets::{AssetKind, Provider};
	use super::*;
	use crate::ui::tests::screen::Screen;

	#[test]
	fn a_sheet_tells_who_made_an_emote_and_what_they_named_it() {
		let asset = AssetInfo {
			kind: AssetKind::Emote,
			name: "wide".to_owned(),
			provider: Provider::SevenTv,
			url: "https://cdn.7tv.app/emote/w1/4x.webp".to_owned(),
			original_name: Some("wideEmote".to_owned()),
			author: Some("Maker".to_owned()),
			background: None,
		};
		let screen = Screen::with_state(
			WindowAppearance::Dark,
			|cx| cx.new(|cx| AssetSheet::new(asset, |_, _| {}, cx)),
			|sheet, _, _| div().size_full().child(sheet.clone()),
		);
		for text in ["wide", "7TV emote", "Original name: wideEmote", "By Maker"] {
			assert!(screen.says(text), "{text:?} in {:?}", screen.texts());
		}
	}
}
