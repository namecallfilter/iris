//! What Twitch can be told about a user, and telling it. Neither operation has a `Debug` output, as
//! a report has what the user wrote and may have their email address.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use crate::api::{ApiError, Auth, Operation};

/// The version of the questions on Twitch's website that the app knows how to ask.
const WIZARD_VERSION: &str = "1.0";

/// The countries whose users Twitch asks for what the EU's Digital Services Act wants.
// https://assets.twitch.tv/assets/features.report-user.components.report-wizard.container-095bb5399470eeab6fb7.js
const DSA_COUNTRIES: [&str; 30] = [
	"AT", "BE", "BG", "CY", "CZ", "DE", "DK", "EE", "ES", "FI", "FR", "GR", "HR", "HU", "IE", "IS",
	"IT", "LI", "LT", "LU", "LV", "MT", "NL", "NO", "PL", "PT", "RO", "SE", "SI", "SK",
];

/// What the user can report another user for.
pub struct ReportOptions {
	pub user_id: String,
	/// What the report that follows is sent with.
	pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choices {
	pub contents: Vec<Content>,
	pub reasons: Vec<Reason>,
	/// Whether the report needs an email address and the word of the user that it is true.
	pub needs_declaration: bool,
}

/// Where on Twitch the problem is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
	/// Such as `CHAT_REPORT`.
	pub kind: String,
	pub dead_end: Option<DeadEnd>,
	/// The reasons that fit best, by their place in [`Choices::reasons`].
	pub main_reasons: Vec<usize>,
	pub other_reasons: Vec<usize>,
}

/// Why something is reported, in general or, in the details of another reason, in particular.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Reason {
	pub id: String,
	pub title: String,
	pub description: Option<String>,
	#[serde(rename = "deadEndType", deserialize_with = "dead_end")]
	pub dead_end: Option<DeadEnd>,
	#[serde(rename = "detailedReasons", default, deserialize_with = "nullable")]
	pub details: Vec<Self>,
}

/// Why Twitch takes no report here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeadEnd {
	IntellectualProperty,
	OffPlatform,
	/// The report is made from the clip or the video itself.
	OtherPlace,
	Misinformation,
	Unknown,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionsData {
	report_wizard: Option<WizardData>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WizardData {
	reasons: ReasonsData,
	#[serde(deserialize_with = "nullable")]
	reportable_content: Vec<ContentData>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReasonsData {
	country_code: Option<String>,
	#[serde(deserialize_with = "nullable")]
	to_s_and_country_reasons: Vec<Reason>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContentData {
	#[serde(rename = "type")]
	kind: String,
	#[serde(rename = "deadEndType", deserialize_with = "dead_end")]
	dead_end: Option<DeadEnd>,
	#[serde(deserialize_with = "nullable")]
	applicable_reasons: Vec<ApplicableReason>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApplicableReason {
	visibility: Option<String>,
	report_reason: ReasonId,
}

#[derive(Deserialize)]
struct ReasonId {
	id: String,
}

/// Reads a list that can be `null`, as any of its entries can, which are left out.
fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
	deserializer: D,
) -> Result<Vec<T>, D::Error> {
	let entries: Option<Vec<Option<T>>> = Option::deserialize(deserializer)?;
	Ok(entries.into_iter().flatten().flatten().collect())
}

fn dead_end<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<DeadEnd>, D::Error> {
	let kind: Option<String> = Option::deserialize(deserializer)?;
	Ok(match kind.as_deref() {
		None | Some("REPORTABLE") => None,
		Some("LINK_DMCA_GUIDELINES") => Some(DeadEnd::IntellectualProperty),
		Some("LINK_OFF_PLATFORM_GUIDELINES") => Some(DeadEnd::OffPlatform),
		Some("REPORT_FROM_CLIP" | "REPORT_FROM_VOD") => Some(DeadEnd::OtherPlace),
		Some("MISINFORMATION") => Some(DeadEnd::Misinformation),
		Some(_) => Some(DeadEnd::Unknown),
	})
}

impl Operation for ReportOptions {
	type Data = OptionsData;
	type Output = Choices;

	const DOCUMENT: &'static str = include_str!("graphql/ReportOptions.graphql");
	const NAME: &'static str = "ReportOptions";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({
			"userID": self.user_id,
			"sessionID": self.session_id,
			"version": WIZARD_VERSION,
		})
	}

	fn output(&self, data: OptionsData) -> Result<Choices, ApiError> {
		let wizard = data.report_wizard.ok_or(ApiError::Incomplete(Self::NAME))?;
		let country = wizard.reasons.country_code;
		let reasons = wizard.reasons.to_s_and_country_reasons;
		let contents: Vec<_> = wizard
			.reportable_content
			.into_iter()
			.map(|content| Content::new(content, &reasons))
			.collect();
		if contents.is_empty() {
			return Err(ApiError::Incomplete(Self::NAME));
		}
		Ok(Choices {
			contents,
			reasons,
			needs_declaration: country
				.is_some_and(|country| DSA_COUNTRIES.contains(&country.as_str())),
		})
	}
}

