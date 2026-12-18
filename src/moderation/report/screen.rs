use std::fmt;
use std::rc::Rc;

use gpui::android::{
	Accessibility, AccessibleElement, BackHandlingElement, InputType, KeyboardAvoidingElement,
	RippleElement, Role, SafeAreaElement, Sides, StyledExt, TextInputState,
};
use gpui::components::{
	Button, Checkbox, ListItem, LoadingIndicator, TextField, Theme, TypeStyleExt,
};
use gpui::material_symbols::{CHECK_CIRCLE, CHEVRON_RIGHT, LOGIN, REFRESH, SEND};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, ClickEvent, Div, Entity, FontWeight, ReadGlobal, SharedString, Stateful,
	Subscription, Task, Window, div, px,
};
use uuid::Uuid;

use super::draft::{Answers, Draft, MAX_DESCRIPTION, Problems, Question, Statement, Step, length};
use super::operations::{Content, Reason, ReportOptions};
use super::page::{column, dead_end_page, paragraph, question, summary, title};
use crate::api::{ApiError, TwitchClient, UserKeys, Users};
use crate::moderation::Handler;
use crate::ui::{
	EmptyMessage, ErrorBanner, PageHeader, SegmentedGroup, color_scheme, loading_row, spacing,
};

/// The screen that reports a user to Twitch. It asks what Twitch's website asks and sends the
/// answers.
///
/// The app [refreshes](Self::refresh) it once the user has signed in.
pub struct ReportScreen {
	client: TwitchClient,
	login: SharedString,
	state: State,
	description: Entity<TextInputState>,
	email: Entity<TextInputState>,
	on_back: Handler,
	on_open_login: Handler,
	_typed: [Subscription; 2],
}

/// Requests are aborted as another state takes their place.
enum State {
	Loading { _request: Task<()> },
	SignedOut,
	Failed(&'static str),
	Writing(Box<Form>),
	Sent,
}

struct Form {
	draft: Draft,
	/// Whether the reasons that fit less well are shown too.
	shows_all_reasons: bool,
	is_truthful: bool,
	/// Whether the user has tried to send the report, so that they are told what it lacks.
	shows_problems: bool,
	sending: Sending,
}

enum Sending {
	No,
	Running { _request: Task<()> },
	SignedOut,
	Failed(&'static str),
}

impl fmt::Debug for ReportScreen {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("ReportScreen").finish_non_exhaustive()
	}
}

impl ReportScreen {
	/// The screen that reports the user whose login is `login`, which starts to load. Its buttons
	/// to leave it do nothing until they are given handlers.
	pub fn new(
		client: TwitchClient, login: impl Into<SharedString>, cx: &mut Context<Self>,
	) -> Self {
		let login = login.into();
		let description = cx.new(TextInputState::new);
		let email = cx.new(TextInputState::new);
		Self {
			state: Self::load(client.clone(), login.to_string(), cx),
			client,
			login,
			on_back: Rc::new(|_, _| {}),
			on_open_login: Rc::new(|_, _| {}),
			_typed: [
				cx.observe(&description, |_, _, cx| cx.notify()),
				cx.observe(&email, |_, _, cx| cx.notify()),
			],
			description,
			email,
		}
	}

	/// Called to leave the screen, which aborts what it still sends if it is dropped.
	#[must_use]
	pub fn on_back(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
		self.on_back = Rc::new(handler);
		self
	}

	/// Called to have a user who is signed out sign in, as they must to report somebody.
	#[must_use]
	pub fn on_open_login(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
		self.on_open_login = Rc::new(handler);
		self
	}

	/// Lets the user go on as the user that the client has just been
	/// [signed in](TwitchClient::sign_in) as. A report that is being written stays.
	pub fn refresh(&mut self, cx: &mut Context<Self>) {
		match &mut self.state {
			State::Writing(form) => {
				if matches!(form.sending, Sending::SignedOut) {
					form.sending = Sending::No;
				}
			}
			State::Loading { .. } | State::SignedOut | State::Failed(_) => self.reload(cx),
			State::Sent => {}
		}
		cx.notify();
	}

	fn reload(&mut self, cx: &mut Context<Self>) {
		self.state = Self::load(self.client.clone(), self.login.to_string(), cx);
		cx.notify();
	}

	fn load(client: TwitchClient, login: String, cx: &mut Context<Self>) -> State {
		let request = cx.spawn(async move |this, cx| {
			let state = match load_draft(&client, login).await {
				Ok(draft) => State::Writing(Box::new(Form {
					draft,
					shows_all_reasons: false,
					is_truthful: false,
					shows_problems: false,
					sending: Sending::No,
				})),
				Err(ApiError::SignedOut(_) | ApiError::SessionEnded) => State::SignedOut,
				Err(ApiError::NotFound(_)) => State::Failed("Twitch has no such user."),
				Err(error) => {
					log::warn!("loading what can be reported failed: {error}");
					State::Failed("Couldn't load what you can report.")
				}
			};
			// The request is aborted when the screen goes, so the screen is there.
			let _ = this.update(cx, |this, cx| {
				this.state = state;
				cx.notify();
			});
		});
		State::Loading { _request: request }
	}

