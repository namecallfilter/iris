use std::fmt::{self, Debug, Formatter};
use std::time::Duration;

use gpui::android::{
	AccessibleElement, AppExt, BackHandlingElement, Bound, Drag, DragEnded, DragStarted,
	DrivenElement, DrivenValue, KeyboardAvoidingElement, MeasuredElement, Role, SafeAreaElement,
	ScreenOrientation, Sides, WindowExt,
};
use gpui::components::{IconButton, RichTooltip, Theme, TooltipBox, TooltipState, TypeStyleExt};
use gpui::prelude::*;
use gpui::{
	App, Axis, Bounds, ClickEvent, Div, Entity, EventEmitter, FontWeight, Pixels, ReadGlobal,
	SharedString, Stateful, Subscription, Task, Window, black, div, point, px, size,
};
use gpui_android_video::Player;

use super::chat_drawer::ChatDrawer;
use super::chat_options::VideoOption;
use super::chat_side::{ChatSide, ChatSideEvent, Playback};
use super::chats::{Chats, tell_block_failed};
use super::is_landscape;
use super::mini_player::{VIDEO_ASPECT, bar_height, mini_player, video_in};
use super::overlay::{Overlay, OverlayEvent, headphones, leave};
use super::seek_bar::SeekBar;
use super::watching::{Show, Watching};
use super::way_down::{WayDown, uncovers};
use crate::api::{TwitchClient, User};
use crate::auth::AuthStore;
use crate::chat::{ChatConnector, ChatVideo};
use crate::moderation::BlockFailed;
use crate::player::hls::QualitySelection;
use crate::player::{PlayerController, PlayerEvent, PlayerState, Program};
use crate::settings::PreferencesStore;
use crate::ui::{
	AvatarRing, color_scheme, radius, show_system_bar_icons, spacing, title_tooltip, typography,
	veil,
};

/// How far the user pulls the upright player down to leave it, if the finger is not flung.
const PULL_AWAY: Pixels = px(80.);
/// How fast, in dp a second, a flung finger leaves the upright player wherever it is pulled to.
const PULL_FLING: f32 = 700.;
/// Where a pulled player settles: where it was, or pulled away down the window, at the second.
const PULL_SNAP_POINTS: [f32; 2] = [0., 1.];
/// How small the player gets as the system's back gesture previews leaving it.
const BACK_SCALE: f32 = 0.9;

/// A stream or a video with its controls and its chat, over all of its parent, which it fills or
/// shows a bar over. Its parent leaves [room for the bar](Self::room_for_bar).
pub struct PlayerScreen {
	player: Entity<PlayerController>,
	chats: Chats,
	drawer: Entity<ChatDrawer>,
	watched: Option<Watched>,
	is_expanded: bool,
	is_covered: bool,
	chat_view: ChatView,
	chat_place: ChatPlace,
	shown: Shown,
	/// How far the player is on its [way down](WayDown), at 0 where it fills the window and at 1
	/// where the user leaves it.
	pull: Entity<DrivenValue>,
	/// Whether the finger has the player from its pull starting until it comes to rest.
	is_pulled: bool,
	/// Forgets itself once the player that the user left with a button comes to rest in the bar.
	descent: Option<Task<()>>,
	/// Where the parent has room for the bar, once it is laid out.
	bar: Option<Bounds<Pixels>>,
	/// How far the system's back gesture has moved the player that fills the window.
	back: Entity<DrivenValue>,
	/// Whether the whole title is shown over the line that cuts it short over a chat that has the
	/// screen to itself.
	title_tooltip: Entity<TooltipState>,
	_block_failures: Subscription,
	_subscriptions: [Subscription; 6],
}

/// What belongs to the stream or the video that the user watches.
struct Watched {
	watching: Entity<Watching>,
	overlay: Entity<Overlay>,
	chat: Option<(Entity<ChatSide>, Subscription)>,
	_subscriptions: [Subscription; 2],
}

/// What the screen itself shows of the player, which tells much more.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Shown {
	state: Option<PlayerState>,
	/// The player whose video is shown, unless only the sound plays.
	video: Option<Player>,
	is_audio_only: bool,
	is_in_picture_in_picture: bool,
}

