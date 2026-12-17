//! A report as far as the user has made it.

use super::operations::{Choices, Content, CreateReport, DeadEnd, Declaration, Reason};
use crate::api::User;

/// How long a description can be, in UTF-16 code units, as Twitch's website counts.
pub const MAX_DESCRIPTION: usize = 2_000;
const MAX_EMAIL: usize = 254;

/// The answers that the user has given to Twitch's questions about `user`, which are asked one
/// after another.
pub struct Draft {
	pub user: User,
	session_id: String,
	choices: Choices,
	/// The places of the answers in the lists that they were chosen from.
	content: Option<usize>,
	reason: Option<usize>,
	detail: Option<usize>,
}

/// What there is to ask next.
#[derive(Debug, PartialEq, Eq)]
pub enum Step<'a> {
	Content(&'a [Content]),
	Reason(&'a Content),
	/// What it is in particular about a reason that has details.
	Detail(&'a Reason),
	/// What the user writes under their answers, after which the report is done.
	Statement(Answers<'a>),
	/// Twitch takes no report with these answers.
	DeadEnd(DeadEnd),
}

/// A question that is answered by choosing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
	Content,
	Reason,
	Detail,
}

/// All answers that a report needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answers<'a> {
	pub content: &'a Content,
	pub reason: &'a Reason,
	pub detail: Option<&'a Reason>,
}

impl Answers<'_> {
	/// Whether Twitch takes a report with these answers without an email address, where it wants
	/// one.
	pub fn can_be_anonymous(self) -> bool {
		self.detail.is_some_and(|detail| detail.id == "csam")
	}
}

/// What the user writes in a report.
#[derive(Clone, Copy)]
pub struct Statement<'a> {
	pub description: &'a str,
	pub email: &'a str,
	/// Whether the user says that the report is true.
	pub is_truthful: bool,
}

/// Why a report is not ready to be sent.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Problems {
	pub description: Option<&'static str>,
	pub email: Option<&'static str>,
	pub truthful: Option<&'static str>,
}

impl Draft {
	/// A report about `user` with none of the `choices` made, unless there is only one.
	pub fn new(user: User, session_id: String, choices: Choices) -> Self {
		let mut draft = Self {
			user,
			session_id,
			choices,
			content: None,
			reason: None,
			detail: None,
		};
		draft.content = draft.has_one_content().then_some(0);
		draft
	}

	fn has_one_content(&self) -> bool {
		self.choices.contents.len() == 1
	}

	pub fn step(&self) -> Step<'_> {
		let Some(content) = self.content() else {
			return Step::Content(&self.choices.contents);
		};
		if let Some(dead_end) = content.dead_end {
			return Step::DeadEnd(dead_end);
		}
		let Some(reason) = self.reason() else {
			return Step::Reason(content);
		};
		if let Some(dead_end) = reason.dead_end {
			return Step::DeadEnd(dead_end);
		}
		let detail = self.detail.and_then(|detail| reason.details.get(detail));
		if detail.is_none() && !reason.details.is_empty() {
			return Step::Detail(reason);
		}
		if let Some(dead_end) = detail.and_then(|detail| detail.dead_end) {
			return Step::DeadEnd(dead_end);
		}
		Step::Statement(Answers {
			content,
			reason,
			detail,
		})
	}

	fn content(&self) -> Option<&Content> {
		self.choices.contents.get(self.content?)
	}

	fn reason(&self) -> Option<&Reason> {
		self.choices.reasons.get(self.reason?)
	}

	/// The reason that is at `at` in the list of all of them.
	pub fn reason_at(&self, at: usize) -> &Reason {
		&self.choices.reasons[at]
	}

	/// Answers `question` with the choice at `at`, if that is what the current
	/// [step](Self::step) asks.
	pub fn choose(&mut self, question: Question, at: usize) {
		let answer = match (question, self.step()) {
			(Question::Content, Step::Content(_)) => &mut self.content,
			(Question::Reason, Step::Reason(_)) => &mut self.reason,
			(Question::Detail, Step::Detail(_)) => &mut self.detail,
			_ => return,
		};
		*answer = Some(at);
	}

	/// Whether there is an answer to [undo](Self::undo).
	pub fn can_undo(&self) -> bool {
		self.reason.is_some() || (self.content.is_some() && !self.has_one_content())
	}

	/// Takes back the last answer, and returns `false` if there is none that the user gave.
	pub fn undo(&mut self) -> bool {
		if !self.can_undo() {
			return false;
		}
		if self.detail.take().is_none() && self.reason.take().is_none() {
			self.content = None;
		}
		true
	}

	pub const fn needs_declaration(&self) -> bool {
		self.choices.needs_declaration
	}

	/// What is wrong with `statement` in a report with `answers`.
	pub fn problems(&self, answers: Answers<'_>, statement: Statement<'_>) -> Problems {
		let mut problems = Problems {
			description: description_problem(statement.description),
			..Problems::default()
		};
		if self.needs_declaration() {
			let email = statement.email.trim();
			if !(is_email(email) || email.is_empty() && answers.can_be_anonymous()) {
				problems.email = Some("Enter a valid email address.");
			}
			if !statement.is_truthful {
				problems.truthful = Some("Confirm this to send the report.");
			}
		}
		problems
	}

	/// The report with `answers` and `statement`, unless the statement has problems.
	pub fn report(&self, answers: Answers<'_>, statement: Statement<'_>) -> Option<CreateReport> {
		if self.problems(answers, statement) != Problems::default() {
			return None;
		}
		let email = statement.email.trim();
		Some(CreateReport {
			user_id: self.user.id.clone(),
			session_id: self.session_id.clone(),
			content: answers.content.kind.clone(),
			reason: answers.reason.id.clone(),
			detailed_reason: answers.detail.map(|detail| detail.id.clone()),
			description: statement.description.trim().to_owned(),
			declaration: self.needs_declaration().then(|| Declaration {
				reporter_email: (!email.is_empty()).then(|| email.to_owned()),
			}),
		})
	}
}

