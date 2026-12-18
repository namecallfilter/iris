pub(crate) mod fit;
pub(crate) mod screen;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::task::{Poll, Waker};
use std::time::SystemTime;
use std::{convert, future};

use gpui::android::{Environment, ImageLoad, Role};
use gpui::components::IconButton;
use gpui::material_symbols::ACCOUNT_CIRCLE;
use gpui::prelude::*;
use gpui::{
	AnyElement, App, ListAlignment, ListScrollEvent, ListState, Task, WindowAppearance, div, list,
	px, size,
};
use gpui_android_wire::{Axis, DefiniteLength, NodeKind, PropId, ValueSource};

use self::screen::Screen;
use super::{
	AvatarRing, BrowseCategory, CategoryCard, CategoryCardSkeleton, ErrorBanner, ListScroll,
	LoadState, PageHeader, PullToRefresh, ScrollChrome, SectionBody, SectionHeader, StreamCard,
	StreamCardSkeleton, StreamChannel, StreamSort, StreamSortSelector, header_room, refreshable,
};

const PICTURE: &str = "https://cdn/ann.png";

/// What the widgets told the app, in order.
type Log = Rc<RefCell<Vec<String>>>;

fn channel() -> StreamChannel {
	StreamChannel {
		id: "1".into(),
		login: "ann_lee".into(),
		display_name: "Ann Lee".into(),
		avatar_url: None,
		is_partner: true,
		title: "Cooking with fire".into(),
		category_id: "2".into(),
		category: "Food".into(),
		viewer_count: 12_345,
		thumbnail_url: None,
		started_at: None,
	}
}

fn card(channel: StreamChannel, log: &Log) -> StreamCard {
	let record = |what: &'static str| {
		let log = Rc::clone(log);
		move |channel: &StreamChannel, _: &mut _, _: &mut _| {
			log.borrow_mut().push(format!("{what} {}", channel.login));
		}
	};
	StreamCard::new(channel)
		.on_open_stream(record("stream"))
		.on_open_channel(record("channel"))
		.on_open_category(record("category"))
}

#[test]
fn text_takes_the_color_of_the_window_s_appearance() {
	for (appearance, color) in [
		(WindowAppearance::Light, 0x1d1a_20ff),
		(WindowAppearance::Dark, 0xe7e0_e8ff),
	] {
		let screen =
			Screen::with_state(appearance, |_| (), |(), _, _| PageHeader::new("Following"));
		let title = screen.only(|view| view.text == "Following");
		assert_eq!(screen.view(title).text_color, color);
	}
}

#[test]
fn an_avatar_without_a_picture_has_initials() {
	for (name, initials) in [("ann lee marie", "AL"), ("zoë", "Z"), ("  ", "CH")] {
		let screen = Screen::new(move |_, _| AvatarRing::new(name, px(28.)));
		assert_eq!(screen.texts(), [initials]);
	}
}

#[test]
fn an_avatar_has_a_ring_while_the_channel_is_live() {
	let ring = |live| {
		let screen = Screen::new(move |_, _| {
			AvatarRing::new("Ann", px(28.))
				.image_url(Some(PICTURE.into()))
				.live(live)
		});
		screen.has(|view| view.is(PropId::BackgroundGradient))
	};
	assert!(ring(true));
	assert!(!ring(false));
}

#[test]
fn an_avatar_has_a_live_badge_only_when_asked_for_one() {
	let says_live = |badge| {
		let screen = Screen::new(move |_, _| {
			AvatarRing::new("Ann", px(72.))
				.image_url(Some(PICTURE.into()))
				.live_badge(badge)
		});
		screen.says("LIVE")
	};
	assert!(says_live(true));
	assert!(!says_live(false));
}

#[test]
fn an_avatar_s_picture_gives_way_to_initials_if_it_does_not_load() {
	let mut screen =
		Screen::new(|_, _| AvatarRing::new("Ann", px(28.)).image_url(Some(PICTURE.into())));
	let picture = screen.only(|view| view.image == PICTURE);
	assert_eq!(screen.texts(), [] as [&str; 0]);
	assert!(!screen.has(|view| view.is(PropId::BackgroundGradient)));

	screen.app.image_load(picture, PICTURE, ImageLoad::Loading);
	screen.sync();
	assert_eq!(screen.texts(), [] as [&str; 0]);
	assert!(
		screen.has(|view| view.is(PropId::BackgroundGradient)),
		"a skeleton shimmers"
	);

	screen.app.image_load(picture, PICTURE, ImageLoad::Failed);
	screen.sync();
	assert_eq!(screen.texts(), ["A"]);
}

