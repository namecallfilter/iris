use std::time::{Duration, SystemTime};

use gpui::components::{Button, CircularProgressIndicator, SheetState, TypeStyleExt};
use gpui::material_symbols::{
	ARROW_BACK, CHAT, FULLSCREEN, FULLSCREEN_EXIT, KEYBOARD_ARROW_DOWN, PAUSE, PLAY_ARROW, REFRESH,
	SETTINGS, SKIP_NEXT,
};
use gpui::native::{
	AccessibleElement, Animated, CubicBezier, DoubleTapEvent, GestureElement, LiveRegion,
	MeasuredElement, RippleElement, Role, SafeAreaElement, Sides, TimedContent, Timing,
	TouchTargetElement, TransitionElement, WindowExt,
};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, Bounds, ClickEvent, Div, Entity, EventEmitter, Pixels, SharedString, Stateful,
	Subscription, Svg, Task, Window, black, div, px, svg, white,
};

use super::format::clock;
use super::is_landscape;
use super::problem::Problem;
use super::quality_sheet::quality_sheet;
use super::seek_bar::{SeekBar, Skip};
use super::watching::{Show, Watching};
use crate::player::hls::QualitySelection;
use crate::player::{PlayerController, PlayerState};
use crate::settings::PreferencesStore;
use crate::ui::{AvatarRing, compact_count, live_dot, radius, spacing, typography};