/// How the chat shares the screen with the video.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ChatView {
	/// Below an upright video, and not beside a landscape one.
	#[default]
	Closed,
	/// Also beside a landscape video.
	Open,
	/// In place of the video, which waits.
	Alone,
}

/// Where the screen shows the chat.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ChatPlace {
	#[default]
	Hidden,
	Below,
	Beside,
	Alone,
}

/// Where the user wants to go from the player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerScreenEvent {
	OpenChannel(SharedString),
	OpenCategory {
		id: SharedString,
		name: SharedString,
	},
	OpenLogin,
	OpenReport(SharedString),
	OpenSettings,
}

impl EventEmitter<PlayerScreenEvent> for PlayerScreen {}

impl Debug for PlayerScreen {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("PlayerScreen")
			.field("player", &self.player)
			.field("is_expanded", &self.is_expanded)
			.field("shown", &self.shown)
			.finish_non_exhaustive()
	}
}

impl PlayerScreen {
	/// A player with nothing to watch yet, for the user whom `auth` has signed in, if any, who is
	/// also in `account`. It asks Twitch with `client`, and opens the chats with `connector`.
	pub fn new(
		client: TwitchClient, auth: Entity<AuthStore>, account: &Entity<Option<User>>,
		preferences: Entity<PreferencesStore>, connector: ChatConnector, window: &mut Window,
		cx: &mut Context<Self>,
	) -> Self {
		let player =
			cx.new(|cx| PlayerController::new(client.clone(), preferences.clone(), window, cx));
		let drawer = cx.new(|cx| ChatDrawer::new(preferences.clone(), cx));
		let pull = cx.new(|cx| DrivenValue::free(0., cx));
		let back = cx.new(|cx| DrivenValue::back(Theme::global(cx).motion.fast_spatial, cx));
		let subscriptions = [
			cx.observe_in(account, window, |this, _, window, cx| {
				this.account_changed(window, cx);
			}),
			cx.observe(&player, |this, _, cx| this.player_changed(cx)),
			cx.subscribe(&player, |this, _, event, cx| match event {
				PlayerEvent::PictureInPictureDismissed => this.close(cx),
			}),
			cx.observe(&preferences, |this, preferences, cx| {
				if !this.is_expanded && !preferences.read(cx).preferences().playback.mini_player {
					this.close(cx);
				}
			}),
			cx.subscribe_in(&pull, window, |this, _, _: &DragStarted, window, cx| {
				window.blur(cx);
				this.is_pulled = true;
				cx.notify();
			}),
			cx.subscribe_in(&pull, window, |this, _, ended: &DragEnded, window, cx| {
				this.is_pulled = false;
				cx.notify();
				if let DragEnded::Settled { snap: Some(1), .. } = ended {
					this.minimize(window, cx);
				}
			}),
		];
		let chats = Chats::new(client, auth, preferences, connector, window, cx);
		Self {
			_block_failures: cx.subscribe(&chats.blocked, |this, _, failed: &BlockFailed, cx| {
				let chat = this
					.watched
					.as_ref()
					.and_then(|watched| watched.chat.as_ref());
				let login = &failed.user.login;
				// The user's card says it itself.
				if !chat.is_some_and(|(chat, _)| chat.read(cx).shows_user(login)) {
					tell_block_failed(failed, cx);
				}
			}),
			chats,
			player,
			drawer,
			watched: None,
			is_expanded: false,
			is_covered: false,
			chat_view: ChatView::default(),
			chat_place: ChatPlace::default(),
			shown: Shown::default(),
			pull,
			is_pulled: false,
			descent: None,
			bar: None,
			back,
			title_tooltip: cx.new(|_| title_tooltip()),
			_subscriptions: subscriptions,
		}
	}

	/// Shows `show` in the whole window, and plays it unless it is what the player has already.
	pub fn watch(&mut self, show: Show, window: &mut Window, cx: &mut Context<Self>) {
		window.blur(cx);
		let has_stopped = matches!(
			self.shown.state,
			Some(PlayerState::Ended | PlayerState::Failed)
		);
		match &self.watched {
			Some(watched) if !has_stopped && show.is_same(watched.watching.read(cx).show()) => {
				self.expand(window, cx);
			}
			_ => self.open(show, Duration::ZERO, window, cx),
		}
		self.fill_window(cx);
	}