#[test]
fn a_section_shows_its_content_or_why_it_has_none() {
	let failed = || LoadState::Failed("No connection".into());
	for (state, has_content, texts, spins) in [
		(LoadState::Loading, false, vec!["skeleton"], false),
		(LoadState::Loading, true, vec!["content"], true),
		(LoadState::Loaded, false, vec!["Nobody is live"], false),
		(LoadState::Loaded, true, vec!["content"], false),
		(failed(), false, vec!["No connection"], false),
		(failed(), true, vec!["No connection", "content"], false),
	] {
		let screen = Screen::new({
			let state = state.clone();
			move |_, _| {
				SectionBody::new(state.clone(), "skeleton", "Nobody is live")
					.content(has_content.then_some("content"))
			}
		});
		assert_eq!(screen.texts(), texts, "{state:?}, content: {has_content}");
		assert_eq!(
			screen.has(|view| view.role == Some(Role::ProgressIndicator)),
			spins,
			"{state:?}, content: {has_content}"
		);
	}
}

#[test]
fn placeholders_say_nothing_and_shimmer() {
	for draw in [
		|| StreamCardSkeleton::new().into_any_element(),
		|| {
			StreamCardSkeleton::new()
				.without_category()
				.into_any_element()
		},
		|| CategoryCardSkeleton.into_any_element(),
	] as [fn() -> AnyElement; 3]
	{
		let screen = Screen::new(move |_, _| draw());
		assert_eq!(screen.texts(), [] as [&str; 0]);
		assert!(screen.has(|view| view.is(PropId::BackgroundGradient)));
	}
}

#[test]
fn a_stream_card_says_who_streams_what_to_how_many() {
	let screen = Screen::new(|_, _| StreamCard::new(channel()));
	assert_eq!(screen.texts(), [
		"12.3K",
		"AL",
		"Ann Lee",
		"Cooking with fire",
		"Food"
	]);
	assert!(screen.has(|view| view.label == "12345 viewers"));
	assert_eq!(
		screen.all(|view| view.is(PropId::Clickable)),
		screen.all(|view| view.is(PropId::LongPressable)),
		"nothing to open, only the title to hold"
	);

	let screen = Screen::new(|_, _| StreamCard::new(channel()).without_category());
	assert!(!screen.texts().contains(&"Food"));
}

#[test]
fn a_stream_card_fills_in_what_twitch_leaves_empty() {
	let screen = Screen::new(|_, _| {
		StreamCard::new(StreamChannel {
			login: "ann_lee".into(),
			..StreamChannel::default()
		})
	});
	assert_eq!(screen.texts(), ["0", "A", "ann_lee", "Live now", "Live"]);
}

#[test]
fn a_stream_card_s_avatar_has_no_ring() {
	let screen = Screen::new(|_, _| {
		let channel = StreamChannel {
			avatar_url: Some(PICTURE.into()),
			thumbnail_url: Some("https://cdn/live_ann-{width}x{height}.jpg".into()),
			started_at: Some(SystemTime::now()),
			..channel()
		};
		StreamCard::new(channel).with_uptime()
	});
	assert!(screen.says("0m"));
	assert!(screen.has(|view| view.image == PICTURE));
	assert!(!screen.has(|view| view.is(PropId::BackgroundGradient)));
}

#[test]
fn each_part_of_a_stream_card_opens_its_own_screen() {
	let log = Log::default();
	let mut screen = Screen::new({
		let log = Rc::clone(&log);
		move |_, _| card(channel(), &log)
	});
	let badge = screen.only(|view| view.kind == Some(NodeKind::Svg));
	assert_eq!(
		screen.taps("Ann Lee"),
		Some(screen.parent(badge)),
		"the badge opens the channel with its name"
	);
	for part in ["12.3K", "Ann Lee", "AL", "Food", "Cooking with fire"] {
		screen.tap(part);
	}
	assert_eq!(
		*log.borrow(),
		[
			"stream ann_lee",
			"channel ann_lee",
			"channel ann_lee",
			"category ann_lee",
		],
		"the title opens nothing"
	);
}

#[test]
fn a_stream_without_a_category_has_none_to_open() {
	let log = Log::default();
	let screen = Screen::new({
		let log = Rc::clone(&log);
		move |_, _| {
			let channel = StreamChannel {
				category_id: "".into(),
				category: "".into(),
				..channel()
			};
			card(channel, &log)
		}
	});
	assert!(screen.says("Live"));
	assert_eq!(screen.taps("Live"), None);
}

