use gpui::components::{ShortNavigationBar, ShortNavigationBarItem, TabNavigator};
use gpui::material_symbols::{APPS, FAVORITE, SETTINGS};
use gpui::native::{AppExt, Intents};
use gpui::prelude::*;
use gpui::{Entity, Result, Task, TaskExt, Window, div, px};

use crate::navigation::screen::screen;
use crate::navigation::{Route, Tab, links};
use crate::settings::PreferencesStore;
use crate::ui::color_scheme;

/// The app's tabs, each with its own stack of screens, over the bar that selects them. It follows
/// the links that open the app.
///
/// The bar pads itself by the safe area at the bottom, and a screen pads itself at the sides of the
/// window that it reaches: all of them if it [`fills_window`](Route::fills_window), and all but the
/// bottom otherwise.
#[derive(Debug)]
pub struct Shell {
	tabs: Entity<TabNavigator<Route>>,
}

impl Shell {
	pub fn new(preferences: &Entity<PreferencesStore>, cx: &mut Context<Self>) -> Self {
		follow_links(cx).detach_and_log_err(cx);
		let preferences = preferences.clone();
		Self {
			tabs: cx.new(|cx| {
				TabNavigator::new(
					Tab::ALL.map(Route::Tab),
					move |route, cx| screen(route, &preferences, cx),
					cx,
				)
			}),
		}
	}
}

fn navigation_bar(selected: usize, cx: &Context<Shell>) -> ShortNavigationBar {
	ShortNavigationBar::new().items(Tab::ALL.into_iter().enumerate().map(|(index, tab)| {
		let (id, label, symbol) = match tab {
			Tab::Following => ("following", "Following", FAVORITE),
			Tab::Browse => ("browse", "Browse", APPS),
			Tab::Settings => ("settings", "Settings", SETTINGS),
		};
		let is_selected = index == selected;
		let icon = if is_selected {
			symbol.filled()
		} else {
			symbol.svg()
		};
		ShortNavigationBarItem::new(id, label, icon, is_selected).on_click(cx.listener(
			move |shell, _, _, cx| {
				shell.tabs.update(cx, |tabs, cx| tabs.select(index, cx));
			},
		))
	}))
}

fn follow_links(cx: &Context<Shell>) -> Task<Result<()>> {
	let links = links();
	let mut intents = cx.open_host_stream(&Intents);
	cx.spawn(async move |shell, cx| {
		while let Some(intent) = intents.next().await {
			if let Some(route) = intent?.data.and_then(|url| links.route(&url)) {
				shell.update(cx, |shell, cx| {
					shell.tabs.update(cx, |tabs, cx| tabs.open(route, cx));
				})?;
			}
		}
		Ok(())
	})
}

impl Render for Shell {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let tabs = self.tabs.read(cx);
		let selected = tabs.selected();
		let fills_window = tabs.tabs()[selected]
			.read(cx)
			.routes()
			.last()
			.is_some_and(Route::fills_window);
		div()
			.flex()
			.flex_col()
			.size_full()
			.bg(scheme.background)
			.text_color(scheme.on_background)
			.child(div().flex_1().min_h(px(0.)).child(self.tabs.clone()))
			.when(!fills_window, |shell| {
				shell.child(navigation_bar(selected, cx))
			})
	}
}

#[cfg(test)]
mod tests {
	use std::collections::HashMap;

	use gpui::WindowOptions;
	use gpui::components::Theme;
	use gpui::native::{HostEvent, HostRequest, NodeId, RequestId, Role, TestApp};
	use gpui_native_wire::{Batch, Op, Prop, PropChange, PropId};

	use super::*;
	use crate::navigation::Playback;
	use crate::ui::theme;

	#[derive(Default)]
	struct Node {
		children: Vec<NodeId>,
		hidden: bool,
		is_tab: bool,
		/// Where the node's back handler comes among those of the window.
		back: Option<u32>,
	}

	struct Launched {
		app: TestApp,
		shell: Entity<Shell>,
		intents: RequestId,
		root: Option<NodeId>,
		nodes: HashMap<NodeId, Node>,
	}

