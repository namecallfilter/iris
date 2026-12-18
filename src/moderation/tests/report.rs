use gpui::android::HostRequest;

use super::*;
use crate::moderation::ReportScreen;

const WHERE: &str = "Where is the problem?";
const WHY: &str = "Why are you submitting this report?";
const DETAILS: &str = "Can you give us more information?";
const DESCRIBE: &str = "Tell us more. Please include a timestamp if applicable.";
const SEND: &str = "Send report";
const THANKS: &str = "Thank you for submitting your report";

fn screen(twitch: TwitchClient, opened: &Opened, cx: &mut Context<ReportScreen>) -> ReportScreen {
	ReportScreen::new(twitch, "ann", cx)
		.on_back(opened.open("back"))
		.on_open_login(opened.open("login"))
}

fn found(logins: &[&str]) -> Reply {
	let users = logins.iter().map(|login| {
		let mut user = user(login);
		for unknown in ["lastBroadcast", "broadcastSettings", "stream"] {
			user[unknown] = json!(null);
		}
		user
	});
	Reply::data(&json!({"users": Value::from_iter(users)}))
}

/// What a user in `country` can report.
fn options(country: &str) -> Reply {
	let reason = |id: &str, title: &str, dead_end: &str, details: &Value| {
		json!({
			"id": id,
			"title": title,
			"description": format!("About {title}"),
			"deadEndType": dead_end,
			"detailedReasons": details,
		})
	};
	let detail = |id: &str, title: &str| json!({"id": id, "title": title, "description": null, "deadEndType": "REPORTABLE"});
	let applicable =
		|id: &str, visibility: &str| json!({"visibility": visibility, "reportReason": {"id": id}});
	let threats = json!([
		detail("threat", "A threat"),
		null,
		detail("csam", "A child is harmed")
	]);
	Reply::data(&json!({"reportWizard": {
		"reasons": {
			"countryCode": country,
			"toSAndCountryReasons": [
				reason("harassment", "Harassment", "REPORTABLE", &threats),
				reason("spam", "Spam", "REPORTABLE", &json!([])),
				reason("copyright", "Copyright", "LINK_DMCA_GUIDELINES", &json!(null)),
			],
		},
		"reportableContent": [
			{
				"type": "CHAT_REPORT",
				"deadEndType": "REPORTABLE",
				"applicableReasons": [
					applicable("spam", "MAIN"),
					applicable("harassment", "MAIN"),
					applicable("copyright", "SEARCH"),
					applicable("unlisted", "MAIN"),
				],
			},
			{"type": "CREATOR_GOAL_REPORT", "deadEndType": null, "applicableReasons": null},
			{"type": "CLIP_REPORT", "deadEndType": "REPORT_FROM_CLIP", "applicableReasons": []},
		],
	}}))
}

fn report_answer(code: Option<&str>) -> Reply {
	let error = code.map(|code| json!({"code": code}));
	Reply::data(&json!({"reportUserContent": {"error": error}}))
}

/// A server that has the user and the questions for `country`, and answers reports as the test
/// says.
fn twitch_in(country: &'static str) -> (Server, Sender<Reply>) {
	holding("CreateReport", move |request| match operation(request) {
		"Users" => found(&["ann"]),
		"ReportOptions" => options(country),
		other => panic!("the screen asks for {other}"),
	})
}

impl Phone<ReportScreen> {
	/// Opens the screen and answers its questions, so that it waits for a description.
	fn describing(server: &Server) -> Self {
		let mut phone = Self::signed_in(server, screen);
		phone.until_says(WHERE);
		phone.tap("Chat messages");
		phone.tap("Harassment");
		phone.tap("A threat");
		assert!(phone.says(DESCRIBE));
		for asked in ["Users", "ReportOptions"] {
			assert_eq!(operation(&server.received()), asked);
		}
		phone
	}
}

