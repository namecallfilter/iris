use gpui::android::DragHandleElement;
use gpui::components::IconButton;
use gpui::material_symbols::{ADD, DELETE, DRAG_INDICATOR, EDIT, LANGUAGE, LINK};
use gpui::prelude::*;
use gpui::{Entity, Subscription, Window, div, px};

use super::change;
use super::proxy_sheet::{Closed, ProxySheet};
use super::row::Row;
use crate::settings::PreferencesStore;
use crate::ui::{EmptyMessage, SegmentedItem, TintedIcon, color_scheme};

/// The rows of the group above the proxies'.
const HEAD_ROWS: usize = 2;

/// Whether ads load through proxies, and the list of them, as rows of a group: the
/// [head](Self::head) and then a [row](Self::proxy) for each proxy, which the screen's list has
/// as items of their own so that the user can drag them.
pub(super) struct AdProxySettings {
	preferences: Entity<PreferencesStore>,
	sheet: Option<(Entity<ProxySheet>, Subscription)>,
}

impl AdProxySettings {
	pub fn new(preferences: &Entity<PreferencesStore>) -> Self {
		Self {
			preferences: preferences.clone(),
			sheet: None,
		}
	}

	/// The sheet that adds or edits a proxy, while it is open. The screen shows it, since a list
	/// drops the views of its rows as they leave the window.
	pub fn sheet(&self) -> Option<&Entity<ProxySheet>> {
		self.sheet.as_ref().map(|(sheet, _)| sheet)
	}

	/// Opens the sheet to edit the proxy at `edited`, or to add one.
	fn open_sheet(&mut self, edited: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
		let sheet = cx.new(|cx| ProxySheet::new(&self.preferences, edited, window, cx));
		let closed = cx.subscribe(&sheet, |this, _, _: &Closed, cx| {
			this.sheet = None;
			cx.notify();
		});
		self.sheet = Some((sheet, closed));
		cx.notify();
	}

	/// The rows above the proxies': the switch that turns proxying on, the button that adds a
	/// proxy, and what to do while there is none.
	pub fn head(&self, cx: &Context<Self>) -> impl IntoElement {
		let ad_proxy = &self.preferences.read(cx).preferences().ad_proxy;
		let rows = group_rows(ad_proxy.urls.len());
		let preferences = self.preferences.clone();
		let add = IconButton::tonal("add-proxy", "Add proxy", ADD.svg())
			.on_click(cx.listener(|this, _, window, cx| this.open_sheet(None, window, cx)));
		div()
			.flex()
			.flex_col()
			.child(
				SegmentedItem::new(0, rows).child(
					Row::new("Ad proxying")
						.subtitle("Use proxies for ad requests. Stream video directly.")
						.leading(TintedIcon::primary(LANGUAGE.svg()))
						.toggle(ad_proxy.enabled, move |on, cx| {
							change(&preferences, |changed| changed.ad_proxy.enabled = on, cx);
						}),
				),
			)
			.child(
				SegmentedItem::new(1, rows).child(
					Row::new("Proxies")
						.subtitle("Tried in order, the main one first.")
						.leading(TintedIcon::primary(LINK.svg()))
						.trailing(add),
				),
			)
			.when(ad_proxy.urls.is_empty(), |head| {
				head.child(
					SegmentedItem::new(HEAD_ROWS, rows)
						.child(EmptyMessage::new("Add at least one HTTP proxy.")),
				)
			})
	}

	/// The row of the proxy at `index`, which is dragged by its handle. The row takes no clicks,
	/// so accessibility services focus the item of the list that it is, which offers them to move
	/// it up or down.
	pub fn proxy(&self, index: usize, window: &Window, cx: &Context<Self>) -> impl IntoElement {
		let urls = &self.preferences.read(cx).preferences().ad_proxy.urls;
		let name = if index == 0 {
			"Main".to_owned()
		} else {
			format!("Fallback {index}")
		};
		let edit = IconButton::standard("edit", format!("Edit {name} proxy"), EDIT.svg()).on_click(
			cx.listener(move |this, _, window, cx| this.open_sheet(Some(index), window, cx)),
		);
		let delete = IconButton::standard("delete", format!("Delete {name} proxy"), DELETE.svg())
			.on_click(cx.listener(move |this, _, _, cx| {
				change(
					&this.preferences,
					|changed| {
						changed.ad_proxy.urls.remove(index);
					},
					cx,
				);
			}));
		let handle = div()
			.flex()
			.items_center()
			.justify_center()
			.size(px(48.))
			.drag_handle()
			.child(
				DRAG_INDICATOR
					.svg()
					.size(px(24.))
					.text_color(color_scheme(window, cx).on_surface_variant),
			);
		SegmentedItem::new(HEAD_ROWS + index, group_rows(urls.len())).child(
			Row::new(name)
				.subtitle(urls[index].address().to_owned())
				.trailing(
					div()
						.flex()
						.items_center()
						.child(edit)
						.child(delete)
						.child(handle),
				),
		)
	}
}

/// How many rows the group has with `proxies` proxies: one says to add one while there is none.
const fn group_rows(proxies: usize) -> usize {
	HEAD_ROWS + if proxies == 0 { 1 } else { proxies }
}