	/// The form, if the user can write in it.
	fn open_form(&mut self) -> Option<&mut Form> {
		match &mut self.state {
			State::Writing(form) if !form.is_sending() => Some(form),
			_ => None,
		}
	}

	fn choose(&mut self, question: Question, at: usize, cx: &mut Context<Self>) {
		if let Some(form) = self.open_form() {
			form.draft.choose(question, at);
			form.shows_all_reasons = false;
			cx.notify();
		}
	}

	/// Takes back the last answer, and returns `false` if there is none to take back.
	fn undo(&mut self, cx: &mut Context<Self>) -> bool {
		let Some(form) = self.open_form() else {
			return false;
		};
		form.sending = Sending::No;
		form.shows_problems = false;
		cx.notify();
		form.draft.undo()
	}

	fn can_undo(&self) -> bool {
		matches!(&self.state, State::Writing(form) if !form.is_sending() && form.draft.can_undo())
	}

	fn send(&mut self, cx: &mut Context<Self>) {
		let State::Writing(form) = &mut self.state else {
			return;
		};
		if form.is_sending() {
			return;
		}
		let Step::Statement(answers) = form.draft.step() else {
			return;
		};
		let statement = Statement {
			description: self.description.read(cx).text(),
			email: self.email.read(cx).text(),
			is_truthful: form.is_truthful,
		};
		form.shows_problems = true;
		if let Some(report) = form.draft.report(answers, statement) {
			let client = self.client.clone();
			let request = cx.spawn(async move |this, cx| {
				let sent = client.send(report).await;
				// The request is aborted when the screen goes, so the screen is there.
				let _ = this.update(cx, |this, cx| this.sent(sent, cx));
			});
			form.sending = Sending::Running { _request: request };
		}
		cx.notify();
	}

	fn sent(&mut self, sent: Result<(), ApiError>, cx: &mut Context<Self>) {
		let sending = match sent {
			Ok(()) => {
				self.state = State::Sent;
				cx.notify();
				return;
			}
			Err(ApiError::SignedOut(_) | ApiError::SessionEnded) => Sending::SignedOut,
			Err(error) => {
				// A GraphQL error can quote the report.
				if matches!(error, ApiError::GraphQl { .. }) {
					log::warn!("Twitch refused a report");
				} else {
					log::warn!("reporting a user failed: {error}");
				}
				Sending::Failed(refusal(&error))
			}
		};
		if let State::Writing(form) = &mut self.state {
			form.sending = sending;
		}
		cx.notify();
	}

	fn body(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
		match &self.state {
			State::Loading { .. } => loading_row("loading", "Loading")
				.py(spacing::XXL)
				.into_any_element(),
			State::SignedOut => self.login_offer().into_any_element(),
			State::Failed(message) => column()
				.items_center()
				.child(ErrorBanner::new(*message))
				.child(
					Button::tonal("retry", "Try again")
						.icon(REFRESH.svg())
						.on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
				)
				.into_any_element(),
			State::Writing(form) => self.form(form, window, cx).into_any_element(),
			State::Sent => self.confirmation(window, cx).into_any_element(),
		}
	}

	fn login_offer(&self) -> Div {
		let open_login = Rc::clone(&self.on_open_login);
		column()
			.items_center()
			.child(EmptyMessage::new("Log in to report somebody to Twitch."))
			.child(
				Button::filled("log-in", "Log in with Twitch")
					.icon(LOGIN.svg())
					.on_click(move |_, window, cx| open_login(window, cx)),
			)
	}

	fn form(&self, form: &Form, window: &Window, cx: &Context<Self>) -> Div {
		match form.draft.step() {
			Step::Content(contents) => {
				let rows = contents.iter().enumerate().map(|(at, content)| {
					choice(Question::Content, at, content.label(), None, window, cx)
				});
				question("Where is the problem?", window, cx)
					.child(SegmentedGroup::new().children(rows))
			}
			Step::Reason(content) => reasons(form, content, window, cx),
			Step::Detail(reason) => {
				let rows = reason.details.iter().enumerate();
				let rows = rows
					.map(|(at, detail)| reason_choice(Question::Detail, at, detail, window, cx));
				question("Can you give us more information?", window, cx)
					.child(SegmentedGroup::new().children(rows))
			}
			Step::Statement(answers) => self.statement(form, answers, window, cx),
			Step::DeadEnd(dead_end) => dead_end_page(dead_end, window, cx),
		}
	}

