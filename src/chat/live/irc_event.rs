//! What the lines of [Twitch's chat server](https://dev.twitch.tv/docs/chat/irc/) mean.

use std::iter;
use std::time::Duration;

use jiff::Timestamp;
use tokio_tungstenite::tungstenite::http::Uri;

use super::super::message::{
	Badge, ChatMessage, Chatter, InlineMedia, Media, MessageBody, MessageKind, Moderation,
	ModerationAction, ModerationEvent, ModerationTarget, NoticeKind, Reply, Sender, UserNotice,
	parse_color,
};
use super::irc_line::IrcLine;

#[derive(Debug, PartialEq, Eq)]
pub enum IrcEvent<'a> {
	/// Has to be answered with the same text.
	Ping(&'a str),
	/// The server is about to close the connection.
	Reconnect,
	LoginRefused,
	Joined,
	/// Some modes of the room, or all of them after joining.
	RoomState(IrcLine<'a>),
	UserState(UserState),
	Message(Box<ChatMessage>),
	Moderation(ModerationEvent),
	Notice {
		id: Option<String>,
		text: &'a str,
	},
}

/// How the signed-in user appears in the chat.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserState {
	/// The ID of the message that the user just sent.
	pub message_id: Option<String>,
	pub color: Option<u32>,
	pub badges: Vec<Badge>,
}

impl<'a> IrcEvent<'a> {
	/// Returns what `line` tells about the chat of the channel `login`. `now` stands in for a
	/// missing time.
	pub fn decode(line: IrcLine<'a>, login: &str, now: Timestamp) -> Option<Self> {
		match line.command {
			"PING" => return Some(Self::Ping(line.trailing)),
			"RECONNECT" => return Some(Self::Reconnect),
			"NOTICE" if line.parameters().next() == Some("*") => {
				let text = line.trailing.to_ascii_lowercase();
				let is_about_login = text.contains("auth") || text.contains("login");
				return is_about_login.then_some(Self::LoginRefused);
			}
			_ => {}
		}
		let is_here = line
			.parameters()
			.any(|parameter| parameter.strip_prefix('#') == Some(login));
		if !is_here {
			return None;
		}
		match line.command {
			"366" => Some(Self::Joined),
			"ROOMSTATE" => Some(Self::RoomState(line)),
			"USERSTATE" => Some(Self::UserState(UserState {
				message_id: line.owned_tag("id"),
				color: color(&line),
				badges: badges(&line),
			})),
			"PRIVMSG" => chat_message(&line, now).map(|message| Self::Message(Box::new(message))),
			"USERNOTICE" => user_notice(&line, now).map(|message| Self::Message(Box::new(message))),
			"CLEARMSG" => cleared_message(&line, now).map(Self::Moderation),
			"CLEARCHAT" => cleared_chat(&line, now).map(Self::Moderation),
			"NOTICE" => Some(Self::Notice {
				id: line.owned_tag("msg-id"),
				text: line.trailing,
			}),
			_ => None,
		}
	}
}

fn chat_message(line: &IrcLine<'_>, now: Timestamp) -> Option<ChatMessage> {
	let login = line.prefix.split('!').next()?;
	let action = line
		.trailing
		.strip_prefix("\u{1}ACTION ")
		.and_then(|text| text.strip_suffix('\u{1}'));
	let kind = match action {
		Some(_) => MessageKind::Action,
		None => MessageKind::Text,
	};
	Some(ChatMessage {
		sender: Some(sender(line, login)?),
		body: body(line, action.unwrap_or(line.trailing)),
		reply: reply(line),
		source_channel_id: line.owned_tag("source-room-id"),
		is_first: line.flag("first-msg"),
		is_highlighted: line
			.tag("msg-id")
			.is_some_and(|id| id == "highlighted-message"),
		..ChatMessage::new(line.owned_tag("id")?, sent_at(line, now), kind)
	})
}

fn user_notice(line: &IrcLine<'_>, now: Timestamp) -> Option<ChatMessage> {
	let login = line.tag("login").unwrap_or_default();
	let notice = UserNotice {
		kind: notice_kind(line, &login),
		text: line.owned_tag("system-msg").unwrap_or_default(),
	};
	Some(ChatMessage {
		sender: sender(line, &login),
		body: body(line, line.trailing),
		source_channel_id: line.owned_tag("source-room-id"),
		..ChatMessage::new(
			line.owned_tag("id")?,
			sent_at(line, now),
			MessageKind::Notice(notice),
		)
	})
}

