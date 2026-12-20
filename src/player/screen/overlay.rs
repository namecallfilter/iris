use std::f32::consts::FRAC_1_SQRT_2;
use std::time::{Duration, SystemTime};

use gpui::android::{
	Accessibility, AccessibleElement, Animated, CubicBezier, DoubleTapEvent, GestureElement,
	LiveRegion, MeasuredElement, RippleElement, Role, TimedContent, Timing, TouchTargetElement,
	TransitionElement, WindowExt,
};
use gpui::components::{
	Button, LoadingIndicator, RichTooltip, SheetState, TooltipBox, TooltipState, TypeStyleExt,
};
use gpui::material_symbols::{
	ARROW_BACK, CATEGORY, CHAT, FAST_FORWARD, FULLSCREEN, FULLSCREEN_EXIT, HEADPHONES,
	KEYBOARD_ARROW_DOWN, PAUSE, PICTURE_IN_PICTURE_ALT, PLAY_ARROW, REFRESH, SETTINGS, SPEED,
	Symbol, VISIBILITY,
};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, Bounds, ClickEvent, Div, Edges, Entity, EventEmitter, FontWeight, Pixels,
	SharedString, Stateful, Subscription, Svg, Task, Window, black, div, linear_color_stop,
	linear_gradient, px, relative, white,
};

use super::format::{clock, long_clock};
use super::is_landscape;
use super::problem::Problem;
use super::quality_sheet::quality_sheet;
use super::seek_bar::{SeekBar, Skip};
use super::watching::{Show, Watching};
use crate::player::hls::QualitySelection;
use crate::player::{PlayerController, PlayerState};
use crate::settings::PreferencesStore;
use crate::ui::{AvatarRing, color_scheme, grouped, live_dot, radius, spacing, typography};

/// How long the controls stay after the user last used them, while the program plays.
pub(super) const CONTROLS_STAY: Duration = Duration::from_secs(3);
/// How long what a double tap did is shown.
const SKIP_STAYS: Duration = Duration::from_millis(600);
/// How large a button over the video is.
const CONTROL: Pixels = px(48.);
/// How large the picture of the channel is in the header.
const AVATAR: Pixels = px(40.);
/// The least room above and under the controls over a video that fills the screen.
const END_MARGIN: Pixels = spacing::SM;
/// The least room at each side of the controls over a video that fills the screen.
const SIDE_MARGIN: Pixels = spacing::LG;

/// What is over the video: the controls, which a tap shows and which hide by themselves, and what
/// keeps the video from playing.
pub(super) struct Overlay {
	player: Entity<PlayerController>,
	watching: Entity<Watching>,
	preferences: Entity<PreferencesStore>,
	/// Is `None` for a stream.
	seek_bar: Option<Entity<SeekBar>>,
	is_chat_open: bool,
	are_controls_shown: bool,
	state: Option<PlayerState>,
	bounds: Bounds<Pixels>,
	/// What the last double tap did, for a moment.
	skipped: Option<Skip>,
	quality_sheet: Option<Entity<SheetState>>,
	/// Whether the whole title is shown over the line that cuts it short.
	title_tooltip: Entity<TooltipState>,
	controls_timer: Task<()>,
	/// What renders the overlay again once the next second of the stream's uptime passes, which
	/// each render that shows the uptime asks for again.
	uptime_tick: Option<Task<()>>,
	skip_timer: Task<()>,
	sheet_closing: Task<()>,
	_subscriptions: Vec<Subscription>,
}

/// What the user wants that is not the player's to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OverlayEvent {
	Minimize,
	OpenChannel,
	OpenCategory,
	/// Turn the screen, so that the video fills it or no longer does.
	Rotate,
	ToggleChat,
}

impl EventEmitter<OverlayEvent> for Overlay {}