	/// The ID of what scrolls, which is another one for each step so that each starts at its top.
	fn page_id(&self) -> &'static str {
		let State::Writing(form) = &self.state else {
			return "page";
		};
		match form.draft.step() {
			Step::Content(_) => "content",
			Step::Reason(_) => "reason",
			Step::Detail(_) => "detail",
			Step::Statement(_) => "statement",
			Step::DeadEnd(_) => "dead-end",
		}
	}

	fn statement(
		&self, form: &Form, answers: Answers<'_>, window: &Window, cx: &Context<Self>,
	) -> Div {
		let is_sending = form.is_sending();
		let description = self.description.read(cx).text();
		let statement = Statement {
			description,
			email: self.email.read(cx).text(),
			is_truthful: form.is_truthful,
		};
		let problems = if form.shows_problems {
			form.draft.problems(answers, statement)
		} else {
			Problems::default()
		};
		let count = format!("{} / {MAX_DESCRIPTION}", length(description));
		let prompt = if answers.reason.id == "other_illegality" {
			"Why do you believe this content is illegal? You must cite the specific law you believe \
			 is violated and describe the relevant image or statement."
		} else {
			"Tell us more. Please include a timestamp if applicable."
		};
		let failure = match form.sending {
			Sending::No | Sending::Running { .. } => None,
			Sending::SignedOut => Some(self.login_offer().into_any_element()),
			Sending::Failed(message) => Some(ErrorBanner::new(message).into_any_element()),
		};
		let submit = if is_sending {
			LoadingIndicator::indeterminate("sending", "Sending").into_any_element()
		} else {
			Button::filled("send", "Send report")
				.icon(SEND.svg())
				.on_click(cx.listener(|this, _, _, cx| this.send(cx)))
				.into_any_element()
		};
		question(prompt, window, cx)
			.child(summary(answers, window, cx))
			.child(
				TextField::outlined("description", &self.description)
					.label("Description")
					.supporting_text(match problems.description {
						Some(problem) => format!("{problem} {count}"),
						None => count,
					})
					.error(problems.description.is_some())
					.disabled(is_sending)
					.w_full(),
			)
			.when(form.draft.needs_declaration(), |page| {
				page.children(self.declaration(form, answers, &problems, cx))
			})
			.children(failure)
			.child(div().flex().justify_center().child(submit))
	}

	/// The fields for what the EU's Digital Services Act wants.
	fn declaration(
		&self, form: &Form, answers: Answers<'_>, problems: &Problems, cx: &Context<Self>,
	) -> [AnyElement; 2] {
		let is_sending = form.is_sending();
		let email = TextField::outlined("email", &self.email)
			.label("Your email address")
			.input_type(InputType::Email)
			.single_line()
			.error(problems.email.is_some())
			.disabled(is_sending)
			.w_full();
		let anonymous = answers
			.can_be_anonymous()
			.then_some("You can leave this empty to stay anonymous.");
		let email = match problems.email.or(anonymous) {
			Some(text) => email.supporting_text(text),
			None => email,
		};
		let truthful = ListItem::toggleable(
			"truthful",
			"I verify that the information filed is truthful",
			form.is_truthful,
		)
		.leading(Checkbox::new("truthful-box", "", form.is_truthful).disabled(is_sending))
		.disabled(is_sending)
		.on_change(cx.listener(|this, is_truthful, _, cx| {
			if let Some(form) = this.open_form() {
				form.is_truthful = *is_truthful;
				cx.notify();
			}
		}));
		let truthful = div()
			.flex()
			.flex_col()
			.gap(spacing::XS)
			.child(truthful)
			.children(problems.truthful.map(ErrorBanner::new));
		[email.into_any_element(), truthful.into_any_element()]
	}

	fn confirmation(&self, window: &Window, cx: &App) -> Div {
		let scheme = color_scheme(window, cx);
		let on_back = Rc::clone(&self.on_back);
		column()
			.items_center()
			.text_center()
			.child(CHECK_CIRCLE.svg().size(px(48.)).text_color(scheme.primary))
			.child(title("Thank you for submitting your report", window, cx))
			.child(paragraph(
				"Twitch's specialists will review it and take action on their findings.",
				window,
				cx,
			))
			.child(
				Button::filled("done", "Done").on_click(move |_, window, cx| on_back(window, cx)),
			)
	}
}

impl Form {
	const fn is_sending(&self) -> bool {
		matches!(self.sending, Sending::Running { .. })
	}
}