fn notice_kind(line: &IrcLine<'_>, login: &str) -> NoticeKind {
	// Twitch shows gifts without a name as gifts of this account.
	const ANONYMOUS_GIFTER: &str = "ananonymousgifter";
	const ANONYMOUS_GIFTER_ID: &str = "274598607";

	let id = line.tag("msg-id").unwrap_or_default();
	let id = match line.tag("source-msg-id") {
		Some(source_id) if id == "sharedchatnotice" => source_id,
		_ => id,
	};
	match &*id {
		"sub" | "resub" => {
			let months: Option<u32> = line.number("msg-param-multimonth-duration");
			let is_new = line.number("msg-param-multimonth-tenure") == Some(0);
			NoticeKind::Subscription {
				is_prime: line
					.tag("msg-param-sub-plan")
					.is_some_and(|plan| plan == "Prime"),
				prepaid_months: months.filter(|months| is_new && *months > 1),
			}
		}
		"raid" => NoticeKind::Raid {
			viewer_count: line.number("msg-param-viewerCount").unwrap_or_default(),
		},
		"announcement" => NoticeKind::Announcement,
		"viewermilestone"
			if line
				.tag("msg-param-category")
				.is_some_and(|category| category == "watch-streak") =>
		{
			NoticeKind::WatchStreak
		}
		"modiversary" => NoticeKind::ModeratorAnniversary {
			months: line.number("msg-param-months"),
		},
		gift if gift.contains("gift") => NoticeKind::Gift {
			is_anonymous: gift.starts_with("anon")
				|| login.eq_ignore_ascii_case(ANONYMOUS_GIFTER)
				|| line
					.tag("user-id")
					.is_some_and(|id| id == ANONYMOUS_GIFTER_ID),
		},
		other => NoticeKind::Other(other.to_owned()),
	}
}

fn cleared_message(line: &IrcLine<'_>, now: Timestamp) -> Option<ModerationEvent> {
	Some(ModerationEvent {
		target: ModerationTarget::Message {
			id: line.owned_tag("target-msg-id")?,
		},
		login: line.owned_tag("login"),
		moderation: Moderation {
			action: ModerationAction::Delete,
			at: sent_at(line, now),
		},
	})
}

fn cleared_chat(line: &IrcLine<'_>, now: Timestamp) -> Option<ModerationEvent> {
	let login = line.trailing;
	let (target, action) = match line.owned_tag("target-user-id") {
		None if login.is_empty() => (ModerationTarget::Everyone, ModerationAction::Clear),
		None => return None,
		Some(id) => {
			let seconds = line.number("ban-duration").map(Duration::from_secs);
			let action = seconds.map_or(ModerationAction::Ban, ModerationAction::Timeout);
			(ModerationTarget::Chatter { id }, action)
		}
	};
	Some(ModerationEvent {
		target,
		login: (!login.is_empty()).then(|| login.to_owned()),
		moderation: Moderation {
			action,
			at: sent_at(line, now),
		},
	})
}

fn sent_at(line: &IrcLine<'_>, now: Timestamp) -> Timestamp {
	line.number("tmi-sent-ts")
		.and_then(|milliseconds| Timestamp::from_millisecond(milliseconds).ok())
		.unwrap_or(now)
}

fn sender(line: &IrcLine<'_>, login: &str) -> Option<Sender> {
	Some(Sender {
		chatter: Chatter {
			id: line.owned_tag("user-id")?,
			login: login.to_owned(),
			display_name: line
				.owned_tag("display-name")
				.unwrap_or_else(|| login.to_owned()),
		},
		color: color(line),
		badges: badges(line),
	})
}

fn color(line: &IrcLine<'_>) -> Option<u32> {
	line.tag("color").and_then(|color| parse_color(&color))
}

fn badges(line: &IrcLine<'_>) -> Vec<Badge> {
	let badges = line.tag("badges").unwrap_or_default();
	let badges = badges.split(',').filter_map(|badge| badge.split_once('/'));
	let badges = badges.map(|(set_id, version)| Badge {
		set_id: set_id.to_owned(),
		version: version.to_owned(),
	});
	badges.collect()
}

fn reply(line: &IrcLine<'_>) -> Option<Reply> {
	let parent_id = line.owned_tag("reply-parent-msg-id")?;
	let parent_login = line.owned_tag("reply-parent-user-login");
	let parent_sender = parent_login
		.clone()
		.zip(line.owned_tag("reply-parent-user-id"))
		.map(|(login, id)| Chatter {
			id,
			display_name: line
				.owned_tag("reply-parent-display-name")
				.unwrap_or_else(|| login.clone()),
			login,
		});
	let parent_text = line.owned_tag("reply-parent-msg-body").unwrap_or_default();
	let (thread_id, thread_login) = match line.owned_tag("reply-thread-parent-msg-id") {
		Some(id) => (id, line.owned_tag("reply-thread-parent-user-login")),
		None => (parent_id.clone(), parent_login),
	};
	Some(Reply {
		parent_id,
		parent_sender,
		parent_body: MessageBody::new(parent_text, Vec::new()),
		is_parent_moderated: false,
		thread_id,
		thread_login,
	})
}

