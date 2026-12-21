use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use gpui::android::{
	Accessibility, AccessibleElement, ImageCachePolicy, ImageElement, RippleElement, Role,
};
use gpui::components::{
	AlertDialog, Button, IconButton, ModalBottomSheet, SheetState, Theme, TypeStyleExt,
};
use gpui::material_symbols::{
	CALENDAR_TODAY, FAVORITE, FLAG, LOGIN, PERSON, REFRESH, STAR, VISIBILITY_OFF,
};
use gpui::prelude::*;
use gpui::{
	App, ClickEvent, Div, Entity, FontWeight, HighlightStyle, Pixels, ReadGlobal, SharedString,
	Stateful, StyledText, Subscription, Svg, Task, Window, div, img, list, px, rgb,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::{BlockFailed, BlockedUsersSet, Handler, LoginHandler};
use crate::api::{
	ChatUser, ChatUserCard as Profile, Subscription as ChannelSubscription, TwitchClient, User,
};
use crate::chat::{AssetInfo, ChatLook, ChatMessage, Chatter, Timeline, lone_name, parse_color};
use crate::ui::{
	AvatarRing, EmptyMessage, ErrorBanner, SectionHeader, SegmentedGroup, TintedIcon, color_scheme,
	loading_row, radius, spacing, typography,
};

const AVATAR: Pixels = px(64.);
const BADGE: Pixels = px(24.);
const BADGE_TILE: Pixels = px(40.);
/// How many of the user's badges are shown until the user of the app asks for all of them.
const BADGES_SHOWN: usize = 16;
const TILE: Pixels = px(56.);
/// How many of the user's messages are shown at most.
const MESSAGES: usize = 50;
/// How much of the window the card takes.
const HEIGHT: f32 = 0.72;
/// How much of the window what the card tells of the user takes at most, above their messages.
const ABOUT_HEIGHT: f32 = 0.4;

/// A sheet that shows who somebody in a chat is and what they wrote, and that blocks them or opens
/// their channel or the screen to report them.
///
/// It is shown as long as it is rendered. The chat gives it the messages with
/// [`Self::show_messages`] as it opens and whenever they change, and it draws the user and their
/// messages as the chat does.
pub struct ChatUserCard {
	client: TwitchClient,
	blocked: Entity<BlockedUsersSet>,
	target: ChatUser,
	profile: ProfileState,
	look: ChatLook,
	/// The latest messages of the user, oldest first.
	messages: Vec<Arc<ChatMessage>>,
	/// Those of the messages that the user of the app wants to see.
	timeline: Timeline,
	shows_all_badges: bool,
	asks_to_block: bool,
	block_failed: Option<BlockFailed>,
	sheet: Entity<SheetState>,
	on_close: Handler,
	on_open_login: Handler,
	on_open_channel: LoginHandler,
	on_open_report: LoginHandler,
	_blocked_changes: [Subscription; 2],
	_look_changes: [Subscription; 2],
}

/// The request is aborted as another state takes its place.
enum ProfileState {
	Loading { _request: Task<()> },
	Loaded(Box<Profile>),
	Failed,
}

impl fmt::Debug for ChatUserCard {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("ChatUserCard").finish_non_exhaustive()
	}
}

impl ChatUserCard {
	/// The card of `target`, which starts to load, blocks them through `blocked`, and draws them and
	/// their messages with `look`. Its buttons do nothing until they are given handlers.
	pub fn new(
		client: TwitchClient, blocked: &Entity<BlockedUsersSet>, target: ChatUser, look: ChatLook,
		cx: &mut Context<Self>,
	) -> Self {
		Self {
			profile: Self::load(&client, &target, cx),
			client,
			blocked: blocked.clone(),
			target,
			_look_changes: look.observe(cx, Self::refresh),
			look,
			messages: Vec::new(),
			timeline: Timeline::default(),
			shows_all_badges: false,
			asks_to_block: false,
			block_failed: None,
			sheet: cx.new(|cx| SheetState::new(cx).skip_partially_expanded()),
			on_close: Rc::new(|_, _| {}),
			on_open_login: Rc::new(|_, _| {}),
			on_open_channel: Rc::new(|_, _, _| {}),
			on_open_report: Rc::new(|_, _, _| {}),
			_blocked_changes: [
				cx.observe(blocked, |_, _, cx| cx.notify()),
				cx.subscribe(blocked, |this, _, failed: &BlockFailed, cx| {
					let login = &this.target.login;
					if failed.user.login.eq_ignore_ascii_case(login) {
						this.block_failed = Some(failed.clone());
						cx.notify();
					}
				}),
			],
		}
	}

