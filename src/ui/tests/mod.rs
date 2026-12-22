pub(crate) mod fit;
pub(crate) mod screen;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::task::{Poll, Waker};
use std::time::{Instant, SystemTime};
use std::{convert, future};

use gpui::android::{Environment, ImageLoad, NodeId, Role};
use gpui::components::IconButton;
use gpui::material_symbols::ACCOUNT_CIRCLE;
use gpui::prelude::*;
use gpui::{
	AnyElement, App, ListAlignment, ListScrollEvent, ListState, Task, WindowAppearance, div, list,
	px,
};
use gpui_android_wire::{Axis, DefiniteLength, FrameQuantity, NodeKind, PropId, ValueSource};

use self::screen::{Screen, phone_screen};
use super::{
	AvatarRing, BrowseCategory, CategoryCard, CategoryCardSkeleton, ErrorBanner, ListScroll,
	LoadState, PageHeader, PullToRefresh, ScrollChrome, SectionBody, SectionHeader, StreamCard,
	StreamCardSkeleton, StreamChannel, StreamSort, StreamSortSelector, TITLE_TOOLTIP_STAYS,
	header_room, refreshable,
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
	assert!(screen.has(|view| view.label == "Ann Lee, 12345 viewers"));
	assert_eq!(
		screen.all(|view| view.is(PropId::Clickable)),
		[] as [NodeId; 0],
		"nothing to open"
	);
	assert_eq!(
		screen.all(|view| view.is(PropId::LongPressable)).len(),
		1,
		"only the title to hold"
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
	for part in ["12.3K", "Ann Lee", "AL", "Cooking with fire", "Food"] {
		screen.tap(part);
	}
	assert_eq!(*log.borrow(), [
		"stream ann_lee",
		"channel ann_lee",
		"channel ann_lee",
		"stream ann_lee",
		"category ann_lee",
	]);
}

#[test]
fn the_space_around_what_a_stream_card_shows_opens_the_stream() {
	let title = "Fire";
	for layout in [convert::identity, StreamCard::with_uptime] as [fn(_) -> _; 2] {
		let log = Log::default();
		let mut screen = Screen::new({
			let log = Rc::clone(&log);
			move |_, _| {
				let live = StreamChannel {
					title: title.into(),
					started_at: Some(SystemTime::now()),
					..channel()
				};
				layout(card(live, &log))
			}
		});
		let name = screen.taps("Ann Lee").expect("the channel opens");
		let category = screen.taps("Food").expect("the category opens");
		for beside in [name, category] {
			let card = screen.taps_around(beside);
			screen.app.click(card);
		}
		assert_eq!(*log.borrow(), ["stream ann_lee", "stream ann_lee"]);

		let phone = phone_screen(412., 640., 1.);
		let title = screen.only(|view| view.text == title);
		let title = screen.area(&phone, title);
		for (link, name) in [(name, "the channel"), (category, "the category")] {
			let shown = screen.area(&phone, link);
			let touched = screen.touch_area(&phone, link);
			assert!(
				touched.left >= shown.left && touched.right <= shown.right,
				"{name} takes taps beside it: {touched:?} around {shown:?}"
			);
			assert!(
				touched.bottom <= title.top || touched.top >= title.bottom,
				"{name} takes taps on the title's line: {touched:?} over {title:?}"
			);
			assert!(
				touched.bottom - touched.top >= 24.,
				"{name} is hard to hit: {touched:?}"
			);
		}
	}
}

#[test]
fn a_stream_card_s_category_beside_its_uptime_is_only_as_wide_as_its_name() {
	let live = StreamChannel {
		started_at: Some(SystemTime::now()),
		..channel()
	};
	let mut screen = Screen::new(move |_, _| card(live.clone(), &Log::default()).with_uptime());
	let phone = phone_screen(412., 640., 1.);
	let category = screen.taps("Food").expect("the category opens");
	let uptime = screen.only(|view| view.label == "Live for 0m");
	let (category, uptime) = (screen.area(&phone, category), screen.area(&phone, uptime));
	// "Food" takes about 30 dp, and the room up to the uptime over 200.
	assert!(
		category.right - category.left < 60.,
		"{category:?} stretches toward {uptime:?}"
	);
}

#[test]
fn a_stream_without_a_category_has_none_to_open() {
	let log = Log::default();
	let mut screen = Screen::new({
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
	screen.tap("Live");
	assert_eq!(*log.borrow(), ["stream ann_lee"]);
}

#[test]
fn holding_a_stream_s_title_shows_it_whole_for_a_moment_or_until_another_is_held() {
	let title = "Cooking with fire from breakfast to a midnight feast, with recipes from the chat";
	let other = "Baking bread all afternoon, then a pie, then whatever the chat asks for next";
	let shown = |screen: &Screen, text: &str| screen.all(|view| view.text == text).len();
	for layout in [convert::identity, StreamCard::without_category] as [fn(_) -> _; 2] {
		let log = Log::default();
		let mut screen = Screen::new({
			let log = Rc::clone(&log);
			move |_, _| {
				let titled = |id: &str, title: &str| {
					let held = StreamChannel {
						id: id.into(),
						title: title.into(),
						..channel()
					};
					layout(card(held, &log))
				};
				div()
					.child(titled("2", title))
					.child(titled("3", other))
					.child(layout(card(channel(), &log)))
			}
		});
		screen.long_press(title);
		assert_eq!(shown(&screen, title), 2);
		assert_eq!(shown(&screen, other), 1, "only the title held shows twice");
		assert_eq!(shown(&screen, "Cooking with fire"), 1);
		// The largest font scale on a phone as wide as most, and a large one on a small phone.
		for (width, font_scale) in [(412., 2.), (360., 1.5)] {
			let phone = phone_screen(width, 640., font_scale);
			assert_eq!(screen.misfits(&phone), [] as [String; 0], "{font_scale}x");
		}

		let held = Instant::now();
		screen.long_press(other);
		assert_eq!(shown(&screen, title), 1, "one title shows whole at a time");
		assert_eq!(shown(&screen, other), 2);
		screen.until(|screen| shown(screen, other) == 1);
		assert!(
			held.elapsed() >= TITLE_TOOLTIP_STAYS,
			"the title stays long enough to read"
		);
		assert!(log.borrow().is_empty(), "holding a title opens nothing");
	}
}

#[test]
fn a_tap_elsewhere_closes_the_whole_title_and_still_does_what_it_lands_on() {
	let log = Log::default();
	let mut screen = Screen::new({
		let log = Rc::clone(&log);
		move |_, _| card(channel(), &log)
	});
	screen.long_press("Cooking with fire");
	let tooltip = screen.only(|view| view.kind == Some(NodeKind::Overlay));
	assert!(
		!screen.view(tooltip).is(PropId::OverlayModal),
		"a modal tooltip takes the tap"
	);

	screen.app.click_outside(tooltip);
	screen.tap("Food");
	assert!(!screen.has(|view| view.kind == Some(NodeKind::Overlay)));
	assert_eq!(*log.borrow(), ["category ann_lee"]);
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
fn the_sort_pill_leaves_room_for_its_touch_target_in_the_row_of_a_list_it_is_in() {
	let mut screen = sort_screen();
	let phone = Environment::default();
	let pill = screen.only(|view| view.is(PropId::Clickable));
	let selector = screen.area(&phone, screen.parent(screen.parent(pill)));
	let pill = screen.area(&phone, pill);
	let middle = f32::midpoint(pill.top, pill.bottom);
	assert!(selector.top <= middle - 24. && middle + 24. <= selector.bottom);
}

#[test]
fn an_error_is_read_out() {
	let screen = Screen::new(|_, _| ErrorBanner::new("No connection"));
	assert_eq!(screen.spoken(), ["No connection"]);
	assert!(screen.has(|view| view.is(PropId::LiveRegion)));
}

fn sort_screen() -> Screen {
	sort_screen_in(WindowAppearance::Dark)
}

fn sort_screen_in(appearance: WindowAppearance) -> Screen {
	Screen::with_state(
		appearance,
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
fn the_selected_order_is_in_the_purple_of_the_primary_container() {
	for (appearance, color) in [
		(WindowAppearance::Light, 0x4a34_71ff),
		(WindowAppearance::Dark, 0xecdc_ffff),
	] {
		let mut screen = sort_screen_in(appearance);
		screen.tap(RECOMMENDED);
		let shown = screen.all(|view| view.text == RECOMMENDED);
		let [_, selected] = shown[..] else {
			panic!("the pill and the menu say the order, not {shown:?}");
		};
		assert_eq!(screen.view(selected).text_color, color);
	}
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
	[1., 2.].map(|font_scale| phone_screen(412., 915., font_scale))
}

#[test]
fn a_list_tells_the_app_which_rows_are_in_sight() {
	let (mut screen, log) = list_screen(|_| Task::ready(()));
	for first in [3, 20, 3, 0] {
		scroll(&mut screen, first);
	}
	assert_eq!(*log.borrow(), ["3..11", "20..28", "3..11", "0..8"]);
}

#[test]
fn the_header_slides_out_by_its_height_as_the_list_scrolls_down_and_back_as_it_scrolls_up() {
	let (mut screen, _) = list_screen(|_| Task::ready(()));
	let header = screen.only(|view| view.is(PropId::TrackedFrame));
	let slides = screen.only(|view| view.slides.is_some());
	let (value, hidden) = screen.view(slides).slides.unwrap();
	let ValueSource::ScrollMovementToFrame {
		axis,
		quantity,
		scale,
		offset,
		..
	} = screen.sources[&value]
	else {
		panic!("the list moves the header's value up to the length of a frame");
	};
	assert_eq!(
		(axis, quantity, scale, offset),
		(Axis::Vertical, FrameQuantity::Height, 1., 0.)
	);
	let until = screen.view(slides).slides_until.unwrap();
	assert_eq!(hidden, DefiniteLength::Dp(-until), "one for one");
	for phone in font_scales() {
		let header = screen.area(&phone, header);
		assert!(until >= header.bottom - header.top);
	}
}

#[test]
fn accessibility_services_are_told_that_a_pulled_list_refreshes() {
	let (screen, _) = list_screen(|_| Task::ready(()));
	assert_eq!(screen.view(screen.list()).refresh_label, "Refreshing");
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