impl Overlay {
	pub fn new(
		player: Entity<PlayerController>, watching: Entity<Watching>,
		seek_bar: Option<Entity<SeekBar>>, preferences: Entity<PreferencesStore>,
		window: &mut Window, cx: &mut Context<Self>,
	) -> Self {
		let title_tooltip = cx.new(|_| TooltipState::new(/* persistent= */ false));
		let mut subscriptions = vec![
			cx.observe_in(&player, window, |this, player, window, cx| {
				this.player_changed(&player, window, cx);
			}),
			cx.observe(&watching, |_, _, cx| cx.notify()),
			cx.observe_in(&title_tooltip, window, |this, _, window, cx| {
				this.show_controls(window, cx);
			}),
		];
		subscriptions.extend(
			(seek_bar.iter()).map(|bar| cx.observe_in(bar, window, Self::seek_bar_changed)),
		);
		let mut this = Self {
			state: player.read(cx).state(cx),
			player,
			watching,
			preferences,
			seek_bar,
			is_chat_open: false,
			are_controls_shown: true,
			bounds: Bounds::default(),
			skipped: None,
			quality_sheet: None,
			title_tooltip,
			controls_timer: Task::ready(()),
			uptime_tick: None,
			skip_timer: Task::ready(()),
			sheet_closing: Task::ready(()),
			_subscriptions: subscriptions,
		};
		this.show_controls(window, cx);
		this
	}

	/// Says whether the chat is open beside the video.
	pub fn set_chat_open(&mut self, is_open: bool, cx: &mut Context<Self>) {
		self.is_chat_open = is_open;
		cx.notify();
	}

	/// Shows the controls, and hides them once the user leaves them alone.
	pub fn show_controls(&mut self, window: &Window, cx: &mut Context<Self>) {
		self.are_controls_shown = true;
		self.restart_controls_timer(window, cx);
		cx.notify();
	}

	fn restart_controls_timer(&mut self, window: &Window, cx: &Context<Self>) {
		let stay = window.recommended_timeout(CONTROLS_STAY, TimedContent {
			controls: true,
			icons: true,
			text: true,
		});
		self.controls_timer = cx.spawn(async move |this, cx| {
			cx.background_executor().timer(stay).await;
			// The timer ends with what it hides.
			let _ = this.update(cx, |this, cx| {
				let is_used = this.quality_sheet.is_some()
					|| this.is_seeking(cx)
					|| this.title_tooltip.read(cx).is_visible();
				if this.state == Some(PlayerState::Playing) && !is_used {
					this.are_controls_shown = false;
					cx.notify();
				}
			});
		});
	}

	fn toggle_controls(&mut self, window: &Window, cx: &mut Context<Self>) {
		if self.are_controls_shown {
			self.are_controls_shown = false;
			cx.notify();
		} else {
			self.show_controls(window, cx);
		}
	}

	fn is_seeking(&self, cx: &App) -> bool {
		let bar = self.seek_bar.as_ref();
		bar.is_some_and(|bar| bar.read(cx).is_seeking(cx))
	}

	fn player_changed(
		&mut self, player: &Entity<PlayerController>, window: &mut Window, cx: &mut Context<Self>,
	) {
		let state = player.read(cx).state(cx);
		if state != self.state {
			self.state = state;
			match state {
				Some(PlayerState::Ended | PlayerState::Failed) => self.are_controls_shown = true,
				_ => self.restart_controls_timer(window, cx),
			}
		}
		cx.notify();
	}

	fn seek_bar_changed(
		&mut self, _: Entity<SeekBar>, window: &mut Window, cx: &mut Context<Self>,
	) {
		if self.is_seeking(cx) {
			self.restart_controls_timer(window, cx);
		}
		cx.notify();
	}