#[test]
fn holding_a_stream_s_title_shows_it_whole_until_a_tap_elsewhere() {
	let title = "Cooking with fire from breakfast to a midnight feast, with recipes from the chat";
	for layout in [convert::identity, StreamCard::without_category] as [fn(_) -> _; 2] {
		let log = Log::default();
		let mut screen = Screen::new({
			let log = Rc::clone(&log);
			move |_, _| {
				let held = StreamChannel {
					id: "2".into(),
					title: title.into(),
					..channel()
				};
				div()
					.child(layout(card(held, &log)))
					.child(layout(card(channel(), &log)))
			}
		});
		screen.long_press(title);
		assert_eq!(screen.all(|view| view.text == title).len(), 2);
		let other = screen.all(|view| view.text == "Cooking with fire");
		assert_eq!(other.len(), 1, "only the title held shows twice");
		// The largest font scale on a phone as wide as most, and a large one on a small phone.
		for (width, font_scale) in [(412., 2.), (360., 1.5)] {
			let phone = Environment {
				viewport_size: size(px(width), px(640.)),
				font_scale,
				..Environment::default()
			};
			assert_eq!(screen.misfits(&phone), [] as [String; 0], "{font_scale}x");
		}

		let tooltip = screen.only(|view| view.kind == Some(NodeKind::Overlay));
		screen.app.click_outside(tooltip);
		screen.sync();
		assert_eq!(screen.all(|view| view.text == title).len(), 1);
		assert!(log.borrow().is_empty(), "holding the title opens nothing");
	}
}

#[test]
fn a_category_card_opens_its_category() {
	let opened = Rc::new(Cell::new(0));
	let mut screen = Screen::new({
		let opened = Rc::clone(&opened);
		move |_, _| {
			let opened = Rc::clone(&opened);
			let category = BrowseCategory {
				id: "2".into(),
				name: "Food".into(),
				box_art_url: Some("https://cdn/2-52x72.jpg".into()),
				viewer_count: 2_000,
			};
			CategoryCard::new(category, move |_, _, _| opened.set(opened.get() + 1))
		}
	});
	assert_eq!(screen.texts(), ["Food", "2K"]);
	assert!(screen.has(|view| view.image == "https://cdn/2-300x400.jpg"));

	screen.tap("2K");
	assert_eq!(opened.get(), 1);
}

#[test]
fn a_name_in_place_of_a_picture_is_not_read_with_the_name_by_it() {
	let screen = Screen::new(|_, _| StreamCard::new(channel()));
	assert_eq!(screen.spoken(), [
		"12.3K",
		"Ann Lee",
		"Cooking with fire",
		"Food"
	]);

	let screen = Screen::new(|_, _| {
		let category = BrowseCategory {
			id: "2".into(),
			name: "Food".into(),
			box_art_url: None,
			viewer_count: 2_000,
		};
		CategoryCard::new(category, |_, _, _| {})
	});
	assert_eq!(screen.texts(), ["Food", "Food", "2K"]);
	assert_eq!(screen.spoken(), ["Food", "2K"]);
}

#[test]
fn a_section_header_folds_its_section_and_opens_it_again() {
	let mut screen = Screen::with_state(
		WindowAppearance::Dark,
		|cx| cx.new(|_| true),
		|expanded, _, cx| {
			let toggled = expanded.clone();
			SectionHeader::new("Live").collapsible(*expanded.read(cx), move |_, _, cx| {
				toggled.update(cx, |expanded, cx| {
					*expanded = !*expanded;
					cx.notify();
				});
			})
		},
	);
	screen.tap("Collapse Live");
	screen.tap("Expand Live");
	assert!(screen.has(|view| view.label == "Collapse Live"));
}

#[test]
fn headers_call_the_app_from_their_buttons() {
	let log = Log::default();
	let mut screen = Screen::new({
		let log = Rc::clone(&log);
		move |_, _| {
			let record = |what: &'static str| {
				let log = Rc::clone(&log);
				move |_: &_, _: &mut _, _: &mut _| log.borrow_mut().push(what.to_owned())
			};
			div()
				.child(
					PageHeader::new("Ann")
						.on_back(record("back"))
						.trailing("Trailing"),
				)
				.child(SectionHeader::new("Videos").action("See all", record("all")))
		}
	});
	assert_eq!(screen.texts(), ["Ann", "Trailing", "Videos", "See all"]);
	screen.tap("Back");
	screen.tap("See all");
	assert_eq!(*log.borrow(), ["back", "all"]);
}