	/// Called to stop showing the card, once the user has dismissed it and before it opens the report
	/// or the sign-in in its place.
	#[must_use]
	pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
		self.on_close = Rc::new(handler);
		self
	}

	/// Called to have a user who is signed out sign in, as they must to block somebody.
	#[must_use]
	pub fn on_open_login(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
		self.on_open_login = Rc::new(handler);
		self
	}

	/// Called with the user's login to open their channel, which leaves the card open for when the
	/// user comes back.
	#[must_use]
	pub fn on_open_channel(
		mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static,
	) -> Self {
		self.on_open_channel = Rc::new(handler);
		self
	}

	/// Called with the user's login to open the [`ReportScreen`](super::ReportScreen).
	#[must_use]
	pub fn on_open_report(
		mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static,
	) -> Self {
		self.on_open_report = Rc::new(handler);
		self
	}

	/// Shows those of the messages in `history`, which has the oldest first, that the user sent.
	pub fn show_messages<'a>(
		&mut self, history: impl DoubleEndedIterator<Item = &'a Arc<ChatMessage>>,
		cx: &mut Context<Self>,
	) {
		let login = &self.target.login;
		let is_theirs = |message: &&Arc<ChatMessage>| {
			let sender = message.sender.as_ref();
			sender.is_some_and(|sender| sender.chatter.login.eq_ignore_ascii_case(login))
		};
		let latest = history.rev().filter(is_theirs).take(MESSAGES);
		let mut messages: Vec<_> = latest.map(Arc::clone).collect();
		messages.reverse();
		if messages != self.messages {
			self.messages = messages;
			self.refresh(cx);
		}
	}

	/// Shows those of the messages that the user of the app wants to see, as they want to see them.
	fn refresh(&mut self, cx: &mut Context<Self>) {
		let shown = self.look.shown(self.messages.iter(), cx);
		self.timeline.show(shown);
		cx.notify();
	}

	fn load(client: &TwitchClient, target: &ChatUser, cx: &mut Context<Self>) -> ProfileState {
		let (client, target) = (client.clone(), target.clone());
		let request = cx.spawn(async move |this, cx| {
			let profile = match client.send(target).await {
				Ok(profile) => ProfileState::Loaded(Box::new(profile)),
				Err(error) => {
					log::warn!("loading a chat user failed: {error}");
					ProfileState::Failed
				}
			};
			// The request is aborted when the card goes, so the card is there.
			let _ = this.update(cx, |this, cx| {
				this.profile = profile;
				cx.notify();
			});
		});
		ProfileState::Loading { _request: request }
	}

	fn user(&self) -> Option<&User> {
		match &self.profile {
			ProfileState::Loaded(profile) => Some(&profile.user),
			ProfileState::Loading { .. } | ProfileState::Failed => None,
		}
	}

	/// The user as far as the card knows them, along with the color of their name: as Twitch tells
	/// once they are loaded, and as the chat knows them until then.
	fn chatter(&self, cx: &App) -> Option<(Chatter, Option<u32>)> {
		let known = self.look.chatter(&self.target.login, cx);
		let known = known.map(|known| (known.chatter, known.color));
		let sender = || {
			let mut senders = self.messages.iter().rev();
			let sender = senders.find_map(|message| message.sender.as_ref())?;
			Some((sender.chatter.clone(), sender.color))
		};
		let seen = known.or_else(sender);
		let ProfileState::Loaded(profile) = &self.profile else {
			return seen;
		};
		let user = &profile.user;
		let color = profile.chat_color.as_deref().and_then(parse_color);
		let chatter = Chatter {
			id: user.id.clone(),
			login: user.login.clone(),
			display_name: user.display_name.clone(),
		};
		Some((chatter, color.or_else(|| seen?.1)))
	}

	/// The name to show, which is the one that the chat knows until the user is loaded.
	fn name(&self, cx: &App) -> SharedString {
		let chatter = self.chatter(cx);
		let name = chatter.map(|(chatter, _)| chatter.display_name);
		let name = name.filter(|name| !name.is_empty());
		name.unwrap_or_else(|| self.target.login.clone()).into()
	}

	/// The name of the user, in their color or the 7TV paint that they wear, as the chat writes it.
	fn styled_name(&self, window: &Window, cx: &App) -> StyledText {
		let name = lone_name(&self.name(cx));
		let Some((chatter, color)) = self.chatter(cx) else {
			return StyledText::new(name);
		};
		let background = color_scheme(window, cx).surface_container_low;
		let style = HighlightStyle {
			// The title is bolder than a name in the chat.
			font_weight: None,
			..self.look.name_style(&chatter, color, background, cx)
		};
		let len = name.len();
		StyledText::new(name).with_highlights([(0..len, style)])
	}

	/// The badges of the user: Twitch's, then those of other providers.
	fn worn_badges(&self, cx: &App) -> Vec<AssetInfo> {
		let twitch = match &self.profile {
			ProfileState::Loaded(profile) => profile.badges.as_slice(),
			ProfileState::Loading { .. } | ProfileState::Failed => &[],
		};
		let twitch = twitch
			.iter()
			.map(|badge| AssetInfo::twitch_badge(&badge.title, &badge.image_url));
		let chatter = self.chatter(cx).map(|(chatter, _)| chatter);
		let others = chatter.map(|chatter| self.look.third_party_badges(&chatter, cx));
		twitch.chain(others.into_iter().flatten()).collect()
	}

	fn block(&mut self, cx: &mut Context<Self>) {
		self.asks_to_block = false;
		if let Some(user) = self.user().cloned() {
			self.block_failed = None;
			self.blocked
				.update(cx, |blocked, cx| blocked.block(user, cx));
		}
		cx.notify();
	}

	/// Closes the card and has `open` go somewhere else.
	fn leave_to(&self, open: Handler) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
		let close = Rc::clone(&self.on_close);
		move |_, window, cx| {
			close(window, cx);
			open(window, cx);
		}
	}

	fn leave_with_login(
		&self, open: &LoginHandler,
	) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
		let (open, login) = (Rc::clone(open), self.target.login.clone());
		self.leave_to(Rc::new(move |window, cx| open(&login, window, cx)))
	}

	fn identity(&self, window: &Window, cx: &App) -> Div {
		let scheme = color_scheme(window, cx);
		let name = self.name(cx);
		let picture = self.user().and_then(|user| user.profile_image_url.clone());
		let avatar = AvatarRing::new(name, AVATAR).image_url(picture.map(Into::into));
		div()
			.flex()
			.items_center()
			.gap(spacing::MD)
			.child(
				div()
					.flex_none()
					.accessibility(Accessibility::hidden)
					.child(avatar),
			)
			.child(
				div()
					.flex_1()
					.min_w_0()
					.child(
						div()
							.type_style(Theme::global(cx).typography.title_large)
							.font_weight(FontWeight::EXTRA_BOLD)
							.text_color(scheme.on_surface)
							.truncate()
							.accessibility(|name| name.role(Role::Heading))
							.child(self.styled_name(window, cx)),
					)
					.child(
						div()
							.type_style(typography::CARD_DETAIL)
							.text_color(scheme.on_surface_variant)
							.truncate()
							.child(format!("@{}", self.target.login)),
					),
			)
			.child(
				IconButton::tonal("open-channel", "Open channel", PERSON.svg()).on_click({
					let (open, login) =
						(Rc::clone(&self.on_open_channel), self.target.login.clone());
					move |_, window, cx| open(&login, window, cx)
				}),
			)
	}

	fn details(&self, window: &Window, cx: &Context<Self>) -> Div {
		let about = match &self.profile {
			ProfileState::Loading { .. } => loading_row("loading", "Loading").into_any_element(),
			ProfileState::Failed => div()
				.flex()
				.flex_col()
				.items_center()
				.gap(spacing::MD)
				.child(ErrorBanner::new("Couldn't load this user."))
				.child(
					Button::tonal("retry", "Try again")
						.icon(REFRESH.svg())
						.on_click(cx.listener(|this, _, _, cx| {
							this.profile = Self::load(&this.client, &this.target, cx);
							cx.notify();
						})),
				)
				.into_any_element(),
			ProfileState::Loaded(profile) => {
				let facts = facts(profile).into_iter().map(|(icon, fact)| {
					tile(window, cx)
						.child(TintedIcon::secondary(icon))
						.child(div().flex_1().min_w_0().child(fact))
				});
				SegmentedGroup::new().children(facts).into_any_element()
			}
		};
		div()
			.flex()
			.flex_col()
			.gap(spacing::MD)
			.children(self.badges(window, cx))
			.child(about)
	}

	/// The badges of the user, which open their sheets, with a button that shows all of many.
	fn badges(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
		let mut badges = self.worn_badges(cx);
		let count = badges.len();
		if count == 0 {
			return None;
		}
		if !self.shows_all_badges {
			badges.truncate(BADGES_SHOWN);
		}
		let badges = badges
			.into_iter()
			.enumerate()
			.map(|(at, badge)| self.badge(at, badge, window, cx));
		let toggle = (count > BADGES_SHOWN).then(|| {
			let label = if self.shows_all_badges {
				SharedString::from("Show fewer badges")
			} else {
				format!("Show all {count} badges").into()
			};
			let toggle = cx.listener(|this, _, _, cx| {
				this.shows_all_badges = !this.shows_all_badges;
				cx.notify();
			});
			div()
				.flex()
				.justify_center()
				.child(Button::text("badges", label).on_click(toggle))
		});
		let badges = div().flex().flex_wrap().gap(spacing::SM).children(badges);
		Some(
			div()
				.flex()
				.flex_col()
				.gap(spacing::MD)
				.child(badges)
				.children(toggle),
		)
	}

	/// The tile of `badge`, the `at`th, which opens its sheet.
	fn badge(&self, at: usize, badge: AssetInfo, window: &Window, cx: &App) -> Stateful<Div> {
		let scheme = color_scheme(window, cx);
		let image = img(badge.url.clone())
			.size(BADGE)
			.cache_policy(ImageCachePolicy::Memory);
		let image = div()
			.when_some(badge.background, |image, color| image.bg(rgb(color)))
			.child(image);
		let open = self.look.open_asset();
		let label = badge.name.clone();
		let is_button = open.is_some();
		div()
			.id(("badge", at))
			.accessibility(|tile| {
				let tile = tile.label(label);
				if is_button {
					tile.role(Role::Button)
				} else {
					tile
				}
			})
			.flex()
			.items_center()
			.justify_center()
			.size(BADGE_TILE)
			.rounded(radius::SM)
			.bg(scheme.surface_container_high)
			.child(image)
			.when_some(open, |tile, open| {
				tile.ripple(scheme.on_surface.alpha(0.1))
					.on_click(move |_, window, cx| open(&badge, window, cx))
			})
	}

	fn actions(&self, window: &Window, cx: &Context<Self>) -> SegmentedGroup {
		let is_blocked = self.is_blocked(cx);
		let label = if is_blocked { "Blocked" } else { "Block" };
		let can_block = self.user().is_some() && !is_blocked;
		let ask = cx.listener(|this, _, _, cx| {
			this.asks_to_block = true;
			cx.notify();
		});
		let report = self.leave_with_login(&self.on_open_report);
		SegmentedGroup::new()
			.child(option(
				"block",
				VISIBILITY_OFF.svg(),
				label,
				can_block.then_some(ask),
				window,
				cx,
			))
			.child(option(
				"report",
				FLAG.svg(),
				"Report",
				Some(report),
				window,
				cx,
			))
	}

	/// Why the user is not blocked although the user of the app asked for it.
	fn block_failure(&self, cx: &App) -> Option<Div> {
		let failed = self.block_failed.as_ref()?;
		let name = self.name(cx);
		let failure = div().flex().flex_col().items_center().gap(spacing::SM);
		Some(if failed.needs_login {
			failure
				.child(ErrorBanner::new(format!("Log in to block {name}.")))
				.child(
					Button::filled("log-in", "Log in with Twitch")
						.icon(LOGIN.svg())
						.on_click(self.leave_to(Rc::clone(&self.on_open_login))),
				)
		} else {
			failure.child(ErrorBanner::new(format!(
				"Couldn't block {name}. Try again."
			)))
		})
	}

	/// The messages of the user as the chat shows them, which follow the latest one until the user
	/// of the app scrolls away from it.
	fn recent_messages(&self, cx: &Context<Self>) -> Div {
		let section = div().flex().flex_col().flex_1().min_h_0().child(
			div()
				.px(spacing::LG)
				.child(SectionHeader::new("Recent messages")),
		);
		let empty = if self.is_blocked(cx) {
			Some("Hidden, as you blocked this user.")
		} else if self.timeline.messages().is_empty() {
			Some("No messages in this chat.")
		} else {
			None
		};
		if let Some(empty) = empty {
			return section.child(div().px(spacing::LG).child(EmptyMessage::new(empty)));
		}
		let rows = cx.processor(|this: &mut Self, index: usize, window, cx| {
			let message = &this.timeline.messages()[index];
			this.look.history_row(message, window, cx)
		});
		let messages = list(self.timeline.list().clone(), rows).flex_1().min_h_0();
		section.child(messages)
	}

	fn is_blocked(&self, cx: &App) -> bool {
		let blocked = self.blocked.read(cx);
		match self.user() {
			Some(user) => blocked.is_blocked(&user.id),
			None => self.messages.iter().any(|message| blocked.hides(message)),
		}
	}

	fn block_dialog(&self, cx: &Context<Self>) -> Option<AlertDialog> {
		if !self.asks_to_block {
			return None;
		}
		let dismiss = cx.listener(|this, _, _, cx| this.keep_unblocked(cx));
		let cancel = cx.listener(|this, _, _, cx| this.keep_unblocked(cx));
		let block = cx.listener(|this, _, _, cx| this.block(cx));
		Some(
			AlertDialog::new(
				dismiss,
				Button::filled("confirm-block", "Block user").on_click(block),
			)
			.dismiss_button(Button::text("cancel-block", "Cancel").on_click(cancel))
			.title(format!("Block {}?", self.name(cx)))
			.text("This blocks them on your Twitch account and hides their chat messages."),
		)
	}

	fn keep_unblocked(&mut self, cx: &mut Context<Self>) {
		self.asks_to_block = false;
		cx.notify();
	}
}