	/// Skips a video back or ahead by the half of it that the user double tapped, and shows or hides
	/// the chat beside a stream by its right half.
	fn double_tapped(&mut self, event: DoubleTapEvent, cx: &mut Context<Self>) {
		let is_right = event.position.x >= self.bounds.center().x;
		let Some(bar) = &self.seek_bar else {
			if is_right {
				cx.emit(OverlayEvent::ToggleChat);
			}
			return;
		};
		let skip = if is_right { Skip::Ahead } else { Skip::Back };
		bar.update(cx, |bar, cx| bar.skip(skip, cx));
		self.skipped = Some(skip);
		self.skip_timer = cx.spawn(async move |this, cx| {
			cx.background_executor().timer(SKIP_STAYS).await;
			// The timer ends with what it hides.
			let _ = this.update(cx, |this, cx| {
				this.skipped = None;
				cx.notify();
			});
		});
		cx.notify();
	}

	fn select_quality(&mut self, quality: QualitySelection, cx: &mut Context<Self>) {
		(self.player).update(cx, |player, cx| player.select_quality(quality, cx));
		if let Some(sheet) = &self.quality_sheet {
			let hidden = sheet.update(cx, SheetState::hide);
			self.sheet_closing = cx.spawn(async move |this, cx| {
				hidden.await;
				// The sheet is gone along with the overlay.
				let _ = this.update(cx, |this, cx| {
					this.quality_sheet = None;
					cx.notify();
				});
			});
		}
	}