/// How long `description` is as Twitch counts.
pub fn length(description: &str) -> usize {
	description.trim().encode_utf16().count()
}

fn description_problem(description: &str) -> Option<&'static str> {
	match length(description) {
		0 => Some("Describe what happened."),
		1..=MAX_DESCRIPTION => None,
		_ => Some("This is too long."),
	}
}

fn is_email(text: &str) -> bool {
	let Some((name, domain)) = text.rsplit_once('@') else {
		return false;
	};
	let is_domain = domain.contains('.') && domain.split('.').all(|label| !label.is_empty());
	!name.is_empty()
		&& !name.contains('@')
		&& is_domain
		&& text.len() <= MAX_EMAIL
		&& !text.contains(char::is_whitespace)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn reason(id: &str, details: Vec<Reason>) -> Reason {
		Reason {
			id: id.to_owned(),
			title: id.to_owned(),
			description: None,
			dead_end: None,
			details,
		}
	}

	/// A report of which only the detail, a threat or a child, is still to be chosen.
	fn draft(needs_declaration: bool) -> Draft {
		let user = User {
			id: "1".to_owned(),
			login: "ann".to_owned(),
			display_name: "Ann".to_owned(),
			is_partner: false,
			profile_image_url: None,
		};
		let details = vec![reason("threat", Vec::new()), reason("csam", Vec::new())];
		let mut draft = Draft::new(user, "session".to_owned(), Choices {
			contents: vec![Content {
				kind: "CHAT_REPORT".to_owned(),
				dead_end: None,
				main_reasons: vec![0],
				other_reasons: Vec::new(),
			}],
			reasons: vec![reason("harassment", details)],
			needs_declaration,
		});
		draft.choose(Question::Reason, 0);
		draft
	}

	fn problems(draft: &Draft, statement: Statement<'_>) -> Problems {
		let Step::Statement(answers) = draft.step() else {
			panic!("the draft has all answers");
		};
		draft.problems(answers, statement)
	}

	#[test]
	fn a_question_with_one_answer_is_not_asked() {
		let mut draft = draft(false);
		draft.choose(Question::Detail, 1);
		assert!(matches!(draft.step(), Step::Statement(_)));
		assert!(draft.undo());
		assert!(matches!(draft.step(), Step::Detail(_)));
		assert!(draft.undo());
		assert!(matches!(draft.step(), Step::Reason(_)));
		assert!(!draft.can_undo() && !draft.undo());
		assert!(matches!(draft.step(), Step::Reason(_)));
	}

	#[test]
	fn a_description_is_as_long_as_twitch_counts() {
		let mut draft = draft(false);
		draft.choose(Question::Detail, 0);
		let longest = "\u{1F600}".repeat(MAX_DESCRIPTION / 2);
		for (description, is_valid) in [
			(" \n\t".to_owned(), false),
			("a".to_owned(), true),
			(format!("  {longest}  "), true),
			(format!("{longest}a"), false),
		] {
			let problems = problems(&draft, Statement {
				description: &description,
				email: "",
				is_truthful: false,
			});
			assert_eq!(problems.description.is_none(), is_valid);
			assert_eq!((problems.email, problems.truthful), (None, None));
		}
	}

	#[test]
	fn only_an_email_address_is_taken_for_one() {
		let takes = |draft: &Draft, email: &str| {
			let problems = problems(draft, Statement {
				description: "Help",
				email,
				is_truthful: true,
			});
			problems.email.is_none()
		};
		let mut draft = draft(true);
		draft.choose(Question::Detail, 0);
		for email in ["me@example.com", " a.b+c@mail.example.org "] {
			assert!(takes(&draft, email), "{email:?}");
		}
		let too_long = format!("{}@example.com", "a".repeat(MAX_EMAIL));
		for email in [
			"",
			"me",
			"@example.com",
			"me@example",
			"me@example.",
			"me@you@example.com",
			"me and you@example.com",
			&too_long,
		] {
			assert!(!takes(&draft, email), "{email:?}");
		}

		draft.undo();
		draft.choose(Question::Detail, 1);
		assert!(takes(&draft, ""), "these reports can be anonymous");
		assert!(!takes(&draft, "me"));
	}
}