impl Render for ChatUserCard {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let on_close = Rc::clone(&self.on_close);
		let height = window.viewport_size().height;
		let about = div()
			.id("chat-user")
			.flex()
			.flex_col()
			.flex_none()
			.gap(spacing::LG)
			.max_h(height * ABOUT_HEIGHT)
			.overflow_y_scroll()
			.px(spacing::LG)
			.pb(spacing::LG)
			.child(self.identity(window, cx))
			.child(self.details(window, cx))
			.children(self.block_failure(cx))
			.child(self.actions(window, cx));
		let content = div()
			.flex()
			.flex_col()
			.h(height * HEIGHT)
			.pb(spacing::SM)
			.child(about)
			.child(self.recent_messages(cx));
		div()
			.child(
				ModalBottomSheet::new(&self.sheet, move |_, window, cx| on_close(window, cx))
					.pane_title(self.name(cx))
					.child(content),
			)
			.children(self.block_dialog(cx))
	}
}

/// A row of a group on the sheet, which is a step above the sheet's own surface.
fn tile(window: &Window, cx: &App) -> Div {
	let scheme = color_scheme(window, cx);
	div()
		.flex()
		.items_center()
		.gap(spacing::MD)
		.min_h(TILE)
		.px(spacing::LG)
		.py(spacing::SM)
		.bg(scheme.surface_container_high)
		.type_style(Theme::global(cx).typography.body_medium)
		.text_color(scheme.on_surface)
}