/// How long the controls stay after the user last used them, while the program plays.
pub(super) const CONTROLS_STAY: Duration = Duration::from_secs(3);
/// How long what a double tap did is shown.
const SKIP_STAYS: Duration = Duration::from_millis(600);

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
	controls_timer: Task<()>,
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
		let mut subscriptions = vec![
			cx.observe_in(&player, window, |this, player, window, cx| {
				this.player_changed(&player, window, cx);
			}),
			cx.observe(&watching, |_, _, cx| cx.notify()),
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
			controls_timer: Task::ready(()),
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
				let is_used = this.quality_sheet.is_some() || this.is_seeking(cx);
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
		bar.is_some_and(|bar| bar.read(cx).is_seeking())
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

	fn double_tapped(&mut self, event: DoubleTapEvent, cx: &mut Context<Self>) {
		let Some(bar) = &self.seek_bar else {
			return;
		};
		let skip = if event.position.x < self.bounds.center().x {
			Skip::Back
		} else {
			Skip::Ahead
		};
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
		let (label, icon) = if self.preferences.read(cx).preferences().playback.mini_player {
			("Minimize player", KEYBOARD_ARROW_DOWN)
		} else {
			("Back", ARROW_BACK)
		};
		let shows_video = self.player.read(cx).quality(cx) != QualitySelection::AudioOnly;
		let picture_in_picture = shows_video.then(|| {
			let icon = svg().data(include_bytes!("../../ui/icons/picture_in_picture_alt.svg"));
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
			.child(Self::who_and_what(show, cx))
			.children(picture_in_picture)
			.child(control("quality", "Video quality", SETTINGS.svg()).on_click(open_sheet))
	}

	fn who_and_what(show: &Show, cx: &Context<Self>) -> Stateful<Div> {
		let tag = if show.is_live() {
			"live-title"
		} else {
			"vod-title"
		};
		let title = div()
			.test_tag(tag)
			.type_style(typography::CARD_DETAIL)
			.truncate()
			.child(show.title());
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
			.gap(spacing::SM)
			.min_h(px(48.))
			.rounded(radius::SM)
			.ripple(white().opacity(0.2))
			.accessibility(|channel| channel.role(Role::Button).click_label("Open the channel"))
			.on_click(Self::asks(OverlayEvent::OpenChannel, cx))
			.child(AvatarRing::new(name.clone(), px(36.)).image_url(channel.avatar_url.clone()))
			.child(
				div()
					.flex_1()
					.min_w_0()
					.child(
						div()
							.type_style(typography::CARD_NAME)
							.truncate()
							.child(name),
					)
					.child(title),
			)
	}

	fn category(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
		let category = &self.watching.read(cx).show().channel()?.category;
		(!category.is_empty()).then(|| {
			div()
				.id("category")
				.flex_none()
				.self_start()
				.max_w_full()
				.ml(spacing::LG)
				.px(spacing::MD)
				.py(spacing::XS)
				.rounded(radius::PILL)
				.bg(white().opacity(0.2))
				.type_style(typography::TILE_LABEL)
				.truncate()
				.touch_target(px(48.))
				.ripple(white().opacity(0.2))
				.accessibility(|chip| chip.role(Role::Button).click_label("Open the category"))
				.on_click(Self::asks(OverlayEvent::OpenCategory, cx))
				.child(category.clone())
		})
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
				control("live-edge", "Go to live", SKIP_NEXT.svg()).on_click(Self::does(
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
		let latency = div()
			.test_tag("latency")
			.id("latency")
			.accessibility(|latency| latency.label(read))
			.child(shown);
		let stats = div()
			.flex()
			.flex_wrap()
			.flex_1()
			.min_w_0()
			.items_center()
			.gap(spacing::SM)
			.type_style(typography::TILE_LABEL)
			.child(live_dot(px(8.)))
			.children(channel.uptime(SystemTime::now()))
			.child(format!("{} viewers", compact_count(channel.viewer_count)))
			.child(latency);
		Some(stats)
	}

	/// What is in the middle of the video whether or not the controls are shown.
	fn notice(&self, cx: &Context<Self>) -> Option<AnyElement> {
		let show = self.watching.read(cx).show();
		let retry = |label: &'static str| {
			Button::tonal("retry", label)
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
					.child(CircularProgressIndicator::indeterminate(
						"buffering",
						label.clone(),
					))
					.when(target.is_some(), |waiting| {
						waiting.child(div().type_style(typography::STATUS).child(label))
					})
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
		control("play", label, icon.filled().size(px(40.)))
			.size(px(64.))
			.bg(black().opacity(0.4))
			.on_click(toggle)
	}

	fn ad(&self, cx: &App) -> Option<Div> {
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
				.left(spacing::LG)
				.bottom(px(56.)),
		)
	}

	fn audio_art(&self, cx: &App) -> Option<Div> {
		let is_audio = self.player.read(cx).quality(cx) == QualitySelection::AudioOnly;
		is_audio.then(|| {
			let icon = svg().data(include_bytes!("../../ui/icons/headphones.svg"));
			div()
				.absolute()
				.top(spacing::XXL)
				.bottom(spacing::XXL)
				.left_0()
				.right_0()
				.flex()
				.flex_col()
				.items_center()
				.justify_end()
				.text_color(white())
				.type_style(typography::STATUS)
				.child(icon.size(px(28.)).text_color(white()))
				.child("Audio only")
		})
	}

	fn controls(&self, window: &Window, cx: &Context<Self>) -> Div {
		let notice = self.notice(cx);
		let sides = if is_landscape(window) {
			let right = if self.is_chat_open {
				Sides::NONE
			} else {
				Sides::RIGHT
			};
			Sides::LEFT | Sides::TOP | Sides::BOTTOM | right
		} else {
			Sides::NONE
		};
		let is_shown = self.are_controls_shown || window.is_touch_exploration_enabled();
		let middle = || div().flex().flex_col().items_center().justify_center();
		let controls = div().absolute().inset_0().text_color(white());
		if !is_shown {
			return controls
				.children(notice.map(|notice| middle().absolute().inset_0().child(notice)));
		}
		let is_problem = notice.is_some() && self.state != Some(PlayerState::Buffering);
		let between = (middle().flex_1().min_h_0())
			.child(notice.unwrap_or_else(|| self.play_button(cx).into_any_element()));
		controls.child(
			div()
				.id("controls")
				.test_tag("controls")
				.absolute()
				.inset_0()
				.flex()
				.flex_col()
				.bg(black().opacity(0.45))
				.safe_area_padding_at(sides)
				.transition(Animated::Opacity, fade())
				.entrance(|style| style.opacity(0.))
				.exit(|style| style.opacity(0.))
				.child(self.header(cx))
				// A problem leaves little to do but what it offers, and an upright phone has room for it
				// only under the header. A turned one keeps the footer, which has the way back upright
				// and the chat.
				.when(!is_problem, |controls| controls.children(self.category(cx)))
				.child(between)
				.when(!is_problem || is_landscape(window), |controls| {
					controls.child(self.footer(window, cx))
				}),
		)
	}
}

fn fade() -> Timing {
	Timing::tween(Duration::from_millis(150), CubicBezier::EASE)
}

/// A button over the video, whose icon is white in every theme.
fn control(id: &'static str, label: &'static str, icon: Svg) -> Stateful<Div> {
	div()
		.id(id)
		.flex()
		.flex_none()
		.items_center()
		.justify_center()
		.size(px(48.))
		.rounded_full()
		.ripple(white().opacity(0.2))
		.accessibility(|control| control.role(Role::Button).label(label))
		.child(icon.size(px(24.)).text_color(white()))
}

fn pill(text: impl Into<SharedString>) -> Div {
	div()
		.px(spacing::MD)
		.py(spacing::XS)
		.rounded(radius::PILL)
		.bg(black().opacity(0.7))
		.text_color(white())
		.type_style(typography::TILE_LABEL)
		.child(text.into())
}

fn message(title: SharedString, advice: Option<&'static str>, action: Button) -> Div {
	// The words scroll where there is no room for them, as with large text, and the action stays
	// in sight under them.
	let words = div().id("problem").min_h_0().overflow_y_scroll().child(
		div()
			.flex()
			.flex_col()
			.items_center()
			.gap(spacing::SM)
			.child(div().type_style(typography::CARD_NAME).child(title))
			.children(advice.map(|advice| div().type_style(typography::CARD_DETAIL).child(advice))),
	);
	div()
		.flex()
		.flex_col()
		.items_center()
		.min_h_0()
		.max_w(px(320.))
		.gap(spacing::SM)
		.p(spacing::LG)
		.rounded(radius::MD)
		.bg(black().opacity(0.7))
		.text_center()
		.accessibility(|message| message.live_region(LiveRegion::Polite))
		.child(words)
		.child(action)
}

impl Render for Overlay {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
			// the seek bar skips as a double tap does.
			.when(!window.is_touch_exploration_enabled(), |surface| {
				surface
					.accessibility(|surface| surface.click_label(click_label))
					.on_click(cx.listener(|this, _, window, cx| this.toggle_controls(window, cx)))
					.when(self.seek_bar.is_some(), |surface| {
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
			)
		});
		div()
			.absolute()
			.inset_0()
			.children(self.audio_art(cx))
			.child(surface)
			.child(self.controls(window, cx))
			.children(self.ad(cx))
			.children(skipped)
			.children(sheet)
	}
}