	/// Whether the player has the window to itself.
	const fn fills_window(&self) -> bool {
		self.shown.is_in_picture_in_picture || self.is_expanded && !self.is_covered
	}

	/// Whether the player is on its way between the window and the bar.
	const fn is_moving(&self) -> bool {
		self.is_pulled || self.descent.is_some()
	}

	/// Whether the player plays in the bar under the app's screens.
	#[must_use]
	pub const fn is_minimized(&self) -> bool {
		self.watched.is_some() && !self.is_expanded
	}

	/// `screen`, which the player covers while it fills the window, shown only while the system's
	/// back gesture or the finger moves the player off it.
	pub fn under<E: DrivenElement>(&self, screen: E) -> E {
		if self.is_moving() || !self.fills_window() {
			return screen;
		}
		screen.bind(&self.back, Bound::hidden_at(0.))
	}

	/// The room that the player's parent leaves for its bar between the app's screens and the
	/// navigation bar, for as long as the player can end up there, so that nothing under the player
	/// moves once it does.
	pub fn room_for_bar(&self, window: &Window, cx: &Context<Self>) -> Option<Stateful<Div>> {
		let has_room = self.watched.is_some()
			&& self.has_bar(cx)
			&& !self.is_covered
			&& !self.shown.is_in_picture_in_picture;
		has_room.then(|| {
			let insets = window.safe_area_insets();
			let laid_out = cx.listener(|this, bar: &Bounds<Pixels>, _, cx| {
				if this.bar != Some(*bar) {
					this.bar = Some(*bar);
					cx.notify();
				}
			});
			div()
				.id("room-for-bar")
				.test_tag("room-for-bar")
				.flex_none()
				.h(bar_height(window))
				.ml(insets.left + spacing::SM)
				.mr(insets.right + spacing::SM)
				.mb(spacing::SM)
				.on_layout_in_window(laid_out)
		})
	}

	/// Whether the user wants the player that they leave in a bar.
	fn has_bar(&self, cx: &App) -> bool {
		let preferences = self.chats.preferences.read(cx).preferences();
		preferences.playback.mini_player
	}

	/// Says whether another screen fills the window, under which the player plays on unseen.
	pub fn set_covered(&mut self, is_covered: bool, cx: &mut Context<Self>) {
		if self.is_covered != is_covered {
			self.is_covered = is_covered;
			cx.notify();
		}
	}

	fn open(
		&mut self, show: Show, position: Duration, window: &mut Window, cx: &mut Context<Self>,
	) {
		self.chats.close(cx);
		if self.chat_view == ChatView::Alone {
			self.chat_view = ChatView::Open;
		}
		let program = show.program(position);
		self.player
			.update(cx, |player, cx| player.open(program, cx));
		let client = &self.chats.client;
		let seek_bar =
			match &show {
				Show::Live(_) => None,
				Show::Video { id, .. } => Some(cx.new(|cx| {
					SeekBar::new(self.player.clone(), client.clone(), id.to_string(), cx)
				})),
			};
		let watching = cx.new(|cx| Watching::new(show, client.clone(), cx));
		let overlay = cx.new(|cx| {
			let (player, preferences) = (self.player.clone(), self.chats.preferences.clone());
			let mut overlay =
				Overlay::new(player, watching.clone(), seek_bar, preferences, window, cx);
			overlay.set_chat_open(self.chat_view == ChatView::Open, cx);
			overlay
		});
		self.watched = Some(Watched {
			_subscriptions: [
				cx.observe_in(&watching, window, |this, watching, window, cx| {
					let Program {
						title,
						channel,
						artwork,
						..
					} = watching.read(cx).show().program(Duration::ZERO);
					(this.player).update(cx, |player, cx| {
						player.describe(title, channel, artwork, cx);
					});
					this.open_chat(window, cx);
					cx.notify();
				}),
				cx.subscribe_in(&overlay, window, |this, _, event, window, cx| {
					this.overlay_asks(*event, window, cx);
				}),
			],
			watching,
			overlay,
			chat: None,
		});
		self.drawer
			.update(cx, |drawer, cx| drawer.set_chat(None, cx));
		self.open_chat(window, cx);
	}