/// Something the user can do to the user on the card, which is disabled without `on_click`.
fn option(
	id: &'static str, icon: Svg, label: &'static str,
	on_click: Option<impl Fn(&ClickEvent, &mut Window, &mut App) + 'static>, window: &Window,
	cx: &App,
) -> Stateful<Div> {
	let scheme = color_scheme(window, cx);
	let is_disabled = on_click.is_none();
	let color = if is_disabled {
		scheme.on_surface_variant
	} else {
		scheme.on_surface
	};
	tile(window, cx)
		.id(id)
		.accessibility(|option| option.role(Role::Button).disabled(is_disabled))
		.text_color(color)
		.child(
			div()
				.flex_none()
				.accessibility(Accessibility::hidden)
				.child(icon.size(px(24.)).text_color(color)),
		)
		.child(div().flex_1().min_w_0().child(label))
		.when_some(on_click, |option, on_click| {
			option
				.ripple(scheme.on_surface.alpha(0.1))
				.on_click(on_click)
		})
}

/// What Twitch tells about a user, one line each.
fn facts(profile: &Profile) -> Vec<(Svg, String)> {
	let date = |at| date(at, TimeZone::system());
	let mut facts = vec![(
		CALENDAR_TODAY.svg(),
		format!("Account created · {}", date(profile.created_at)),
	)];
	if let Some(followed_at) = profile.followed_at {
		facts.push((
			FAVORITE.svg(),
			format!("Following since · {}", date(followed_at)),
		));
	}
	facts.push((STAR.svg(), subscription(profile)));
	facts
}

