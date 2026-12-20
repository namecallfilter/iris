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
	App, ClickEvent, Div, Entity, FontWeight, Pixels, ReadGlobal, SharedString, Stateful,
	Subscription, Svg, Task, Window, div, img, px,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::{BlockFailed, BlockedUsersSet, Handler, LoginHandler};
use crate::api::{
	ChatUser, ChatUserCard as Profile, Subscription as ChannelSubscription, TwitchClient, User,
};
use crate::chat::{ChatMessage, MessageKind};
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

/// A sheet that shows who somebody in a chat is and what they wrote, and that blocks them or opens
/// their channel or the screen to report them.
///
/// It is shown as long as it is rendered. The chat gives it the messages with
/// [`Self::show_messages`] as it opens and whenever they change.
pub struct ChatUserCard {
	client: TwitchClient,
	blocked: Entity<BlockedUsersSet>,
	target: ChatUser,
	profile: ProfileState,
	/// The latest messages of the user, newest first.
	messages: Vec<Arc<ChatMessage>>,
	shows_all_badges: bool,
	asks_to_block: bool,
	block_failed: Option<BlockFailed>,
	sheet: Entity<SheetState>,
	on_close: Handler,
	on_open_login: Handler,
	on_open_channel: LoginHandler,
	on_open_report: LoginHandler,
	_blocked_changes: [Subscription; 2],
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
	/// The card of `target`, which starts to load and blocks them through `blocked`. Its buttons do
	/// nothing until they are given handlers.
	pub fn new(
		client: TwitchClient, blocked: &Entity<BlockedUsersSet>, target: ChatUser,
		cx: &mut Context<Self>,
	) -> Self {
		Self {
			profile: Self::load(&client, &target, cx),
			client,
			blocked: blocked.clone(),
			target,
			messages: Vec::new(),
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
		let messages: Vec<_> = latest.map(Arc::clone).collect();
		if messages != self.messages {
			self.messages = messages;
			cx.notify();
		}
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

	/// The name to show, which is the one in the chat until the user is loaded.
	fn name(&self) -> SharedString {
		let sender = self
			.messages
			.iter()
			.find_map(|message| message.sender.as_ref());
		let name = (self.user().map(|user| &user.display_name))
			.or_else(|| sender.map(|sender| &sender.chatter.display_name))
			.filter(|name| !name.is_empty());
		name.unwrap_or(&self.target.login).into()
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
		let name = self.name();
		let picture = self.user().and_then(|user| user.profile_image_url.clone());
		let avatar = AvatarRing::new(name.clone(), AVATAR).image_url(picture.map(Into::into));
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
							.child(name),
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
		let scheme = color_scheme(window, cx);
		let details = div().flex().flex_col().gap(spacing::MD);
		match &self.profile {
			ProfileState::Loading { .. } => details.child(loading_row("loading", "Loading")),
			ProfileState::Failed => details
				.items_center()
				.child(ErrorBanner::new("Couldn't load this user."))
				.child(
					Button::tonal("retry", "Try again")
						.icon(REFRESH.svg())
						.on_click(cx.listener(|this, _, _, cx| {
							this.profile = Self::load(&this.client, &this.target, cx);
							cx.notify();
						})),
				),
			ProfileState::Loaded(profile) => {
				let count = profile.badges.len();
				let shown = if self.shows_all_badges {
					count
				} else {
					count.min(BADGES_SHOWN)
				};
				let badges = profile.badges[..shown]
					.iter()
					.enumerate()
					.map(|(at, badge)| {
						div()
							.id(("badge", at))
							.accessibility(|image| image.label(badge.title.clone()))
							.flex()
							.items_center()
							.justify_center()
							.size(BADGE_TILE)
							.rounded(radius::SM)
							.bg(scheme.surface_container_high)
							.child(
								img(badge.image_url.clone())
									.size(BADGE)
									.cache_policy(ImageCachePolicy::Memory),
							)
					});
				let facts = facts(profile).into_iter().map(|(icon, fact)| {
					tile(window, cx)
						.child(TintedIcon::secondary(icon))
						.child(div().flex_1().min_w_0().child(fact))
				});
				let badges = (!profile.badges.is_empty())
					.then(|| div().flex().flex_wrap().gap(spacing::SM).children(badges));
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
				details
					.children(badges)
					.children(toggle)
					.child(SegmentedGroup::new().children(facts))
			}
		}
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
	fn block_failure(&self) -> Option<Div> {
		let failed = self.block_failed.as_ref()?;
		let name = self.name();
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

	fn recent_messages(&self, window: &Window, cx: &App) -> Div {
		let scheme = color_scheme(window, cx);
		let section = div().child(SectionHeader::new("Recent messages"));
		if self.is_blocked(cx) {
			return section.child(EmptyMessage::new("Hidden, as you blocked this user."));
		}
		if self.messages.is_empty() {
			return section.child(EmptyMessage::new("No messages in this chat."));
		}
		let messages = self.messages.iter().map(|message| {
			let (text, color) = match &message.moderation {
				Some(_) => ("Message deleted".into(), scheme.on_surface_variant),
				None => (text(message), scheme.on_surface),
			};
			div()
				.px(spacing::LG)
				.py(spacing::MD)
				.bg(scheme.surface_container_high)
				.type_style(Theme::global(cx).typography.body_medium)
				.text_color(color)
				.child(text)
		});
		section.child(SegmentedGroup::new().children(messages))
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
			.title(format!("Block {}?", self.name()))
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
		let content = div()
			.id("chat-user")
			.flex()
			.flex_col()
			.gap(spacing::LG)
			.min_h_0()
			.overflow_y_scroll()
			.px(spacing::LG)
			.pb(spacing::LG)
			.child(self.identity(window, cx))
			.child(self.details(window, cx))
			.children(self.block_failure())
			.child(self.actions(window, cx))
			.child(self.recent_messages(window, cx));
		div()
			.child(
				ModalBottomSheet::new(&self.sheet, move |_, window, cx| on_close(window, cx))
					.pane_title(self.name())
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

/// What `message` says, with what Twitch says about it if it is a notice.
fn text(message: &ChatMessage) -> SharedString {
	let body = message.body.text();
	match &message.kind {
		MessageKind::Notice(notice) if body.is_empty() => notice.text.clone().into(),
		MessageKind::Notice(notice) if !notice.text.is_empty() => {
			format!("{} {body}", notice.text).into()
		}
		_ => SharedString::new(body),
	}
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