fn body(line: &IrcLine<'_>, text: &str) -> MessageBody {
	let emotes = line.tag("emotes").unwrap_or_default();
	let gifs = line.tag("gifs").unwrap_or_default();
	if emotes.is_empty() && gifs.is_empty() {
		return MessageBody::new(text.to_owned(), Vec::new());
	}
	// Twitch counts characters and includes the last one, as in `25:0-4,12-16/1902:6-10`.
	let starts = text.char_indices().map(|(start, _)| start);
	let offsets: Vec<usize> = starts.chain(iter::once(text.len())).collect();
	let range = |range: &str| {
		let (first, last) = range.split_once('-')?;
		let (first, last): (usize, usize) = (first.parse().ok()?, last.parse().ok()?);
		Some(*offsets.get(first)?..*offsets.get(last.checked_add(1)?)?)
	};
	let mut media = Vec::new();
	for emote in emotes.split('/') {
		let Some((id, ranges)) = emote.split_once(':') else {
			continue;
		};
		media.extend(
			ranges
				.split(',')
				.filter_map(range)
				.map(|range| InlineMedia {
					range,
					content: Media::Emote { id: id.to_owned() },
				}),
		);
	}
	for gif in gifs.split(',') {
		let mut parts = gif.splitn(3, '|');
		let range = parts.next().and_then(range);
		if let (Some(range), Some(id), Some(url)) = (range, parts.next(), parts.next())
			&& is_web_address(url, &["https"])
		{
			let (id, url) = (id.to_owned(), url.to_owned());
			let content = Media::Gif { id, url };
			media.push(InlineMedia { range, content });
		}
	}
	MessageBody::new(text.to_owned(), media)
}

