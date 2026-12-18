use gpui::android::{
	AccessibleElement, ImeAction, InputType, Role, TextInputEvent, TextInputState,
};
use gpui::components::{Button, ModalBottomSheet, SheetState, TextField, Theme, TypeStyleExt};
use gpui::material_symbols::LINK;
use gpui::prelude::*;
use gpui::{App, Entity, EventEmitter, ReadGlobal, Subscription, Window, div};

use super::change;
use crate::settings::{PreferencesStore, ProxyUrl};
use crate::ui::{TintedIcon, color_scheme, spacing};

/// A sheet that adds an ad proxy, or edits one.
pub(super) struct ProxySheet {
	preferences: Entity<PreferencesStore>,
	/// The proxy that it edits, if it does not add one.
	edited: Option<usize>,
	state: Entity<SheetState>,
	input: Entity<TextInputState>,
	error: Option<&'static str>,
	_typed: Subscription,
}

/// The sheet is out of sight.
pub(super) struct Closed;

impl EventEmitter<Closed> for ProxySheet {}

impl ProxySheet {
	pub fn new(
		preferences: &Entity<PreferencesStore>, edited: Option<usize>, window: &mut Window,
		cx: &mut Context<Self>,
	) -> Self {
		let input = cx.new(TextInputState::new);
		if let Some(index) = edited {
			let url = &preferences.read(cx).preferences().ad_proxy.urls[index];
			let url = url.as_str().to_owned();
			input.update(cx, |input, cx| input.set_text(url, cx));
		}
		let focus = input.read(cx).focus_handle().clone();
		window.focus(&focus, cx);
		Self {
			preferences: preferences.clone(),
			edited,
			state: cx.new(|cx| SheetState::new(cx).skip_partially_expanded()),
			_typed: cx.subscribe(&input, |this, _, event, cx| match event {
				TextInputEvent::Changed => {
					this.error = None;
					cx.notify();
				}
				TextInputEvent::Submit { .. } => this.save(cx),
				_ => {}
			}),
			input,
			error: None,
		}
	}

	fn save(&mut self, cx: &mut Context<Self>) {
		let url = match self.url(cx) {
			Ok(url) => url,
			Err(error) => {
				self.error = Some(error);
				cx.notify();
				return;
			}
		};
		let edited = self.edited;
		change(
			&self.preferences,
			|changed| {
				let urls = &mut changed.ad_proxy.urls;
				match edited {
					Some(index) => urls[index] = url,
					None => urls.push(url),
				}
			},
			cx,
		);
		self.close(cx);
	}

	/// The URL typed, or why the list cannot have it.
	fn url(&self, cx: &App) -> Result<ProxyUrl, &'static str> {
		let typed = self.input.read(cx).text().parse::<ProxyUrl>();
		let url = typed.map_err(|_| "Enter an HTTP proxy URL without a path.")?;
		let mut urls = self.preferences.read(cx).preferences().ad_proxy.urls.iter();
		match urls.position(|other| *other == url) {
			Some(index) if Some(index) != self.edited => Err("That proxy is already in the list."),
			_ => Ok(url),
		}
	}

	fn close(&self, cx: &mut Context<Self>) {
		let hidden = self.state.update(cx, SheetState::hide);
		cx.spawn(async move |this, cx| {
			hidden.await;
			// The sheet is dropped if the user left Settings meanwhile.
			let _ = this.update(cx, |_, cx| cx.emit(Closed));
		})
		.detach();
	}
}

impl Render for ProxySheet {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let typography = &Theme::global(cx).typography;
		let title = if self.edited.is_some() {
			"Edit HTTP proxy"
		} else {
			"Add HTTP proxy"
		};
		let field = TextField::outlined("proxy-url", &self.input)
			.label("Proxy URL")
			.placeholder("http://host:port")
			.single_line()
			.input_type(InputType::Uri)
			.ime_action(ImeAction::Done)
			.when_some(self.error, |field, error| {
				field.supporting_text(error).error(true)
			});
		ModalBottomSheet::new(&self.state, cx.listener(|_, _, _, cx| cx.emit(Closed)))
			.pane_title(title)
			.child(
				div()
					.flex()
					.flex_col()
					.gap(spacing::LG)
					.px(spacing::XXL)
					.pb(spacing::LG)
					.child(
						div()
							.flex()
							.items_center()
							.gap(spacing::LG)
							.child(TintedIcon::primary(LINK.svg()))
							.child(
								div()
									.flex()
									.flex_col()
									.flex_1()
									.min_w_0()
									.child(
										div()
											.type_style(typography.title_large)
											.accessibility(|title| title.role(Role::Heading))
											.child(title),
									)
									.child(
										div()
											.type_style(typography.body_medium)
											.text_color(color_scheme(window, cx).on_surface_variant)
											.child("Only ad requests go through it."),
									),
							),
					)
					.child(field)
					.child(
						div()
							.flex()
							.gap(spacing::SM)
							.child(
								Button::tonal("cancel", "Cancel")
									.on_click(cx.listener(|this, _, _, cx| this.close(cx)))
									.flex_1(),
							)
							.child(
								Button::filled("save", "Save")
									.on_click(cx.listener(|this, _, _, cx| this.save(cx)))
									.flex_1(),
							),
					),
			)
	}
}
