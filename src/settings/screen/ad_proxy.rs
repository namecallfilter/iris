use gpui::components::{DropdownMenu, DropdownMenuItem, IconButton};
use gpui::material_symbols::{
	ADD, ARROW_DOWNWARD, ARROW_UPWARD, DELETE, EDIT, LANGUAGE, LINK, MORE_VERT,
};
use gpui::prelude::*;
use gpui::{Entity, Subscription, Svg, Window, div};

use super::change;
use super::proxy_sheet::{Closed, ProxySheet};
use super::row::Row;
use crate::settings::{PreferencesStore, ProxyUrl};
use crate::ui::{EmptyMessage, SegmentedGroup, TintedIcon};

/// Whether ads load through proxies, and the list of them.
pub(super) struct AdProxySettings {
	preferences: Entity<PreferencesStore>,
	/// The proxy whose menu is open.
	menu: Option<usize>,
	sheet: Option<(Entity<ProxySheet>, Subscription)>,
}

impl AdProxySettings {
	pub fn new(preferences: &Entity<PreferencesStore>) -> Self {
		Self {
			preferences: preferences.clone(),
			menu: None,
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
		self.menu = None;
		self.sheet = Some((sheet, closed));
		cx.notify();
	}

	fn row(&self, index: usize, urls: &[ProxyUrl], cx: &Context<Self>) -> Row {
		let name = if index == 0 {
			"Main".to_owned()
		} else {
			format!("Fallback {index}")
		};
		let item = |label, icon: Svg| DropdownMenuItem::new(label, label).leading_icon(icon);
		let change_list = |edit: fn(&mut Vec<ProxyUrl>, usize)| {
			cx.listener(move |this, _, _, cx| {
				this.menu = None;
				change(
					&this.preferences,
					|changed| edit(&mut changed.ad_proxy.urls, index),
					cx,
				);
				cx.notify();
			})
		};
		let menu = (self.menu == Some(index)).then(|| {
			DropdownMenu::new(
				"menu",
				cx.listener(|this, _, _, cx| {
					this.menu = None;
					cx.notify();
				}),
			)
			.child(
				item("Edit", EDIT.svg()).on_click(cx.listener(move |this, _, window, cx| {
					this.open_sheet(Some(index), window, cx);
				})),
			)
			.child(
				item("Move up", ARROW_UPWARD.svg())
					.disabled(index == 0)
					.on_click(change_list(|urls, index| urls.swap(index, index - 1))),
			)
			.child(
				item("Move down", ARROW_DOWNWARD.svg())
					.disabled(index + 1 == urls.len())
					.on_click(change_list(|urls, index| urls.swap(index, index + 1))),
			)
			.child(
				item("Remove", DELETE.svg()).on_click(change_list(|urls, index| {
					urls.remove(index);
				})),
			)
		});
		let options = format!("{name} proxy options");
		Row::new(name)
			.subtitle(urls[index].address().to_owned())
			.trailing(
				div()
					.child(
						IconButton::standard("options", options, MORE_VERT.svg()).on_click(
							cx.listener(move |this, _, _, cx| {
								this.menu = Some(index);
								cx.notify();
							}),
						),
					)
					.children(menu),
			)
	}
}

impl Render for AdProxySettings {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let ad_proxy = &self.preferences.read(cx).preferences().ad_proxy;
		let urls = &ad_proxy.urls;
		let preferences = self.preferences.clone();
		let add = IconButton::tonal("add-proxy", "Add proxy", ADD.svg())
			.on_click(cx.listener(|this, _, window, cx| this.open_sheet(None, window, cx)));
		SegmentedGroup::new()
			.child(
				Row::new("Ad proxying")
					.subtitle("Use proxies for ad requests. Stream video directly.")
					.leading(TintedIcon::primary(LANGUAGE.svg()))
					.toggle(ad_proxy.enabled, move |on, cx| {
						change(&preferences, |changed| changed.ad_proxy.enabled = on, cx);
					}),
			)
			.child(
				Row::new("Proxies")
					.subtitle("Tried in order, the main one first.")
					.leading(TintedIcon::primary(LINK.svg()))
					.trailing(add),
			)
			.children((0..urls.len()).map(|index| self.row(index, urls, cx)))
			.when(urls.is_empty(), |group| {
				group.child(EmptyMessage::new("Add at least one HTTP proxy."))
			})
	}
}