	/// What a control does, after which the controls stay for as long as if they had just been
	/// shown.
	fn does(
		action: impl Fn(&mut Self, &mut Context<Self>) + 'static, cx: &Context<Self>,
	) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
		cx.listener(move |this, _: &ClickEvent, window, cx| {
			this.show_controls(window, cx);
			action(this, cx);
		})
	}

	fn asks(
		event: OverlayEvent, cx: &Context<Self>,
	) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
		Self::does(move |_, cx| cx.emit(event), cx)
	}

	fn header(&self, cx: &Context<Self>) -> Div {
		let show = self.watching.read(cx).show();
		let (label, icon) = leave(self.preferences.read(cx));
		let shows_video = self.player.read(cx).quality(cx) != QualitySelection::AudioOnly;
		let picture_in_picture = shows_video.then(|| {
			let icon = PICTURE_IN_PICTURE_ALT.svg();
			let enter = Self::does(
				|this, cx| this.player.read(cx).enter_picture_in_picture(cx),
				cx,
			);
			control("picture-in-picture", "Picture-in-picture", icon).on_click(enter)
		});
		let open_sheet = Self::does(
			|this, cx| {
				let sheet = cx.new(|cx| SheetState::new(cx).skip_partially_expanded());
				this.quality_sheet = Some(sheet);
			},
			cx,
		);
		div()
			.flex()
			.items_center()
			.px(spacing::XS)
			.child(
				control("minimize", label, icon.svg())
					.on_click(Self::asks(OverlayEvent::Minimize, cx)),
			)
			.child(self.who_and_what(show, cx))
			.children(picture_in_picture)
			.child(control("quality", "Video quality", SETTINGS.svg()).on_click(open_sheet))
	}

	fn who_and_what(&self, show: &Show, cx: &Context<Self>) -> Stateful<Div> {
		let tag = if show.is_live() {
			"live-title"
		} else {
			"vod-title"
		};
		let title = show.title();
		// A long press shows the whole title, and opens no channel.
		let title = TooltipBox::new(&self.title_tooltip, RichTooltip::new().child(title.clone()))
			.child(
				div()
					.test_tag(tag)
					.flex_1()
					.min_w_0()
					.type_style(typography::CARD_TITLE)
					.text_color(white().opacity(0.85))
					.truncate()
					.child(title),
			);
		let Some(channel) = show.channel() else {
			return div().id("channel").flex_1().min_w_0().child(title);
		};
		let name = channel.name().clone();
		div()
			.id("channel")
			.flex()
			.flex_1()
			.min_w_0()
			.items_center()
			.gap(spacing::MD)
			.min_h(px(48.))
			.pr(spacing::SM)
			.rounded(radius::MD)
			.ripple(white().opacity(0.2))
			.accessibility(|channel| channel.role(Role::Button).click_label("Open the channel"))
			.on_click(Self::asks(OverlayEvent::OpenChannel, cx))
			.child(AvatarRing::new(name.clone(), AVATAR).image_url(channel.avatar_url.clone()))
			.child(
				div()
					.flex_1()
					.min_w_0()
					.child(
						div()
							.type_style(typography::CARD_NAME)
							.font_weight(FontWeight::EXTRA_BOLD)
							.truncate()
							.child(name),
					)
					.child(title),
			)
	}

	/// The chips under the header: whether only the sound plays, and the category, which opens its
	/// streams, unless a problem needs the room.
	fn chips(&self, is_problem: bool, cx: &Context<Self>) -> Option<Div> {
		let channel = self.watching.read(cx).show().channel();
		let category = channel.map(|channel| &channel.category);
		let category = category.filter(|category| !is_problem && !category.is_empty());
		let category = category.map(|category| {
			let icon = CATEGORY.svg_filled();
			chip(icon, category.clone())
				.id("category")
				.max_w_full()
				.touch_target(px(48.))
				.ripple(white().opacity(0.2))
				.accessibility(|chip| chip.role(Role::Button).click_label("Open the category"))
				.on_click(Self::asks(OverlayEvent::OpenCategory, cx))
		});
		let audio = self.is_audio_only(cx).then(|| {
			let icon = HEADPHONES.svg();
			chip(icon, "Audio only".into())
		});
		if category.is_none() && audio.is_none() {
			return None;
		}
		let chips = div()
			.flex()
			.flex_wrap()
			.gap(spacing::SM)
			// Under the channel's name, past the button before the picture.
			.pl(spacing::XS + CONTROL + AVATAR + spacing::MD - spacing::SM)
			.pr(spacing::LG)
			.children(category)
			.children(audio);
		Some(chips)
	}

	fn footer(&self, window: &Window, cx: &Context<Self>) -> Div {
		let is_landscape = is_landscape(window);
		let chat = is_landscape.then(|| {
			let label = if self.is_chat_open {
				"Hide chat"
			} else {
				"Show chat"
			};
			control("chat", label, CHAT.svg()).on_click(Self::asks(OverlayEvent::ToggleChat, cx))
		});
		let (label, icon) = if is_landscape {
			("Exit landscape", FULLSCREEN_EXIT)
		} else {
			("Enter landscape", FULLSCREEN)
		};
		let footer = div()
			.flex()
			.items_center()
			.gap(spacing::XS)
			.pl(spacing::LG)
			.pr(spacing::XS);
		match &self.seek_bar {
			Some(bar) => footer.child(bar.clone()),
			None => footer.children(self.stats(cx)).children([
				control("live-edge", "Go to live", FAST_FORWARD.svg_filled()).on_click(Self::does(
					|this, cx| this.player.update(cx, PlayerController::seek_to_live),
					cx,
				)),
				control("refresh", "Refresh player", REFRESH.svg()).on_click(Self::does(
					|this, cx| this.player.update(cx, PlayerController::retry),
					cx,
				)),
			]),
		}
		.children(chat)
		.child(control("rotate", label, icon.svg()).on_click(Self::asks(OverlayEvent::Rotate, cx)))
	}

	/// How the stream does: since when, for how many, and how far behind the broadcast.
	fn stats(&self, cx: &App) -> Option<Div> {
		let channel = self.watching.read(cx).show().channel()?;
		let (shown, read) = self.player.read(cx).latency(cx).map_or_else(
			|| ("--".to_owned(), "Latency not known".to_owned()),
			|latency| {
				let seconds = latency.as_secs_f32();
				(
					format!("{seconds:.1}s"),
					format!("{seconds:.1} seconds behind"),
				)
			},
		);
		let stat = |icon: Div, text: String, label: String| {
			div()
				.flex()
				.items_center()
				.gap(px(6.))
				.accessibility(|stat| stat.label(label))
				.child(icon)
				.child(text)
		};
		let icon = |icon: Svg| {
			div()
				.flex_none()
				.accessibility(Accessibility::hidden)
				.child(icon.size(px(16.)).text_color(white()))
		};
		let uptime = self.live_for(cx).map(|live_for| {
			let uptime = long_clock(live_for);
			let label = format!("Live for {uptime}");
			stat(live_dot(px(8.)), uptime, label)
		});
		let viewers = grouped(channel.viewer_count);
		let label = format!("{viewers} viewers");
		let viewers = stat(icon(VISIBILITY.svg()), viewers, label);
		let latency = div()
			.test_tag("latency")
			.id("latency")
			.flex()
			.items_center()
			.gap(px(6.))
			.accessibility(|latency| latency.label(read))
			.child(icon(SPEED.svg()))
			.child(shown);
		let stats = div()
			.flex()
			.flex_wrap()
			.flex_1()
			.min_w_0()
			.items_center()
			.gap_x(spacing::MD)
			.gap_y(spacing::XS)
			.type_style(typography::TILE_LABEL)
			.font_weight(FontWeight::EXTRA_BOLD)
			.children(uptime)
			.child(viewers)
			.child(latency);
		Some(stats)
	}

	/// What is in the middle of the video whether or not the controls are shown.
	fn notice(&self, cx: &Context<Self>) -> Option<AnyElement> {
		let show = self.watching.read(cx).show();
		let retry = |label: &'static str| {
			Button::filled("retry", label)
				.icon(REFRESH.svg())
				.on_click(Self::does(
					|this, cx| this.player.update(cx, PlayerController::retry),
					cx,
				))
		};
		let target = (self.seek_bar.as_ref()).and_then(|bar| bar.read(cx).target());
		let player = self.player.read(cx);
		let notice = match self.state? {
			PlayerState::Failed => {
				let problem = Problem::of(player.error()?, show);
				message(problem.title, Some(problem.advice), retry("Try again"))
			}
			PlayerState::Ended if show.is_live() => {
				message("The stream has ended".into(), None, retry("Check again"))
			}
			PlayerState::Buffering => {
				let label = target.map_or_else(
					|| "Loading".to_owned(),
					|target| format!("Going to {}", clock(target)),
				);
				div()
					.flex()
					.flex_col()
					.items_center()
					.gap(spacing::SM)
					.child(LoadingIndicator::indeterminate("buffering", label.clone()).contained())
					.when(target.is_some(), |waiting| waiting.child(pill(label)))
			}
			_ => return None,
		};
		Some(notice.into_any_element())
	}

	fn play_button(&self, cx: &Context<Self>) -> Stateful<Div> {
		let (label, icon) = if self.state == Some(PlayerState::Playing) {
			("Pause", PAUSE)
		} else {
			("Play", PLAY_ARROW)
		};
		let toggle = Self::does(
			|this, cx| this.player.update(cx, PlayerController::toggle_playing),
			cx,
		);
		div()
			.id("play")
			.flex()
			.flex_none()
			.items_center()
			.justify_center()
			.size(px(56.))
			.rounded_full()
			.bg(black().opacity(0.4))
			.ripple(white().opacity(0.2))
			.accessibility(|play| play.role(Role::Button).label(label))
			.child(icon.svg_filled().size(px(32.)).text_color(white()))
			.on_click(toggle)
	}

	fn ad(&self, margins: Edges<Pixels>, cx: &App) -> Option<Div> {
		let ad = self.player.read(cx).ad(cx)?;
		let text = format!(
			"Ad {} of {} · {}",
			ad.current,
			ad.total,
			clock(ad.remaining)
		);
		Some(
			pill(text)
				.test_tag("ad")
				.absolute()
				// Just above the footer, where it starts.
				.left(margins.left + spacing::LG)
				.bottom(margins.bottom + CONTROL + spacing::SM),
		)
	}

	/// How long the stream has been live, unless it is a video or Twitch has not said when it
	/// started.
	fn live_for(&self, cx: &App) -> Option<Duration> {
		let show = self.watching.read(cx).show();
		show.channel()
			.filter(|_| show.is_live())?
			.live_for(SystemTime::now())
	}

	/// Renders the overlay again once the next second of the stream's uptime passes, if the controls
	/// that show it are shown. An overlay that is no longer rendered asks for no more.
	fn tick_uptime(&mut self, are_controls_shown: bool, cx: &mut Context<Self>) {
		const SECOND: Duration = Duration::from_secs(1);
		let Some(live_for) = self.live_for(cx).filter(|_| are_controls_shown) else {
			self.uptime_tick = None;
			return;
		};
		if self.uptime_tick.is_some() {
			return;
		}
		let into_second = Duration::from_nanos(live_for.subsec_nanos().into());
		self.uptime_tick = Some(cx.spawn(async move |this, cx| {
			cx.background_executor()
				.timer(SECOND.saturating_sub(into_second))
				.await;
			// The tick ends with the overlay.
			let _ = this.update(cx, |this, cx| {
				this.uptime_tick = None;
				cx.notify();
			});
		}));
	}

	fn is_audio_only(&self, cx: &App) -> bool {
		self.player.read(cx).quality(cx) == QualitySelection::AudioOnly
	}

	/// What is in the place of the picture while only the sound plays.
	fn audio_art(&self, window: &Window, cx: &App) -> Option<AnyElement> {
		self.is_audio_only(cx).then(|| {
			div()
				.flex()
				.flex_col()
				.items_center()
				.gap(spacing::SM)
				.type_style(typography::STATUS)
				.child(headphones(px(64.), window, cx))
				.child("Audio only")
				.into_any_element()
		})
	}

	/// The room that the controls leave at each edge of the video: none on an upright phone, and on
	/// a turned one, where the video fills the screen, room clear of its cutouts, of the system bars
	/// that Android shows and of its rounded corners, as much at the right as at the left unless the
	/// chat is there. The bars that the full screen hides take no room, though a swipe shows them
	/// over the video for a moment.
	fn margins(&self, window: &Window) -> Edges<Pixels> {
		if !is_landscape(window) {
			return Edges::default();
		}
		let insets = window.safe_area_insets();
		// A row this far in from both edges at a rounded corner keeps its own corner inside it.
		let corners = window.display_corner_radii();
		let corners = corners.map(|radius| *radius * (1. - FRAC_1_SQRT_2));
		let clear = |inset: Pixels, corner: Pixels, other_corner: Pixels| {
			inset.max(corner).max(other_corner)
		};
		let left = clear(insets.left, corners.top_left, corners.bottom_left).max(SIDE_MARGIN);
		let right = clear(insets.right, corners.top_right, corners.bottom_right).max(SIDE_MARGIN);
		let (left, right) = if self.is_chat_open {
			(left, px(0.))
		} else {
			(left.max(right), left.max(right))
		};
		Edges {
			top: clear(insets.top, corners.top_left, corners.top_right).max(END_MARGIN),
			right,
			bottom: clear(insets.bottom, corners.bottom_left, corners.bottom_right).max(END_MARGIN),
			left,
		}
	}

	fn controls(
		&self, is_shown: bool, margins: Edges<Pixels>, window: &Window, cx: &Context<Self>,
	) -> Div {
		let notice = self.notice(cx);
		let middle = || div().flex().flex_col().items_center().justify_center();
		let controls = div().absolute().inset_0().text_color(white());
		if !is_shown {
			// The controls say that only the sound plays, and a notice says more than the art.
			let shown = notice.or_else(|| self.audio_art(window, cx));
			return controls
				.children(shown.map(|shown| middle().absolute().inset_0().child(shown)));
		}
		let is_problem = notice.is_some() && self.state != Some(PlayerState::Buffering);
		let between = (middle().flex_1().min_h_0())
			.child(notice.unwrap_or_else(|| self.play_button(cx).into_any_element()));
		// The rows keep their margins at the sides, and the play button between them stays over the
		// middle of the video.
		let row = |row: Div| row.ml(margins.left).mr(margins.right);
		controls.child(
			div()
				.id("controls")
				.test_tag("controls")
				.absolute()
				.inset_0()
				.flex()
				.flex_col()
				.bg(black().opacity(0.2))
				.pt(margins.top)
				.pb(margins.bottom)
				.transition(Animated::Opacity, fade())
				.entrance(|style| style.opacity(0.))
				.exit(|style| style.opacity(0.))
				.child(scrim(Edge::Top))
				.child(scrim(Edge::Bottom))
				.child(row(self.header(cx)))
				// A problem leaves little to do but what it offers, and an upright phone has room for it
				// only under the header. A turned one keeps the footer, which has the way back upright
				// and the chat.
				.children(self.chips(is_problem, cx).map(row))
				.child(between)
				.when(!is_problem || is_landscape(window), |controls| {
					controls.child(row(self.footer(window, cx)))
				}),
		)
	}
}