	/// Opens the chat if there is none yet and the channel is known.
	fn open_chat(&mut self, window: &Window, cx: &mut Context<Self>) {
		let Some(watched) = (self.watched.as_mut()).filter(|watched| watched.chat.is_none()) else {
			return;
		};
		let position = self.player.read(cx).position().unwrap_or_default();
		let show = watched.watching.read(cx).show().clone();
		if let Some(chat) = ChatSide::open(&self.chats, &show, position, cx) {
			let asked = cx.subscribe_in(&chat, window, |this, _, event, window, cx| {
				let to = match event {
					ChatSideEvent::Channel(login) => PlayerScreenEvent::OpenChannel(login.clone()),
					ChatSideEvent::Report(login) => PlayerScreenEvent::OpenReport(login.clone()),
					ChatSideEvent::Login => PlayerScreenEvent::OpenLogin,
					ChatSideEvent::Settings => PlayerScreenEvent::OpenSettings,
					ChatSideEvent::ToggleChatOnly => {
						let view = if this.chat_view == ChatView::Alone {
							ChatView::Open
						} else {
							ChatView::Alone
						};
						return this.set_chat_view(view, window, cx);
					}
				};
				this.go(to, window, cx);
			});
			(self.drawer).update(cx, |drawer, cx| drawer.set_chat(Some(chat.clone()), cx));
			watched.chat = Some((chat, asked));
			self.tell_chat(cx);
		}
	}

	/// Tells the chat what the player shows along with it.
	fn tell_chat(&self, cx: &mut App) {
		let Some((chat, _)) = (self.watched.as_ref()).and_then(|watched| watched.chat.as_ref())
		else {
			return;
		};
		let has_ended = self.shown.state == Some(PlayerState::Ended);
		let playback = match self.chat_view {
			ChatView::Alone => Playback {
				video: ChatVideo::None,
				video_option: if has_ended {
					VideoOption::NoVideo
				} else {
					VideoOption::ShowVideo
				},
			},
			ChatView::Closed | ChatView::Open => Playback {
				video: {
					let player = self.player.read(cx);
					ChatVideo::playing(player.latency(cx), player.clock_offset(cx))
				},
				video_option: VideoOption::ChatOnly,
			},
		};
		chat.update(cx, |chat, cx| chat.set_playback(playback, cx));
	}

	/// Shows the chat as `view` has it. A video waits while the chat is alone, and plays on once it
	/// is not, a live stream from the live edge.
	fn set_chat_view(&mut self, view: ChatView, window: &mut Window, cx: &mut Context<Self>) {
		window.blur(cx);
		let is_alone = view == ChatView::Alone;
		if (self.chat_view == ChatView::Alone) != is_alone {
			(self.player).update(cx, |player, cx| player.set_playing(!is_alone, cx));
		}
		self.chat_view = view;
		if let Some(watched) = &self.watched {
			let is_open = view == ChatView::Open;
			(watched.overlay).update(cx, |overlay, cx| overlay.set_chat_open(is_open, cx));
		}
		self.tell_chat(cx);
		cx.notify();
	}

	fn player_changed(&mut self, cx: &mut Context<Self>) {
		// The controller closes by itself once Android ends its audio in the background.
		if self.watched.is_some() && self.player.read(cx).program().is_none() {
			return self.close(cx);
		}
		let player = self.player.read(cx);
		let is_audio_only = player.quality(cx) == QualitySelection::AudioOnly;
		let shown = Shown {
			state: player.state(cx),
			video: player.video(cx).filter(|_| !is_audio_only),
			is_audio_only,
			is_in_picture_in_picture: player.is_in_picture_in_picture(),
		};
		let chat = self
			.watched
			.as_ref()
			.and_then(|watched| watched.chat.as_ref());
		if let (Some((chat, _)), Some(position)) = (chat, player.position()) {
			chat.read(cx).set_position(position);
		}
		if self.shown != shown {
			self.shown = shown;
			cx.notify();
		}
		self.tell_chat(cx);
	}