impl Content {
	fn new(content: ContentData, reasons: &[Reason]) -> Self {
		let mut main_reasons = Vec::new();
		let mut other_reasons = Vec::new();
		for applicable in content.applicable_reasons {
			let mut all = reasons.iter();
			if let Some(at) = all.position(|reason| reason.id == applicable.report_reason.id) {
				if applicable.visibility.as_deref() == Some("MAIN") {
					main_reasons.push(at);
				} else {
					other_reasons.push(at);
				}
			}
		}
		let no_reasons = main_reasons.is_empty() && other_reasons.is_empty();
		Self {
			kind: content.kind,
			dead_end: content.dead_end.or(no_reasons.then_some(DeadEnd::Unknown)),
			main_reasons,
			other_reasons,
		}
	}

	/// What the kind of content is called.
	pub fn label(&self) -> String {
		let label = match self.kind.as_str() {
			"ALERT_REPORT" => "Alerts and graphic overlays",
			"CHANNEL_POINTS_REPORT" => "Power-ups & Channel Points",
			"CHAT_REPORT" => "Chat messages",
			"GIF_MESSAGE_REPORT" => "GIF",
			"LIVESTREAM_REPORT" => "Live stream",
			"OFF_PLATFORM_REPORT" => "Off-Twitch behavior",
			"SUB_BADGE_REPORT" => "Subscriber badge",
			"USER_REPORT" => "User (avatar, Channel Points, panels, tags, etc.)",
			"VOD_COMMENT_REPORT" => "VOD comment",
			"VOD_REPORT" => "VOD or highlight",
			"WHISPER_REPORT" => "Whispers",
			kind => return humanized(kind),
		};
		label.to_owned()
	}
}

/// `kind`, such as `CREATOR_GOAL_REPORT`, as in `Creator goal`.
fn humanized(kind: &str) -> String {
	let name = kind.strip_suffix("_REPORT").unwrap_or(kind);
	let name = name.replace('_', " ").to_lowercase();
	let mut letters = name.chars();
	let first = letters.next().map(|first| first.to_ascii_uppercase());
	first.into_iter().chain(letters).collect()
}

/// Reports a user to Twitch.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateReport {
	#[serde(rename = "targetUserID")]
	pub user_id: String,
	/// That of the [`ReportOptions`] which the report was made from.
	#[serde(rename = "sessionID")]
	pub session_id: String,
	pub content: String,
	pub reason: String,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub detailed_reason: Option<String>,
	pub description: String,
	#[serde(rename = "dsaArgs", skip_serializing_if = "Option::is_none")]
	pub declaration: Option<Declaration>,
}

/// What the EU's Digital Services Act wants from somebody who reports something.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Declaration {
	#[serde(skip_serializing_if = "Option::is_none")]
	pub reporter_email: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportData {
	report_user_content: Option<ReportPayload>,
}

#[derive(Deserialize)]
struct ReportPayload {
	error: Option<ReportError>,
}

#[derive(Deserialize)]
struct ReportError {
	code: Option<String>,
}

impl Operation for CreateReport {
	type Data = ReportData;
	type Output = ();

	const DOCUMENT: &'static str = include_str!("graphql/CreateReport.graphql");
	const NAME: &'static str = "CreateReport";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		let mut input = json!(self);
		// Where the user came from, as Twitch's website says for its page that reports a user.
		input["uiEntryPoint"] = "report_user_page".into();
		json!({"input": input})
	}

	fn output(&self, data: ReportData) -> Result<(), ApiError> {
		let operation = Self::NAME;
		let payload = data.report_user_content.ok_or(ApiError::Rejected {
			operation,
			code: None,
		})?;
		match payload.error {
			Some(ReportError { code }) => Err(ApiError::Rejected { operation, code }),
			None => Ok(()),
		}
	}
}