	impl Launched {
		fn new() -> Self {
			let mut app = TestApp::new();
			let shell = app.update(|cx| {
				Theme::set(theme(), cx);
				let preferences = cx.new(|_| PreferencesStore::default());
				let shell = cx.new(|cx| Shell::new(&preferences, cx));
				let root = shell.clone();
				cx.open_window(WindowOptions::default(), |_, _| root)
					.expect("the app has no window yet");
				shell
			});
			let requests = app.take_host_requests();
			let [
				HostRequest::OpenStream {
					request: intents,
					name: "gpui.intents",
					..
				},
			] = requests[..]
			else {
				panic!("the shell opens the intents, not {requests:?}");
			};
			Self {
				app,
				shell,
				intents,
				root: None,
				nodes: HashMap::new(),
			}
		}

		fn selected(&mut self) -> Tab {
			Tab::ALL[self
				.app
				.update(|cx| self.shell.read(cx).tabs.read(cx).selected())]
		}

		fn routes(&mut self, tab: Tab) -> Vec<Route> {
			self.app.update(|cx| {
				self.shell.read(cx).tabs.read(cx).tabs()[tab as usize]
					.read(cx)
					.routes()
					.cloned()
					.collect()
			})
		}

		fn push(&mut self, route: Route) {
			self.app.update(|cx| {
				let tabs = self.shell.read(cx).tabs.read(cx);
				let navigator = tabs.tabs()[tabs.selected()].clone();
				navigator.update(cx, |navigator, cx| navigator.push(route, cx));
			});
		}

		fn follow(&mut self, url: &str) {
			self.app.send(HostEvent::StreamItem {
				request: self.intents,
				value: format!(r#"{{"action":"android.intent.action.VIEW","data":"{url}"}}"#),
			});
		}

		/// The nodes that the host shows, in the order that it draws them.
		fn shown(&mut self) -> Vec<NodeId> {
			for bytes in self.app.take_batches() {
				let batch = Batch::parse(&bytes).expect("the engine writes well-formed batches");
				for op in batch.ops() {
					match op {
						Op::SetRoot { node } => self.root = Some(node),
						Op::Create { node, .. } => {
							self.nodes.insert(node, Node::default());
						}
						Op::SetChildren { node, children } => {
							self.nodes.get_mut(&node).unwrap().children = children.collect();
						}
						Op::SetProps { node, props } => {
							let node = self.nodes.get_mut(&node).unwrap();
							for change in props {
								match change {
									PropChange::Set(Prop::Hidden(hidden)) => node.hidden = hidden,
									PropChange::Reset(PropId::Hidden) => node.hidden = false,
									PropChange::Set(Prop::BackHandler(back)) => node.back = back,
									PropChange::Reset(PropId::BackHandler) => node.back = None,
									PropChange::Set(Prop::AccessibilityRole(role)) => {
										node.is_tab = role == Some(Role::Tab);
									}
									_ => {}
								}
							}
						}
						_ => {}
					}
				}
			}
			let mut shown = Vec::new();
			let mut left: Vec<NodeId> = self.root.into_iter().collect();
			while let Some(id) = left.pop() {
				let node = &self.nodes[&id];
				if !node.hidden {
					shown.push(id);
					left.extend(node.children.iter().rev());
				}
			}
			shown
		}

		fn bar(&mut self) -> Vec<NodeId> {
			let mut shown = self.shown();
			shown.retain(|id| self.nodes[id].is_tab);
			shown
		}

		fn tap(&mut self, tab: Tab) {
			let item = self.bar()[tab as usize];
			self.app.click(item);
		}

		/// The node that the host gives back to: the shown one whose handler was set last. Without
		/// one, Android leaves the app.
		fn back_handler(&mut self) -> Option<NodeId> {
			let shown = self.shown();
			let handlers = shown
				.into_iter()
				.filter_map(|id| Some((self.nodes[&id].back?, id)));
			handlers.max().map(|(_, id)| id)
		}

		fn back(&mut self) {
			let handler = self.back_handler().expect("a screen takes back");
			self.app.back(handler, false);
		}

		/// Takes back with a predictive gesture that has moved the screen out.
		fn swipe_back(&mut self) {
			let handler = self.back_handler().expect("a screen takes back");
			self.app.settled_back(handler);
		}
	}

	fn channel(login: &'static str) -> Route {
		Route::Channel {
			login: login.into(),
		}
	}