#[test]
fn a_report_has_the_answers_to_twitchs_questions() {
	let (server, answer) = twitch_in("US");
	let mut phone = Phone::signed_in(&server, screen);
	phone.until_says(WHERE);
	let asked = server.received();
	assert_eq!(asked.body["variables"]["logins"], json!(["ann"]));
	let asked = server.received();
	let asked = &asked.body["variables"];
	assert_eq!(asked["userID"], "id-ann");
	assert!(
		phone.says("Creator goal"),
		"Twitch can add kinds of content"
	);

	phone.tap("Chat messages");
	assert!(phone.screen.texts().ends_with(&[
		WHY,
		"Spam",
		"About Spam",
		"Harassment",
		"About Harassment",
		"More reasons"
	]));
	phone.tap("Harassment");
	assert!(phone.says(DETAILS));
	phone.tap("A threat");
	for answer in ["Chat messages", "Harassment", "A threat"] {
		assert!(phone.says(answer), "{answer:?} is in the summary");
	}
	let is_email = |label: &str| label.starts_with("Your email address");
	assert!(!phone.screen.has(|view| is_email(&view.label)));

	phone.write("Description", "  They threatened me at 1:23.\n");
	phone.tap(SEND);
	assert!(phone.screen.has(|view| view.label == "Sending"));
	assert!(!phone.says(SEND), "a report is sent once");
	let report = server.received();
	assert_eq!(
		report.body["variables"],
		json!({"input": {
			"targetUserID": "id-ann",
			"sessionID": asked["sessionID"],
			"content": "CHAT_REPORT",
			"reason": "harassment",
			"detailedReason": "threat",
			"description": "They threatened me at 1:23.",
			"uiEntryPoint": "report_user_page",
		}})
	);
	assert!(report.header("authorization").is_some());

	answer.send(report_answer(None)).unwrap();
	phone.until_says(THANKS);
	phone.tap("Done");
	assert_eq!(phone.opened.take(), ["back"]);
}

/// The host gives the app the taps on what it still shows until it has drawn what came of them.
#[test]
fn a_second_tap_before_the_next_page_is_drawn_does_nothing() {
	let (server, _answer) = twitch_in("US");
	let mut phone = Phone::signed_in(&server, screen);
	phone.until_says(WHERE);
	phone.tap_twice("Chat messages");
	assert!(phone.says(WHY));

	let (server, answer) = twitch_in("US");
	let mut phone = Phone::describing(&server);
	phone.write("Description", "Help");
	phone.tap_twice(SEND);
	assert_eq!(operation(&server.received()), "CreateReport");
	answer.send(report_answer(None)).unwrap();
	phone.until_says(THANKS);
	assert_eq!(server.unseen(), 0);
}

#[test]
fn each_question_starts_at_its_top() {
	let (server, _answer) = twitch_in("US");
	let mut phone = Phone::signed_in(&server, screen);
	phone.until_says(WHERE);
	let page = |phone: &Phone<_>| {
		phone
			.screen
			.only(|view| view.kind == Some(NodeKind::ScrollY))
	};
	let mut pages = vec![page(&phone)];
	for answer in ["Chat messages", "Harassment", "A threat"] {
		phone.tap(answer);
		pages.push(page(&phone));
	}
	for (at, page) in pages.iter().enumerate() {
		assert!(
			!pages[..at].contains(page),
			"page {at} is scrolled on its own"
		);
	}
}

#[test]
fn a_report_without_a_fitting_description_is_not_sent() {
	let (server, _answer) = twitch_in("US");
	let mut phone = Phone::describing(&server);
	assert!(phone.says("0 / 2000"), "the user has not tried yet");
	phone.tap(SEND);
	assert!(phone.says("Describe what happened. 0 / 2000"));
	phone.write("Description", &"a".repeat(2_001));
	assert!(phone.says("This is too long. 2001 / 2000"));
	phone.tap(SEND);
	assert_eq!(server.unseen(), 0);

	let longest = "a".repeat(2_000);
	phone.write("Description", &longest);
	assert!(phone.says("2000 / 2000"));
	phone.tap(SEND);
	let report = server.received();
	assert_eq!(report.body["variables"]["input"]["description"], longest);
}

#[test]
fn a_report_from_the_eu_needs_an_email_address_and_a_declaration() {
	let (server, _answer) = twitch_in("DE");
	let mut phone = Phone::describing(&server);
	phone.write("Description", "Help");
	phone.tap(SEND);
	let email_problem = "Enter a valid email address.";
	let truthful_problem = "Confirm this to send the report.";
	assert!(phone.says(email_problem) && phone.says(truthful_problem));

	phone.write("Your email address", "me@example.com");
	phone.tap("I verify that the information filed is truthful");
	assert!(!phone.says(email_problem) && !phone.says(truthful_problem));
	assert_eq!(server.unseen(), 0);
	phone.tap(SEND);
	let report = server.received();
	let declaration = &report.body["variables"]["input"]["dsaArgs"];
	assert_eq!(*declaration, json!({"reporterEmail": "me@example.com"}));
}

#[test]
fn a_report_that_can_be_anonymous_says_so() {
	let (server, _answer) = twitch_in("DE");
	let mut phone = Phone::describing(&server);
	let optional = "You can leave this empty to stay anonymous.";
	assert!(!phone.says(optional));
	phone.tap("Back");
	phone.tap("A child is harmed");
	assert!(phone.says(optional));
	phone.write("Your email address", "me");
	phone.tap(SEND);
	assert!(phone.says("Enter a valid email address."));

	phone.write("Your email address", "");
	phone.write("Description", "Help");
	phone.tap("I verify that the information filed is truthful");
	phone.tap(SEND);
	let report = server.received();
	assert_eq!(report.body["variables"]["input"]["dsaArgs"], json!({}));
}