fn subscription(profile: &Profile) -> String {
	let mut parts = match &profile.subscription {
		Some(ChannelSubscription { tier, is_prime }) => {
			let mut parts = vec!["Subscriber".to_owned()];
			// Twitch counts the tiers in thousands.
			if let Some(tier) = tier.strip_suffix("000") {
				parts.push(format!("Tier {tier}"));
			}
			if *is_prime {
				parts.push("Prime".to_owned());
			}
			parts
		}
		None if profile.is_complete => vec!["Not currently subscribed".to_owned()],
		None => vec!["Subscription details unavailable".to_owned()],
	};
	if let Some(months) = profile.subscribed_months.filter(|&months| months > 0) {
		let plural = if months == 1 { "" } else { "s" };
		parts.push(format!("{months} month{plural} total"));
	}
	parts.join(" · ")
}

fn date(at: Timestamp, time_zone: TimeZone) -> String {
	let at = at.to_zoned_datetime(time_zone);
	at.strftime("%B %-d, %Y").to_string()
}

#[cfg(test)]
mod tests {
	use jiff::tz;

	use super::*;

	#[test]
	fn a_date_is_told_in_the_user_s_time_zone() {
		let at = "2020-01-01T03:00:00Z".parse().unwrap();
		let time_zone = TimeZone::fixed(tz::offset(-5));
		assert_eq!(date(at, time_zone), "December 31, 2019");
	}