impl Render for ReportScreen {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let this = cx.entity();
		let on_back = Rc::clone(&self.on_back);
		let back = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
			if !this.update(cx, Self::undo) {
				on_back(window, cx);
			}
		};
		div()
			.id("report")
			.flex()
			.flex_col()
			.size_full()
			.bg(color_scheme(window, cx).background)
			.safe_area_padding_at(Sides::TOP | Sides::LEFT | Sides::RIGHT | Sides::BOTTOM)
			.avoid_keyboard()
			// Back goes to the app while there is no answer to take back.
			.when(self.can_undo(), |screen| {
				screen.on_back(cx.listener(|this, _, _, cx| {
					this.undo(cx);
				}))
			})
			.child(PageHeader::new(format!("Report {}", self.login)).on_back(back))
			.child(
				div()
					.id(self.page_id())
					.flex_1()
					.min_h_0()
					.overflow_y_scroll()
					.child(
						div()
							.w_full()
							.max_w(px(640.))
							.mx_auto()
							.px(spacing::LG)
							.pb(spacing::XXL)
							.child(self.body(window, cx)),
					),
			)
	}
}

async fn load_draft(client: &TwitchClient, login: String) -> Result<Draft, ApiError> {
	let users = client.send(Users(UserKeys::Logins(vec![login]))).await?;
	let user = users
		.into_iter()
		.next()
		.ok_or(ApiError::NotFound("a report"))?
		.user;
	let session_id = Uuid::new_v4().to_string();
	let options = ReportOptions {
		user_id: user.id.clone(),
		session_id: session_id.clone(),
	};
	let choices = client.send(options).await?;
	Ok(Draft::new(user, session_id, choices))
}

/// What to tell the user about a report that Twitch did not take because of `error`.
fn refusal(error: &ApiError) -> &'static str {
	let ApiError::Rejected { code, .. } = error else {
		return "Couldn't send the report. Try again.";
	};
	match code.as_deref() {
		Some("INVALID_DESCRIPTION_TOO_LONG") => "Twitch says the description is too long.",
		Some("INVALID_EMAIL") => "Twitch says the email address is invalid.",
		Some("INVALID_NO_WHISPERS_WITH_TARGET") => {
			"Twitch finds no whispers between you and this user."
		}
		_ => "Twitch didn't take the report. Try again later.",
	}
}

fn reasons(form: &Form, content: &Content, window: &Window, cx: &Context<ReportScreen>) -> Div {
	let row =
		|&at: &usize| reason_choice(Question::Reason, at, form.draft.reason_at(at), window, cx);
	let is_complete = form.shows_all_reasons || content.main_reasons.is_empty();
	let others: &[usize] = if is_complete {
		&content.other_reasons
	} else {
		&[]
	};
	let rows = content.main_reasons.iter().chain(others).map(row);
	let page = question("Why are you submitting this report?", window, cx)
		.child(SegmentedGroup::new().children(rows));
	if is_complete {
		return page;
	}
	page.when(!content.other_reasons.is_empty(), |page| {
		let show_all = cx.listener(|this, _, _, cx| {
			if let Some(form) = this.open_form() {
				form.shows_all_reasons = true;
				cx.notify();
			}
		});
		page.child(
			div()
				.flex()
				.child(Button::text("more-reasons", "More reasons").on_click(show_all)),
		)
	})
}

fn reason_choice(
	question: Question, at: usize, reason: &Reason, window: &Window, cx: &Context<ReportScreen>,
) -> Stateful<Div> {
	choice(
		question,
		at,
		reason.title.clone(),
		reason.description.clone(),
		window,
		cx,
	)
}

/// A row that answers `question` with the choice at `at`.
fn choice(
	question: Question, at: usize, label: String, description: Option<String>, window: &Window,
	cx: &Context<ReportScreen>,
) -> Stateful<Div> {
	let scheme = color_scheme(window, cx);
	let typography = &Theme::global(cx).typography;
	let description = description
		.filter(|description| !description.is_empty())
		.map(|description| {
			div()
				.type_style(typography.body_medium)
				.text_color(scheme.on_surface_variant)
				.child(description)
		});
	div()
		.id(("choice", at))
		.flex()
		.items_center()
		.gap(spacing::MD)
		.min_h(px(56.))
		.px(spacing::LG)
		.py(spacing::MD)
		.ripple(scheme.on_surface.alpha(0.1))
		.accessibility(|row| row.role(Role::Button))
		.on_click(cx.listener(move |this, _, _, cx| this.choose(question, at, cx)))
		.child(
			div()
				.flex_1()
				.min_w_0()
				.child(
					div()
						.type_style(typography.body_large)
						.font_weight(FontWeight::SEMIBOLD)
						.text_color(scheme.on_surface)
						.child(label),
				)
				.children(description),
		)
		.child(
			div()
				.flex_none()
				.accessibility(Accessibility::hidden)
				.child(
					CHEVRON_RIGHT
						.svg()
						.auto_mirrored()
						.size(px(24.))
						.text_color(scheme.on_surface_variant),
				),
		)
}