pub fn is_web_address(address: &str, schemes: &[&str]) -> bool {
	address.parse::<Uri>().is_ok_and(|uri| {
		let has_host = uri.host().is_some_and(|host| !host.is_empty());
		has_host
			&& uri
				.scheme_str()
				.is_some_and(|scheme| schemes.contains(&scheme))
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	fn decode(line: &str) -> Option<IrcEvent<'_>> {
		let line = IrcLine::parse(line).unwrap();
		IrcEvent::decode(line, "channel", Timestamp::UNIX_EPOCH)
	}

	fn decode_message(line: &str) -> ChatMessage {
		match decode(line) {
			Some(IrcEvent::Message(message)) => *message,
			other => panic!("{other:?} is no message"),
		}
	}

	fn emote(id: &str) -> Media {
		Media::Emote { id: id.to_owned() }
	}

	/// Returns the parts of the text that media replace.
	fn replaced(body: &MessageBody) -> Vec<(&str, &Media)> {
		let media = body.media().iter();
		media
			.map(|media| (&body.text()[media.range.clone()], &media.content))
			.collect()
	}

	#[test]
	fn messages_have_their_sender_and_badges() {
		let message = decode_message(
			"@badges=broadcaster/1,subscriber/3006;color=#1E90FF;display-name=Alice;first-msg=1;\
			 id=m1;msg-id=highlighted-message;source-room-id=2;tmi-sent-ts=1642719320727;user-id=77 \
			 :alice!alice@alice.tmi.twitch.tv PRIVMSG #channel :hello: world",
		);
		let badge = |set_id: &str, version: &str| Badge {
			set_id: set_id.to_owned(),
			version: version.to_owned(),
		};
		let expected = ChatMessage {
			sender: Some(Sender {
				chatter: Chatter {
					id: "77".to_owned(),
					login: "alice".to_owned(),
					display_name: "Alice".to_owned(),
				},
				color: Some(0x1e_90ff),
				badges: vec![badge("broadcaster", "1"), badge("subscriber", "3006")],
			}),
			body: MessageBody::new("hello: world".to_owned(), Vec::new()),
			source_channel_id: Some("2".to_owned()),
			is_first: true,
			is_highlighted: true,
			..ChatMessage::new(
				"m1".to_owned(),
				Timestamp::from_millisecond(1_642_719_320_727).unwrap(),
				MessageKind::Text,
			)
		};
		assert_eq!(message, expected);
	}

	#[test]
	fn emotes_are_found_by_characters_in_texts_and_actions() {
		let body = decode_message(
			"@id=1;user-id=7;emotes=25:2-6,8-12/emotesv2_a:14-15 :a!a@a PRIVMSG #channel :😀 Kappa Kappa ab",
		)
		.body;
		let (kappa, other) = (emote("25"), emote("emotesv2_a"));
		let expected = [("Kappa", &kappa), ("Kappa", &kappa), ("ab", &other)];
		assert_eq!(replaced(&body), expected);

		let action = decode_message(
			"@id=1;user-id=7;emotes=25:6-10 :a!a@a PRIVMSG #channel :\u{1}ACTION waves Kappa\u{1}",
		);
		assert_eq!(action.kind, MessageKind::Action);
		assert_eq!(action.body.text(), "waves Kappa");
		assert_eq!(replaced(&action.body), [("Kappa", &kappa)]);
	}

	#[test]
	fn emote_ranges_outside_the_text_are_ignored() {
		let last = usize::MAX;
		let line = format!(
			"@id=1;user-id=7;emotes=25:0-9,3-1,x-2,1,0-{last}/:0-0/26 :a!a@a PRIVMSG #channel :text"
		);
		let body = decode_message(&line).body;
		assert_eq!(replaced(&body), [("t", &emote(""))]);
	}

	#[test]
	fn gifs_keep_their_whole_address() {
		let url = "https://media4.giphy.com/media/a/giphy.gif?cid=1&ep=v1&ct=g";
		let line = format!(
			"@id=1;user-id=7;emotes=25:8-12;gifs=2-6|joS|{url},8-9|x|file:///a.gif,0-99|x|{url} \
			 :a!a@a PRIVMSG #channel :😀 [GIF] Kappa"
		);
		let gif = Media::Gif {
			id: "joS".to_owned(),
			url: url.to_owned(),
		};
		let body = decode_message(&line).body;
		assert_eq!(replaced(&body), [("[GIF]", &gif), ("Kappa", &emote("25"))]);
	}

	#[test]
	fn replies_name_their_parent_and_thread() {
		let parent = "reply-parent-msg-id=p;reply-parent-user-id=77;reply-parent-user-login=alice;\
			reply-parent-display-name=Alice;reply-parent-msg-body=hello\\sworld\\:";
		let line = format!(
			"@id=1;user-id=7;{parent};reply-thread-parent-msg-id=root;\
			 reply-thread-parent-user-login=carol :a!a@a PRIVMSG #channel :@Alice yes"
		);
		let expected = Reply {
			parent_id: "p".to_owned(),
			parent_sender: Some(Chatter {
				id: "77".to_owned(),
				login: "alice".to_owned(),
				display_name: "Alice".to_owned(),
			}),
			parent_body: MessageBody::new("hello world;".to_owned(), Vec::new()),
			is_parent_moderated: false,
			thread_id: "root".to_owned(),
			thread_login: Some("carol".to_owned()),
		};
		assert_eq!(decode_message(&line).reply, Some(expected));

		let line = format!("@id=1;user-id=7;{parent} :a!a@a PRIVMSG #channel :@Alice yes");
		let reply = decode_message(&line).reply.unwrap();
		assert_eq!(reply.thread_id, "p");
		assert_eq!(reply.thread_login.as_deref(), Some("alice"));
	}

	#[test]
	fn notices_say_what_happened() {
		let subscription = |is_prime, prepaid_months| NoticeKind::Subscription {
			is_prime,
			prepaid_months,
		};
		let gift = |is_anonymous| NoticeKind::Gift { is_anonymous };
		let months = "msg-param-multimonth-duration=6;msg-param-multimonth-tenure";
		let cases = [
			(
				"msg-id=resub;msg-param-sub-plan=Prime".to_owned(),
				subscription(true, None),
			),
			(
				format!("msg-id=sub;{months}=0"),
				subscription(false, Some(6)),
			),
			(
				format!("msg-id=resub;{months}=1"),
				subscription(false, None),
			),
			("msg-id=subgift".to_owned(), gift(false)),
			("msg-id=anonsubgift".to_owned(), gift(true)),
			(
				"msg-id=submysterygift;login=AnAnonymousGifter".to_owned(),
				gift(true),
			),
			(
				"msg-id=sharedchatnotice;source-msg-id=giftpaidupgrade".to_owned(),
				gift(false),
			),
			(
				"msg-id=raid;msg-param-viewerCount=15".to_owned(),
				NoticeKind::Raid { viewer_count: 15 },
			),
			("msg-id=announcement".to_owned(), NoticeKind::Announcement),
			(
				"msg-id=viewermilestone;msg-param-category=watch-streak".to_owned(),
				NoticeKind::WatchStreak,
			),
			(
				"msg-id=viewermilestone;msg-param-category=other".to_owned(),
				NoticeKind::Other("viewermilestone".to_owned()),
			),
			(
				"msg-id=modiversary;msg-param-months=12".to_owned(),
				NoticeKind::ModeratorAnniversary { months: Some(12) },
			),
		];
		for (tags, kind) in cases {
			let line = format!(
				"@id=1;system-msg=It\\shappened.;{tags} :tmi.twitch.tv USERNOTICE #channel :Great!"
			);
			let message = decode_message(&line);
			let text = "It happened.".to_owned();
			assert_eq!(
				message.kind,
				MessageKind::Notice(UserNotice { kind, text }),
				"{tags}"
			);
			assert_eq!(message.body.text(), "Great!");
			assert_eq!(message.sender, None);
		}
	}

	#[test]
	fn a_gift_from_twitch_s_anonymous_account_is_anonymous() {
		let line = "@id=1;msg-id=subgift;login=gifter;user-id=274598607 \
			:tmi.twitch.tv USERNOTICE #channel";
		let MessageKind::Notice(notice) = decode_message(line).kind else {
			panic!("{line} is a notice");
		};
		assert_eq!(notice.kind, NoticeKind::Gift { is_anonymous: true });
	}

	#[test]
	fn moderation_names_its_target() {
		let moderation = |line| match decode(line) {
			Some(IrcEvent::Moderation(event)) => {
				assert_eq!(event.moderation.at.as_millisecond(), 5, "{line}");
				(event.target, event.login, event.moderation.action)
			}
			other => panic!("{other:?} is no moderation"),
		};
		let alice = || Some("alice".to_owned());
		let chatter = || ModerationTarget::Chatter {
			id: "77".to_owned(),
		};
		assert_eq!(
			moderation("@login=alice;target-msg-id=m1;tmi-sent-ts=5 :t CLEARMSG #channel :hello"),
			(
				ModerationTarget::Message {
					id: "m1".to_owned()
				},
				alice(),
				ModerationAction::Delete
			)
		);
		assert_eq!(
			moderation(
				"@ban-duration=350;target-user-id=77;tmi-sent-ts=5 :t CLEARCHAT #channel :alice"
			),
			(
				chatter(),
				alice(),
				ModerationAction::Timeout(Duration::from_secs(350))
			)
		);
		assert_eq!(
			moderation("@target-user-id=77;tmi-sent-ts=5 :t CLEARCHAT #channel :alice"),
			(chatter(), alice(), ModerationAction::Ban)
		);
		assert_eq!(
			moderation("@room-id=1;tmi-sent-ts=5 :t CLEARCHAT #channel"),
			(ModerationTarget::Everyone, None, ModerationAction::Clear)
		);
		// Without the ID, this must not clear the whole chat.
		assert_eq!(decode("@tmi-sent-ts=5 :t CLEARCHAT #channel :alice"), None);
	}

	#[test]
	fn lines_about_other_channels_or_nothing_are_ignored() {
		for line in [
			"@id=1;user-id=7 :a!a@a PRIVMSG #channel2 :text",
			"@id=1;user-id=7 :a!a@a PRIVMSG #other :#channel",
			"@user-id=7 :a!a@a PRIVMSG #channel :without an ID",
			"@id=1 :a!a@a PRIVMSG #channel :without a sender",
			":a!a@a JOIN #channel",
			":tmi.twitch.tv NOTICE * :Something else",
		] {
			assert_eq!(decode(line), None, "{line}");
		}
	}

	#[test]
	fn the_server_says_how_the_connection_is() {
		assert_eq!(
			decode("PING :tmi.twitch.tv"),
			Some(IrcEvent::Ping("tmi.twitch.tv"))
		);
		assert_eq!(
			decode(":tmi.twitch.tv RECONNECT"),
			Some(IrcEvent::Reconnect)
		);
		for text in ["Login authentication failed", "Improperly formatted auth"] {
			let line = format!(":tmi.twitch.tv NOTICE * :{text}");
			assert_eq!(decode(&line), Some(IrcEvent::LoginRefused), "{text}");
		}
		let end_of_names = ":justinfan1.tmi.twitch.tv 366 justinfan1 #channel :End of /NAMES list";
		assert_eq!(decode(end_of_names), Some(IrcEvent::Joined));
	}
}