	#[test]
	fn a_subscription_says_only_what_twitch_tells() {
		let of = |tier: &str, is_prime| {
			Some(ChannelSubscription {
				tier: tier.to_owned(),
				is_prime,
			})
		};
		let mut profile = Profile {
			user: User {
				id: "1".to_owned(),
				login: "ann".to_owned(),
				display_name: "Ann".to_owned(),
				is_partner: false,
				profile_image_url: None,
			},
			created_at: Timestamp::UNIX_EPOCH,
			chat_color: None,
			badges: Vec::new(),
			followed_at: None,
			subscribed_months: None,
			subscription: None,
			is_complete: true,
		};
		for (tier, months, is_complete, shown) in [
			(None, None, true, "Not currently subscribed"),
			(None, Some(0), true, "Not currently subscribed"),
			(
				None,
				Some(5),
				true,
				"Not currently subscribed · 5 months total",
			),
			(None, None, false, "Subscription details unavailable"),
			(
				of("1000", true),
				Some(1),
				true,
				"Subscriber · Tier 1 · Prime · 1 month total",
			),
			(of("Prime", true), None, true, "Subscriber · Prime"),
		] {
			profile.subscription = tier;
			profile.subscribed_months = months;
			profile.is_complete = is_complete;
			assert_eq!(subscription(&profile), shown);
		}
	}
}