#[test]
fn a_header_s_trailing_button_leaves_what_is_under_it_where_it_is() {
	let top_of_content = |trailing: bool| {
		let mut screen = Screen::new(move |_, _| {
			let header = PageHeader::new("Following");
			let button = IconButton::standard("me", "Me", ACCOUNT_CIRCLE.svg());
			div()
				.flex()
				.flex_col()
				.child(if trailing {
					header.trailing(button)
				} else {
					header
				})
				.child("Content")
		});
		let content = screen.only(|view| view.text == "Content");
		screen.area(&Environment::default(), content).top
	};
	assert_eq!(top_of_content(true), top_of_content(false));
}

#[test]
fn a_header_s_button_and_the_sort_pill_have_room_for_their_touch_targets() {
	let header = Screen::new(|_, _| {
		PageHeader::new("Following").trailing(IconButton::standard(
			"me",
			"Me",
			ACCOUNT_CIRCLE.svg(),
		))
	});
	for mut screen in [header, sort_screen()] {
		let control = screen.only(|view| view.is(PropId::Clickable));
		let room = screen.area(&Environment::default(), screen.parent(control));
		assert!(room.bottom - room.top >= 48., "{:?}", screen.texts());
	}
}

#[test]
fn an_error_is_read_out() {
	let screen = Screen::new(|_, _| ErrorBanner::new("No connection"));
	assert_eq!(screen.spoken(), ["No connection"]);
	assert!(screen.has(|view| view.is(PropId::LiveRegion)));
}

fn sort_screen() -> Screen {
	Screen::with_state(
		WindowAppearance::Dark,
		|cx| cx.new(|_| StreamSort::RecommendedForYou),
		|sort, _, cx| {
			let chosen = sort.clone();
			StreamSortSelector::new(
				"sort",
				*sort.read(cx),
				&[StreamSort::RecommendedForYou, StreamSort::ViewersHighToLow],
				move |sort, _, cx| chosen.write(cx, sort),
			)
		},
	)
}

const RECOMMENDED: &str = "Recommended For You";
const MOST_VIEWERS: &str = "Viewers: High to Low";

#[test]
fn the_sort_selector_shows_and_changes_the_order() {
	let mut screen = sort_screen();
	assert_eq!(screen.texts(), [RECOMMENDED]);

	screen.tap(RECOMMENDED);
	assert_eq!(screen.texts(), [RECOMMENDED, RECOMMENDED, MOST_VIEWERS]);
	let selected = screen.only(|view| view.is(PropId::Selected));
	assert!(screen.view(selected).is(PropId::Clickable));

	screen.take_haptics();
	screen.tap(MOST_VIEWERS);
	assert_eq!(screen.texts(), [MOST_VIEWERS]);
	assert_eq!(screen.take_haptics(), 1);
}

#[test]
fn the_sort_menu_closes_without_a_change() {
	let mut screen = sort_screen();
	screen.tap(RECOMMENDED);
	let menu = screen.only(|view| view.kind == Some(NodeKind::Overlay));
	screen.app.click_outside(menu);
	screen.sync();
	assert_eq!(screen.texts(), [RECOMMENDED]);

	screen.tap(RECOMMENDED);
	screen.take_haptics();
	let selected = screen.only(|view| view.is(PropId::Selected));
	screen.app.click(selected);
	screen.sync();
	assert_eq!(screen.texts(), [RECOMMENDED]);
	assert_eq!(screen.take_haptics(), 0);
}

const ROWS: usize = 40;

/// A list with its header, its pull to refresh and the rows in sight that it told the app of. Its
/// first row leaves room for the header.
fn list_screen(on_refresh: impl Fn(&mut App) -> Task<()> + 'static) -> (Screen, Log) {
	let log = Log::default();
	let screen = Screen::with_state(
		WindowAppearance::Dark,
		{
			let log = Rc::clone(&log);
			move |cx| {
				let state = ListState::new(ROWS, ListAlignment::Top, px(0.));
				let scroll = cx.new(|cx| ListScroll::new(&state, cx));
				cx.subscribe(&scroll, move |_, event: &ListScrollEvent, _| {
					log.borrow_mut().push(format!("{:?}", event.visible_range));
				})
				.detach();
				let refresh = cx.new(|cx| PullToRefresh::new(&scroll, on_refresh, cx));
				(state, scroll, refresh)
			}
		},
		|(state, scroll, refresh), window, cx| {
			let header = scroll.clone();
			let rows = list(state.clone(), move |row, _, cx| {
				if row == 0 {
					header_room(header.read(cx), PageHeader::MAIN_GAP).into_any_element()
				} else {
					div().child(format!("row {row}")).into_any_element()
				}
			});
			ScrollChrome::new(scroll, PageHeader::new("Following")).child(refreshable(
				rows.size_full(),
				refresh,
				window,
				cx,
			))
		},
	);
	(screen, log)
}