	/// Opens what the user watches again as the user who is signed in now, as Twitch let only the
	/// one before watch it.
	fn account_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.chats.account_changed(cx);
		let Some(watched) = &self.watched else {
			return;
		};
		let show = watched.watching.read(cx).show().clone();
		let position = self.player.read(cx).position().unwrap_or_default();
		let is_paused = self.shown.state == Some(PlayerState::Paused);
		self.player.update(cx, PlayerController::close);
		self.open(show, position, window, cx);
		if is_paused {
			(self.player).update(cx, |player, cx| player.set_playing(false, cx));
		}
	}

	fn overlay_asks(&mut self, event: OverlayEvent, window: &mut Window, cx: &mut Context<Self>) {
		let channel = (self.watched.as_ref())
			.and_then(|watched| watched.watching.read(cx).show().channel())
			.cloned();
		match event {
			OverlayEvent::Minimize => self.minimize(window, cx),
			OverlayEvent::OpenChannel => {
				if let Some(channel) = channel {
					self.go(PlayerScreenEvent::OpenChannel(channel.login), window, cx);
				}
			}
			OverlayEvent::OpenCategory => {
				if let Some(channel) = channel {
					let category = PlayerScreenEvent::OpenCategory {
						id: channel.category_id,
						name: channel.category,
					};
					self.go(category, window, cx);
				}
			}
			OverlayEvent::Rotate => {
				let orientation = if is_landscape(window) {
					ScreenOrientation::Portrait
				} else {
					ScreenOrientation::Landscape
				};
				cx.set_screen_orientation(Some(orientation));
			}
			OverlayEvent::ToggleChat => {
				let view = if self.chat_view == ChatView::Open {
					ChatView::Closed
				} else {
					ChatView::Open
				};
				self.set_chat_view(view, window, cx);
			}
		}
	}

	/// Makes way for the screen that the user wants to go to.
	fn go(&mut self, to: PlayerScreenEvent, window: &mut Window, cx: &mut Context<Self>) {
		match to {
			PlayerScreenEvent::OpenChannel(_)
			| PlayerScreenEvent::OpenCategory { .. }
			| PlayerScreenEvent::OpenSettings => {
				self.minimize(window, cx);
			}
			PlayerScreenEvent::OpenLogin | PlayerScreenEvent::OpenReport(_) => {
				window.blur(cx);
				cx.set_screen_orientation(None);
			}
		}
		cx.emit(to);
	}

	/// Shows the player in the whole window again, with its controls.
	pub fn expand(&mut self, window: &Window, cx: &mut Context<Self>) {
		self.fill_window(cx);
		if let Some(watched) = &self.watched {
			(watched.overlay).update(cx, |overlay, cx| overlay.show_controls(window, cx));
		}
	}

	fn fill_window(&mut self, cx: &mut Context<Self>) {
		self.is_expanded = true;
		self.rest_at(0., cx);
		cx.notify();
	}

	/// Leaves the window to the app's other screens, with the player on its way down to a bar if the
	/// user wants one.
	pub fn minimize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if !self.is_expanded {
			return;
		}
		window.blur(cx);
		if !self.has_bar(cx) {
			return self.close(cx);
		}
		self.is_expanded = false;
		cx.set_screen_orientation(None);
		if self.is_upright(window) && self.way_down(window, cx).is_some() {
			self.descend(cx);
		} else {
			self.rest_at(1., cx);
		}
		cx.notify();
	}

	/// Has the host move the player the rest of the way down to the bar, from wherever a pull or the
	/// system's back gesture left it.
	fn descend(&mut self, cx: &mut Context<Self>) {
		let spring = Theme::global(cx).motion.default_spatial;
		let [arrived, unshrunk] = [(&self.pull, 1.), (&self.back, 0.)]
			.map(|(value, to)| value.update(cx, |value, cx| value.animate_to(to, spring, cx)));
		self.descent = Some(cx.spawn(async move |this, cx| {
			arrived.await;
			unshrunk.await;
			// The player goes with the window.
			let _ = this.update(cx, |this, cx| {
				this.descent = None;
				cx.notify();
			});
		}));
	}

	/// The player that fills the window with its chat alone or, on a turned phone, with the video in
	/// `place` beside the chat, both in `root`.
	fn expanded_view(
		&self, root: Stateful<Div>, place: Stateful<Div>, video: Stateful<Div>, watched: &Watched,
		window: &Window, cx: &Context<Self>,
	) -> Stateful<Div> {
		let place = place.child(video.child(controls(watched)));
		let root = root.bg(color_scheme(window, cx).background);
		let chat = watched.chat.as_ref().map(|(chat, _)| chat.clone());
		if self.chat_view == ChatView::Alone {
			return root
				.flex_col()
				.safe_area_padding_at(Sides::LEFT | Sides::RIGHT)
				.child(place.hidden())
				.child(
					div()
						.flex_none()
						.safe_area_padding_at(Sides::TOP)
						.bg(veil(window, cx))
						.child(self.chat_only_header(watched, cx)),
				)
				.child(
					div()
						.flex_1()
						.min_h_0()
						.safe_area_padding_at(Sides::BOTTOM)
						.avoid_keyboard()
						.children(chat),
				);
		}
		root.child(place.flex_1().min_w_0().h_full())
			.when(self.chat_view == ChatView::Open, |root| {
				root.child(self.drawer.clone())
			})
	}

	/// The player on an upright phone with the video in `place` over the chat, or in its bar on any,
	/// and what it is between the two, where the host moves it. All of it is in `root`, where what
	/// is drawn over the rest comes last.
	///
	/// The video keeps the size that it is laid out at, as its picture would lag behind a new one.
	/// What comes before it has ids, as the host takes the video out of the window, and its picture
	/// with it, to reach a view that is after it and that is reused for something before it.
	fn upright_view(
		&self, root: Stateful<Div>, place: Stateful<Div>, video: Stateful<Div>, watched: &Watched,
		window: &Window, cx: &Context<Self>,
	) -> Stateful<Div> {
		let pull = &self.pull;
		let way = self.way_down(window, cx);
		// Until its parent has told where the bar is, the player is nowhere else than in the window.
		let way_or_none = way.unwrap_or_else(|| WayDown::out_of_window(px(0.)));
		let background = color_scheme(window, cx).background;
		let chat = (self.is_expanded || self.is_moving()).then(|| {
			// The messages would take the taps on the bar, even once they are faded out.
			let chat = (watched.chat.as_ref()).filter(|_| self.is_expanded);
			let chat = chat.map(|(chat, _)| chat.clone());
			let messages = way_or_none.hides(div().size_full().children(chat), pull);
			let panel = div()
				.id("below")
				.test_tag("chat-panel")
				.flex_1()
				.min_h_0()
				.safe_area_padding_at(Sides::BOTTOM)
				.avoid_keyboard()
				.bg(background)
				.child(messages);
			way_or_none.drops(panel, pull)
		});
		let art = self.shown.is_audio_only.then(|| {
			let headphones = headphones(way_or_none.size_for_bar(px(32.)), window, cx);
			let art = div()
				.absolute()
				.inset_0()
				.flex()
				.items_center()
				.justify_center()
				.child(headphones);
			art.bind(pull, Bound::opacity([(0., 0.), (1., 1.)]))
		});
		let over = if self.is_expanded {
			way_or_none.hides(controls(watched), pull)
		} else {
			let expand = cx.listener(|this, _: &ClickEvent, window, cx| this.expand(window, cx));
			div()
				.id("expand-video")
				.absolute()
				.inset_0()
				.accessibility(|video| video.label("Video").click_label("Expand player"))
				.on_click(expand)
		};
		let video = way_or_none.shrinks(video.children(art).child(over), pull);
		let frame = upright_video(window);
		let place = place
			.absolute()
			.left(frame.left())
			.top(frame.top())
			.w(frame.size.width)
			.h(frame.size.height)
			.child(video)
			.when_some(self.pull_down(way, cx), DrivenElement::drag);
		uncovers(root, pull, background)
			.flex_col()
			.pt(frame.bottom())
			.when(!self.is_expanded && way.is_none(), Styled::invisible)
			.children(self.bar(watched, window, cx))
			.children(chat)
			.child(way_or_none.moves(place, pull))
	}

	/// The bar in the room that the parent leaves for it, which does nothing until the user leaves
	/// the player.
	fn bar(&self, watched: &Watched, window: &Window, cx: &Context<Self>) -> Option<Stateful<Div>> {
		let bar = self.bar.filter(|_| self.has_bar(cx))?;
		let card = mini_player(
			watched.watching.read(cx).show(),
			&self.player,
			self.shown.state,
			!self.is_expanded,
			cx.listener(|this, _: &ClickEvent, window, cx| this.expand(window, cx)),
			cx.listener(|this, _: &ClickEvent, _, cx| this.close(cx)),
			&color_scheme(window, cx),
		);
		let card = card
			.id("bar")
			.absolute()
			.left(bar.left())
			.top(bar.top())
			.w(bar.size.width)
			.h(bar.size.height);
		Some(card.bind(&self.pull, Bound::hidden_at(0.)))
	}

	/// What is over a chat that has the screen to itself: the button that leaves the player, and
	/// the channel and what it streams, which opens the channel, and whose title a long press shows
	/// whole.
	fn chat_only_header(&self, watched: &Watched, cx: &Context<Self>) -> Div {
		let (label, icon) = leave(self.chats.preferences.read(cx));
		let minimize = IconButton::standard("minimize", label, icon.svg())
			.on_click(cx.listener(|this, _, window, cx| this.minimize(window, cx)));
		let show = watched.watching.read(cx).show();
		let title = show.title();
		// A long press shows the whole title, and opens no channel.
		let title = TooltipBox::new(&self.title_tooltip, RichTooltip::new().child(title.clone()))
			.child(
				div()
					.test_tag("chat-only-title")
					.flex_1()
					.min_w_0()
					.type_style(typography::STATUS)
					.truncate()
					.child(title),
			);
		let channel = show.channel().map(|channel| {
			let open = cx.listener(|this, _: &ClickEvent, window, cx| {
				let login = (this.watched.as_ref())
					.and_then(|watched| watched.watching.read(cx).show().channel())
					.map(|channel| channel.login.clone());
				if let Some(login) = login {
					this.go(PlayerScreenEvent::OpenChannel(login), window, cx);
				}
			});
			let name = channel.name().clone();
			div()
				.id("chat-only-channel")
				.flex()
				.flex_1()
				.min_w_0()
				.items_center()
				.gap(spacing::MD)
				.min_h(px(48.))
				.rounded(radius::MD)
				.accessibility(|channel| channel.role(Role::Button).click_label("Open the channel"))
				.on_click(open)
				.child(AvatarRing::new(name.clone(), px(36.)).image_url(channel.avatar_url.clone()))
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
		});
		div()
			.test_tag("chat-only-header")
			.flex()
			.flex_none()
			.items_center()
			.gap(spacing::XS)
			.min_h(px(64.))
			.pl(spacing::XS)
			.pr(spacing::LG)
			.child(minimize)
			.children(channel)
	}

	/// Shows the chat from its latest message each time it moves to another place, or comes back,
	/// as where the user was in it is not where they would be there.
	fn place_chat(&mut self, window: &Window, cx: &mut App) {
		let place = match self.chat_view {
			_ if !self.is_expanded || self.shown.is_in_picture_in_picture => ChatPlace::Hidden,
			ChatView::Alone => ChatPlace::Alone,
			_ if !is_landscape(window) => ChatPlace::Below,
			ChatView::Open => ChatPlace::Beside,
			ChatView::Closed => ChatPlace::Hidden,
		};
		if self.chat_place == place {
			return;
		}
		self.chat_place = place;
		let chat = (self.watched.as_ref()).and_then(|watched| watched.chat.as_ref());
		if let Some((chat, _)) = chat.filter(|_| place != ChatPlace::Hidden) {
			chat.update(cx, ChatSide::show_anew);
		}
	}

	/// Whether the video is over the chat in a window that the player fills.
	fn is_upright(&self, window: &Window) -> bool {
		self.chat_view != ChatView::Alone && !is_landscape(window)
	}

	/// The way of the upright player to its bar, once its parent has told where it is, or out of the
	/// window if the user wants no bar.
	fn way_down(&self, window: &Window, cx: &App) -> Option<WayDown> {
		if !self.has_bar(cx) {
			return Some(WayDown::out_of_window(window.viewport_size().height));
		}
		Some(WayDown::into_bar(
			upright_video(window),
			video_in(self.bar?),
		))
	}

	/// The drag that pulls the player that fills the window along its `way` down as far as the
	/// finger moves, and that has it leave once it is pulled far enough. A window that Android has
	/// yet to give a height has none.
	fn pull_down(&self, way: Option<WayDown>, cx: &App) -> Option<Drag> {
		let travel = way?.travel();
		(self.is_expanded && travel > Pixels::ZERO).then(|| {
			Drag::new(Axis::Vertical, &self.pull)
				.travel(travel)
				.snap_points(PULL_SNAP_POINTS)
				.positional_threshold(PULL_AWAY)
				.velocity_threshold(PULL_FLING)
				.settle(Theme::global(cx).motion.default_spatial)
		})
	}

	/// Has the player at rest at `pull` on its way down, and no longer shrunk by the system's back
	/// gesture.
	fn rest_at(&mut self, pull: f32, cx: &mut App) {
		self.descent = None;
		self.pull.update(cx, |value, cx| value.set(pull, cx));
		self.back.update(cx, |value, cx| value.set(0., cx));
	}

	/// Has the window fullscreen while the player fills the screen, with the system bars' icons that
	/// show over the video then.
	fn fill_screen(&self, window: &mut Window, cx: &App) {
		let fills_screen = self.is_expanded
			&& is_landscape(window)
			&& self.chat_view != ChatView::Alone
			&& !self.is_covered
			&& !self.shown.is_in_picture_in_picture;
		if window.is_fullscreen() != fills_screen {
			window.toggle_fullscreen();
			show_system_bar_icons(window, cx);
		}
	}

	fn close(&mut self, cx: &mut Context<Self>) {
		self.player.update(cx, PlayerController::close);
		self.chats.close(cx);
		self.drawer
			.update(cx, |drawer, cx| drawer.set_chat(None, cx));
		self.watched = None;
		self.is_expanded = false;
		self.chat_view = ChatView::default();
		self.rest_at(0., cx);
		cx.set_screen_orientation(None);
		cx.notify();
	}
}