fn fade() -> Timing {
	Timing::tween(Duration::from_millis(150), CubicBezier::EASE)
}

#[derive(Debug, Clone, Copy)]
enum Edge {
	Top,
	Bottom,
}

/// A shade that darkens the video from `edge` toward its middle, under what is there.
fn scrim(edge: Edge) -> Div {
	let (angle, place): (f32, fn(Div) -> Div) = match edge {
		Edge::Top => (180., Styled::top_0),
		Edge::Bottom => (0., Styled::bottom_0),
	};
	place(div().absolute().left_0().right_0().h(relative(0.45))).bg(linear_gradient(
		angle,
		linear_color_stop(black().opacity(0.6), 0.),
		linear_color_stop(black().opacity(0.), 1.),
	))
}

/// What the button that leaves the player says and shows: that it minimizes the player if the
/// user wants it in a bar, and that it goes back otherwise.
pub(super) fn leave(preferences: &PreferencesStore) -> (&'static str, Symbol) {
	if preferences.preferences().playback.mini_player {
		("Minimize player", KEYBOARD_ARROW_DOWN)
	} else {
		("Back", ARROW_BACK)
	}
}

/// A button over the video, whose icon is white in every theme.
fn control(id: &'static str, label: &'static str, icon: Svg) -> Stateful<Div> {
	div()
		.id(id)
		.flex()
		.flex_none()
		.items_center()
		.justify_center()
		.size(CONTROL)
		.rounded_full()
		.ripple(white().opacity(0.2))
		.accessibility(|control| control.role(Role::Button).label(label))
		.child(icon.size(px(24.)).text_color(white()))
}