#[test]
fn a_report_that_twitch_refuses_can_be_sent_again() {
	let (server, answer) = twitch_in("US");
	let mut phone = Phone::describing(&server);
	phone.write("Description", "Help");
	phone.tap(SEND);
	let refusal = "Twitch says the description is too long.";
	let refused = report_answer(Some("INVALID_DESCRIPTION_TOO_LONG"));
	answer.send(refused).unwrap();
	phone.until_says(refusal);

	phone.tap(SEND);
	assert!(!phone.says(refusal));
	answer.send(Reply::Status(503)).unwrap();
	phone.until_says("Couldn't send the report. Try again.");
	phone.tap(SEND);
	answer.send(report_answer(None)).unwrap();
	phone.until_says(THANKS);
}

#[test]
fn back_takes_back_one_answer_at_a_time_and_then_leaves() {
	let (server, _answer) = twitch_in("US");
	let mut phone = Phone::describing(&server);
	phone.tap("Back");
	assert!(phone.says(DETAILS));
	phone.tap("Back");
	assert!(phone.says(WHY));
	phone.tap("Back");
	assert!(phone.says(WHERE));
	assert_eq!(phone.opened.take().len(), 0);
	phone.tap("Back");
	assert_eq!(phone.opened.take(), ["back"]);
}

#[test]
fn leaving_aborts_the_report() {
	let server = Server::script([found(&["ann"]), options("US"), Reply::Never]);
	let mut phone = Phone::describing(&server);
	phone.write("Description", "Help");
	phone.tap(SEND);
	server.received();
	phone.tap("Back");
	assert_eq!(phone.opened.take(), ["back"]);
	drop(phone);
	server.aborted();
}

#[test]
fn twitch_takes_some_reports_elsewhere() {
	let (server, _answer) = twitch_in("US");
	let mut phone = Phone::signed_in(&server, screen);
	phone.until_says(WHERE);
	phone.tap("Clip");
	let says_where = |text: &&str| text.ends_with("report it from there.");
	assert!(phone.screen.texts().iter().any(says_where));
	phone.tap("Back");
	phone.tap("Creator goal");
	assert!(
		phone.says("Twitch takes this report only on its website or in its own app."),
		"there is no reason to choose"
	);
	phone.tap("Back");

	phone.tap("Chat messages");
	assert!(!phone.says("Copyright"));
	phone.tap("More reasons");
	phone.tap("Copyright");
	assert!(!phone.says(SEND));
	phone.screen.app.take_host_requests();
	phone.tap("Report a copyright violation");
	let requests = phone.screen.app.take_host_requests();
	let opens = |request: &HostRequest| {
		matches!(request, HostRequest::Call { arguments, .. }
			if arguments.contains("https://legal.twitch.com/en/legal/dmca-guidelines/"))
	};
	assert!(requests.iter().any(opens), "{requests:?}");
}

#[test]
fn a_user_who_is_signed_out_logs_in_to_report() {
	let (server, _answer) = twitch_in("US");
	let mut phone = Phone::signed_out(&server, screen);
	phone.until_says(LOG_IN);
	phone.tap(LOG_IN);
	assert_eq!(phone.opened.take(), ["login"]);

	sign_in(&phone.twitch);
	phone.update(ReportScreen::refresh);
	phone.until_says(WHERE);
}

#[test]
fn what_the_user_wrote_stays_while_they_log_in() {
	let (server, answer) = twitch_in("US");
	let mut phone = Phone::describing(&server);
	phone.write("Description", "Help");
	phone.twitch.sign_out();
	phone.tap(SEND);
	phone.until_says(LOG_IN);

	sign_in(&phone.twitch);
	phone.update(ReportScreen::refresh);
	assert!(!phone.says(LOG_IN) && phone.says("4 / 2000"));
	phone.tap(SEND);
	answer.send(report_answer(None)).unwrap();
	phone.until_says(THANKS);
}

#[test]
fn the_questions_can_be_loaded_again() {
	let server = Server::script([
		found(&[]),
		found(&["ann"]),
		Reply::error("service error"),
		found(&["ann"]),
		options("US"),
	]);
	let mut phone = Phone::signed_in(&server, screen);
	phone.until_says("Twitch has no such user.");
	phone.tap(TRY_AGAIN);
	phone.until_says("Couldn't load what you can report.");
	phone.tap(TRY_AGAIN);
	phone.until_says(WHERE);
}