	#[test]
	fn each_tab_keeps_its_screens_while_another_is_shown() {
		let mut launched = Launched::new();
		assert_eq!(launched.selected(), Tab::Following);
		launched.push(channel("shroud"));
		let screen = launched.app.find_tag("channel-title");
		assert!(screen.is_some());

		launched.tap(Tab::Browse);
		assert_eq!(launched.selected(), Tab::Browse);
		let category = Route::CategoryStreams {
			id: "509658".into(),
			name: "Just Chatting".into(),
		};
		launched.push(category.clone());
		launched.tap(Tab::Settings);
		assert_eq!(launched.selected(), Tab::Settings);

		launched.tap(Tab::Following);
		assert_eq!(launched.selected(), Tab::Following);
		assert_eq!(launched.routes(Tab::Following), [
			Route::Tab(Tab::Following),
			channel("shroud")
		]);
		assert_eq!(launched.routes(Tab::Browse), [
			Route::Tab(Tab::Browse),
			category
		]);
		assert_eq!(launched.app.find_tag("channel-title"), screen);
	}

	#[test]
	fn back_pops_the_tabs_screens_then_shows_the_first_tab_then_leaves_the_app() {
		let mut launched = Launched::new();
		launched.push(channel("shroud"));
		launched.tap(Tab::Browse);
		launched.push(channel("pokimane"));
		launched.push(Route::Report {
			login: "pokimane".into(),
		});

		launched.swipe_back();
		assert_eq!(launched.routes(Tab::Browse), [
			Route::Tab(Tab::Browse),
			channel("pokimane")
		]);
		assert!(launched.app.find_tag("report-title").is_none());
		launched.back();
		assert_eq!(launched.routes(Tab::Browse), [Route::Tab(Tab::Browse)]);
		assert_eq!(launched.selected(), Tab::Browse);

		launched.back();
		assert_eq!(launched.selected(), Tab::Following);
		assert_eq!(
			launched.routes(Tab::Following).last(),
			Some(&channel("shroud"))
		);

		launched.back();
		assert_eq!(launched.routes(Tab::Following), [Route::Tab(
			Tab::Following
		)]);
		assert_eq!(launched.back_handler(), None);
	}

	#[test]
	fn the_navigation_bar_shows_under_the_screens_that_do_not_fill_the_window() {
		let mut launched = Launched::new();
		assert_eq!(launched.bar().len(), Tab::ALL.len());
		for (route, has_bar) in [
			(channel("shroud"), true),
			(
				Route::Player(Playback::Live {
					login: "shroud".into(),
				}),
				false,
			),
			(
				Route::CategoryStreams {
					id: "509658".into(),
					name: "Just Chatting".into(),
				},
				true,
			),
			(Route::Login, false),
			(
				Route::Report {
					login: "shroud".into(),
				},
				false,
			),
		] {
			launched.push(route.clone());
			assert_eq!(!launched.bar().is_empty(), has_bar, "{route:?}");
			launched.back();
			assert_eq!(launched.bar().len(), Tab::ALL.len(), "{route:?}");
		}
	}

	#[test]
	fn a_link_opens_its_screen_over_the_following_tab() {
		let mut launched = Launched::new();
		launched.tap(Tab::Settings);
		launched.follow("https://www.twitch.tv/Shroud");
		assert_eq!(launched.selected(), Tab::Following);
		assert_eq!(launched.routes(Tab::Following), [
			Route::Tab(Tab::Following),
			channel("shroud")
		]);

		launched.follow("https://m.twitch.tv/videos/2345678901");
		assert_eq!(launched.routes(Tab::Following), [
			Route::Tab(Tab::Following),
			Route::Player(Playback::Vod {
				id: "2345678901".into()
			})
		]);
		assert_eq!(launched.bar().len(), 0);
	}

	#[test]
	fn a_malformed_link_leaves_the_app_where_it_is_and_the_next_link_opens() {
		let mut launched = Launched::new();
		launched.tap(Tab::Browse);
		launched.push(channel("shroud"));
		for url in [
			"",
			"https://",
			"https://twitch.tv/%FF",
			"https://twitch.tv/videos/x",
		] {
			launched.follow(url);
			assert_eq!(launched.selected(), Tab::Browse, "{url}");
			assert_eq!(
				launched.routes(Tab::Browse).last(),
				Some(&channel("shroud"))
			);
		}
		launched.follow("https://twitch.tv/pokimane");
		assert_eq!(
			launched.routes(Tab::Following).last(),
			Some(&channel("pokimane"))
		);
	}
}