/// A small label over the video, with `icon` before it.
fn chip(icon: Svg, text: SharedString) -> Div {
	div()
		.flex()
		.flex_none()
		.items_center()
		.gap(px(6.))
		.px(spacing::SM)
		.py(spacing::XS)
		.rounded(radius::PILL)
		.bg(white().opacity(0.16))
		.type_style(typography::TILE_LABEL)
		.child(
			div()
				.flex_none()
				.accessibility(Accessibility::hidden)
				.child(icon.size(px(14.)).text_color(white())),
		)
		.child(div().min_w_0().truncate().child(text))
}

fn pill(text: impl Into<SharedString>) -> Div {
	div()
		.px(spacing::MD)
		.py(px(6.))
		.rounded(radius::PILL)
		.bg(black().opacity(0.7))
		.text_color(white())
		.type_style(typography::TILE_LABEL)
		.child(text.into())
}

/// The headphones, in a circle `size` across, that are in the place of the picture while only the
/// sound plays.
pub(super) fn headphones(size: Pixels, window: &Window, cx: &App) -> Div {
	let scheme = color_scheme(window, cx);
	let icon = HEADPHONES.svg();
	div()
		.flex()
		.items_center()
		.justify_center()
		.size(size)
		.rounded_full()
		.bg(scheme.primary_container)
		.child(icon.size(size / 2.).text_color(scheme.on_primary_container))
}