/// The controls over the video, which stay as they are when the phone is turned.
fn controls(watched: &Watched) -> Stateful<Div> {
	let controls = div().id("overlay").absolute().inset_0();
	controls.child(watched.overlay.clone())
}

/// Where the video is in an upright `window` that the player fills: under the status bar.
fn upright_video(window: &Window) -> Bounds<Pixels> {
	let width = window.viewport_size().width;
	let top = window.safe_area_insets().top;
	Bounds::new(point(px(0.), top), size(width, width / VIDEO_ASPECT))
}

impl Render for PlayerScreen {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		self.fill_screen(window, cx);
		self.place_chat(window, cx);
		let root = div().id("player").flex();
		let Some(watched) = &self.watched else {
			return root.hidden();
		};
		let root = root.absolute().inset_0();
		let place = div().id("video-place");
		let video = div()
			.id("video")
			.relative()
			.size_full()
			.overflow_hidden()
			.bg(black())
			.children((self.shown.video).map(|video| video.view().key("video").size_full()));
		if self.shown.is_in_picture_in_picture {
			return root.child(place.size_full().child(video));
		}
		let scale = [(-1., BACK_SCALE), (0., 1.), (1., BACK_SCALE)];
		let root = root
			.test_tag("player")
			.when(self.is_covered, Styled::invisible)
			.bind(&self.back, Bound::scale_x(scale))
			.bind(&self.back, Bound::scale_y(scale))
			.when(self.is_expanded, |root| {
				root.on_back(cx.listener(|this, _, window, cx| this.minimize(window, cx)))
					.back_value(&self.back)
			});
		let video = video.test_tag("video").on_layout_in_window(cx.listener(
			|this: &mut Self, bounds: &Bounds<Pixels>, _, cx| {
				(this.player).update(cx, |player, cx| player.set_video_bounds(*bounds, cx));
			},
		));
		if self.is_expanded && !self.is_upright(window) {
			self.expanded_view(root, place, video, watched, window, cx)
		} else {
			self.upright_view(root, place, video, watched, window, cx)
		}
	}
}