fn scroll(screen: &mut Screen, first: u32) {
	let rows = screen.only(|view| view.kind == Some(NodeKind::List));
	let version = screen.view(rows).version;
	if first == 0 {
		screen.app.list_at_start(rows, version, 0..8);
	} else {
		screen.app.list_scroll(rows, version, first..first + 8, 0.);
	}
	screen.sync();
}

/// Phones whose fonts are at their own size and at twice that.
fn font_scales() -> [Environment; 2] {
	[1., 2.].map(|font_scale| Environment {
		viewport_size: size(px(412.), px(915.)),
		font_scale,
		..Environment::default()
	})
}

#[test]
fn a_list_far_from_its_top_has_a_button_back() {
	let (mut screen, log) = list_screen(|_| Task::ready(()));
	let button = |screen: &Screen| screen.has(|view| view.label == "Scroll to top");
	scroll(&mut screen, 3);
	assert!(!button(&screen));
	scroll(&mut screen, 20);
	assert!(button(&screen));
	scroll(&mut screen, 3);
	assert!(button(&screen), "it stays until the top is near");
	scroll(&mut screen, 0);
	assert!(!button(&screen));
	assert_eq!(*log.borrow(), ["3..11", "20..28", "3..11", "0..8"]);

	scroll(&mut screen, 20);
	screen.tap("Scroll to top");
	assert_eq!(screen.view(screen.list()).animated_to, Some(0));
	assert!(button(&screen), "it stays until the list is at its top");
	scroll(&mut screen, 0);
	assert!(!button(&screen));
}

#[test]
fn the_header_slides_out_by_its_height_as_the_list_scrolls_down_and_back_as_it_scrolls_up() {
	let (mut screen, _) = list_screen(|_| Task::ready(()));
	let header = screen.only(|view| view.is(PropId::TrackedFrame));
	let slides = screen.only(|view| view.slides.is_some());
	let (value, hidden) = screen.view(slides).slides.unwrap();
	assert_eq!(hidden, DefiniteLength::Fraction(-1.));
	assert_eq!(screen.sources[&value], ValueSource::ScrollMovement {
		axis: Axis::Vertical,
		min: 0.,
		max: 64.
	});
	for phone in font_scales() {
		let header = screen.area(&phone, header);
		let height = header.bottom - header.top;
		assert_eq!(screen.view(slides).slides_relative_to, Some(height));
	}
}

#[test]
fn the_list_starts_and_is_pulled_under_the_header_as_tall_as_its_text_makes_it() {
	let (mut screen, _) = list_screen(|_| Task::ready(()));
	screen.fill_lists();
	let header = screen.only(|view| view.is(PropId::TrackedFrame));
	let first = screen.only(|view| view.text == "row 1");
	let mut heights = Vec::new();
	for phone in font_scales() {
		let header = screen.area(&phone, header);
		let first = screen.area(&phone, first);
		assert_eq!(first.top, header.bottom + f32::from(PageHeader::MAIN_GAP));
		assert_eq!(screen.view(screen.list()).refresh_offset, header.bottom);
		heights.push(header.bottom - header.top);
	}
	assert!(
		heights[0] < heights[1],
		"the title grows with the font scale"
	);
}

#[test]
fn a_pull_loads_again_until_it_is_done() {
	let done = Rc::new(Cell::new(false));
	let waker = Rc::new(RefCell::new(None::<Waker>));
	let refreshes = Rc::new(Cell::new(0));
	let (mut screen, _) = list_screen({
		let (done, waker) = (Rc::clone(&done), Rc::clone(&waker));
		let refreshes = Rc::clone(&refreshes);
		move |cx| {
			refreshes.set(refreshes.get() + 1);
			let (done, waker) = (Rc::clone(&done), Rc::clone(&waker));
			cx.spawn(async move |_| {
				future::poll_fn(|cx| {
					waker.replace(Some(cx.waker().clone()));
					if done.get() {
						Poll::Ready(())
					} else {
						Poll::Pending
					}
				})
				.await;
			})
		}
	});
	assert!(!screen.refreshes());

	screen.pull();
	assert_eq!(refreshes.get(), 1);
	assert!(screen.refreshes());
	assert_eq!(screen.take_haptics(), 1);

	done.set(true);
	waker.take().expect("the load waits").wake();
	screen.app.run_until_parked();
	screen.sync();
	assert!(!screen.refreshes());
}