fn message(title: SharedString, advice: Option<&'static str>, action: Button) -> Div {
	// The words scroll where there is no room for them, as with large text, and the action stays
	// in sight under them.
	let words = div().id("problem").min_h_0().overflow_y_scroll().child(
		div()
			.flex()
			.flex_col()
			.items_center()
			.gap(spacing::XS)
			.child(div().type_style(typography::CARD_NAME).child(title))
			.children(advice.map(|advice| {
				div()
					.type_style(typography::CARD_TITLE)
					.text_color(white().opacity(0.85))
					.child(advice)
			})),
	);
	div()
		.flex()
		.flex_col()
		.items_center()
		.min_h_0()
		.max_w(px(320.))
		.gap(spacing::MD)
		.px(spacing::XL)
		.py(spacing::LG)
		.rounded(radius::LG)
		.bg(black().opacity(0.6))
		.text_center()
		.accessibility(|message| message.live_region(LiveRegion::Polite))
		.child(words)
		.child(action)
}

impl Render for Overlay {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let are_controls_shown = self.are_controls_shown || window.is_touch_exploration_enabled();
		self.tick_uptime(are_controls_shown, cx);
		let click_label = if self.are_controls_shown {
			"Hide the controls"
		} else {
			"Show the controls"
		};
		let surface = div()
			.id("surface")
			.test_tag("player-surface")
			.absolute()
			.inset_0()
			.accessibility(|surface| surface.label("Video"))
			.on_layout(
				cx.listener(|this: &mut Self, bounds: &Bounds<Pixels>, _, _| {
					this.bounds = *bounds;
				}),
			)
			// The controls stay while a screen reader is on, so a tap would change nothing, and
			// the seek bar skips and the chat button shows the chat as a double tap does.
			.when(!window.is_touch_exploration_enabled(), |surface| {
				surface
					.accessibility(|surface| surface.click_label(click_label))
					.on_click(cx.listener(|this, _, window, cx| this.toggle_controls(window, cx)))
					.when(self.seek_bar.is_some() || is_landscape(window), |surface| {
						surface.on_double_tap(
							cx.listener(|this, event, _, cx| this.double_tapped(*event, cx)),
						)
					})
			});
		let skipped = self.skipped.map(|skip| {
			let place = div()
				.absolute()
				.top_0()
				.bottom_0()
				.w_1_2()
				.flex()
				.items_center()
				.justify_center();
			match skip {
				Skip::Back => place.left_0().child(pill("−10 s")),
				Skip::Ahead => place.right_0().child(pill("+10 s")),
			}
		});
		let sheet = self.quality_sheet.as_ref().map(|sheet| {
			let player = self.player.read(cx);
			quality_sheet(
				sheet,
				&player.qualities(cx),
				player.quality(cx),
				cx.listener(|this, quality, window, cx| {
					this.show_controls(window, cx);
					this.select_quality(*quality, cx);
				}),
				cx.listener(|this, (): &(), window, cx| {
					this.quality_sheet = None;
					this.show_controls(window, cx);
				}),
				window,
				cx,
			)
		});
		let margins = self.margins(window);
		div()
			.absolute()
			.inset_0()
			.child(surface)
			.child(self.controls(are_controls_shown, margins, window, cx))
			.children(self.ad(margins, cx))
			.children(skipped)
			.children(sheet)
	}
}
