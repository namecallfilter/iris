//! Hermes, where Twitch's website subscribes to events about channels and users.

use std::collections::VecDeque;
use std::time::Duration;

use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::timeout;
use uuid::Uuid;

use super::super::account::AccessToken;
use super::super::socket::{ConnectionLost, Dial, Endpoint, Socket};

const SETUP_LIMIT: Duration = Duration::from_secs(20);
/// How much later than announced a sign of life can arrive.
const KEEPALIVE_SLACK: Duration = Duration::from_secs(3);

/// A connection that is subscribed to some topics.
pub struct Hermes {
	socket: Socket,
	silence_limit: Duration,
	/// The IDs of the subscriptions, in the order of their topics.
	subscriptions: Vec<String>,
	/// Events that arrived before all topics were confirmed.
	early: VecDeque<HermesEvent>,
}

pub struct HermesEvent {
	pub id: String,
	/// The index of the topic.
	pub topic: usize,
	/// JSON whose form depends on the topic.
	pub payload: String,
}

#[derive(Deserialize)]
#[serde(
	tag = "type",
	rename_all = "camelCase",
	rename_all_fields = "camelCase"
)]
enum Incoming {
	Welcome {
		welcome: Welcome,
	},
	AuthenticateResponse {
		parent_id: String,
		authenticate_response: Answer,
	},
	SubscribeResponse {
		parent_id: String,
		subscribe_response: Answer,
	},
	Notification {
		#[serde(default)]
		id: String,
		notification: Notification,
	},
	Reconnect,
	SubscriptionRevocation,
	#[serde(other)]
	Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Welcome {
	keepalive_sec: u64,
}

#[derive(Deserialize)]
struct Answer {
	result: String,
}

#[derive(Deserialize)]
struct Notification {
	subscription: Subscription,
	pubsub: Option<String>,
}

#[derive(Deserialize)]
struct Subscription {
	id: String,
}

impl Hermes {
	/// Connects and subscribes to all `topics`, of which some need the `token` of a user.
	pub async fn subscribe(
		dial: &Dial, token: Option<&AccessToken>, topics: &[String],
	) -> Result<Self, ConnectionLost> {
		let connecting = async {
			let mut hermes = Self {
				socket: Socket::open(dial, Endpoint::Hermes).await?,
				silence_limit: SETUP_LIMIT,
				subscriptions: topics.iter().map(|_| new_id()).collect(),
				early: VecDeque::new(),
			};
			hermes.set_up(token, topics).await?;
			Ok(hermes)
		};
		timeout(SETUP_LIMIT, connecting)
			.await
			.map_err(|_| ConnectionLost)?
	}

	async fn set_up(
		&mut self, token: Option<&AccessToken>, topics: &[String],
	) -> Result<(), ConnectionLost> {
		loop {
			if let Incoming::Welcome { welcome } = self.read().await? {
				self.silence_limit = Duration::from_secs(welcome.keepalive_sec) + KEEPALIVE_SLACK;
				break;
			}
		}
		if let Some(token) = token {
			let body = json!({"token": token.expose()});
			let request = self.request("authenticate", body).await?;
			self.wait_for_answers(vec![request]).await?;
		}
		let mut requests = Vec::with_capacity(topics.len());
		for (index, topic) in topics.iter().enumerate() {
			let id = &self.subscriptions[index];
			let body = json!({"id": id, "type": "pubsub", "pubsub": {"topic": topic}});
			requests.push(self.request("subscribe", body).await?);
		}
		self.wait_for_answers(requests).await
	}

	/// Waits for the next event. The connection is of no more use after an error.
	pub async fn next(&mut self) -> Result<HermesEvent, ConnectionLost> {
		if let Some(event) = self.early.pop_front() {
			return Ok(event);
		}
		loop {
			match self.read().await? {
				Incoming::Notification { id, notification } => {
					if let Some(event) = self.event(id, notification) {
						return Ok(event);
					}
				}
				Incoming::Reconnect | Incoming::SubscriptionRevocation => {
					return Err(ConnectionLost);
				}
				_ => {}
			}
		}
	}

	async fn request(&mut self, kind: &str, body: Value) -> Result<String, ConnectionLost> {
		let id = new_id();
		let timestamp = Timestamp::now().to_string();
		let request = json!({"id": id, "type": kind, "timestamp": timestamp, kind: body});
		self.socket.send(request.to_string()).await?;
		Ok(id)
	}

	async fn wait_for_answers(&mut self, mut requests: Vec<String>) -> Result<(), ConnectionLost> {
		while !requests.is_empty() {
			match self.read().await? {
				Incoming::AuthenticateResponse {
					parent_id,
					authenticate_response: answer,
				}
				| Incoming::SubscribeResponse {
					parent_id,
					subscribe_response: answer,
				} => {
					let Some(index) = requests.iter().position(|id| *id == parent_id) else {
						continue;
					};
					if answer.result != "ok" {
						return Err(ConnectionLost);
					}
					requests.swap_remove(index);
				}
				Incoming::Notification { id, notification } => {
					let event = self.event(id, notification);
					self.early.extend(event);
				}
				Incoming::Reconnect | Incoming::SubscriptionRevocation => {
					return Err(ConnectionLost);
				}
				Incoming::Welcome { .. } | Incoming::Other => {}
			}
		}
		Ok(())
	}

	async fn read(&mut self) -> Result<Incoming, ConnectionLost> {
		let text = timeout(self.silence_limit, self.socket.next()).await;
		let text = text.map_err(|_| ConnectionLost)??;
		serde_json::from_str(&text).map_err(|_| ConnectionLost)
	}

	fn event(&self, id: String, notification: Notification) -> Option<HermesEvent> {
		let subscription = notification.subscription.id;
		Some(HermesEvent {
			id,
			topic: self
				.subscriptions
				.iter()
				.position(|id| *id == subscription)?,
			payload: notification.pubsub?,
		})
	}
}

fn new_id() -> String {
	Uuid::new_v4().to_string()
}
