//! Twitch's servers, within the process of a test.

use std::io;
use std::sync::Arc;

use futures_util::{FutureExt, SinkExt, StreamExt};
use jiff::Timestamp;
use reqwest::Url;
use serde_json::{Value, json};
use tokio::io::{DuplexStream, duplex};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{WebSocketStream, accept_async};

use super::message::{ChatMessage, MessageBody, MessageKind};
use super::socket::{ByteStream, Dial, Endpoint};

/// A message that was sent at `second`.
pub fn message(id: &str, second: i64) -> ChatMessage {
	let sent_at = Timestamp::from_second(second).unwrap();
	ChatMessage {
		body: MessageBody::new(format!("text of {id}"), Vec::new()),
		..ChatMessage::new(id.to_owned(), sent_at, MessageKind::Text)
	}
}

/// Takes the connections that were dialed and not accepted yet.
pub struct MockTwitch {
	irc: mpsc::UnboundedReceiver<DuplexStream>,
	hermes: mpsc::UnboundedReceiver<DuplexStream>,
	/// With the address that the client asked for.
	emotes: mpsc::UnboundedReceiver<(Url, DuplexStream)>,
}

impl MockTwitch {
	pub fn new() -> (Self, Dial) {
		let (irc_sender, irc) = mpsc::unbounded_channel();
		let (hermes_sender, hermes) = mpsc::unbounded_channel();
		let (emotes_sender, emotes) = mpsc::unbounded_channel();
		let dial: Dial = Arc::new(move |endpoint| {
			let (client, server) = duplex(64 * 1024);
			let sent = match endpoint {
				Endpoint::Irc => irc_sender.send(server).is_ok(),
				Endpoint::Hermes => hermes_sender.send(server).is_ok(),
				Endpoint::Emotes(url) => emotes_sender.send((url.clone(), server)).is_ok(),
			};
			let dialed = if sent {
				Ok(Box::new(client) as Box<dyn ByteStream>)
			} else {
				Err(io::ErrorKind::ConnectionRefused.into())
			};
			async { dialed }.boxed()
		});
		(
			Self {
				irc,
				hermes,
				emotes,
			},
			dial,
		)
	}

	pub async fn accept_irc(&mut self) -> MockSocket {
		accept(&mut self.irc).await
	}

	/// Accepts a connection to `#channel` up to the point where it is joined.
	pub async fn join(&mut self) -> MockSocket {
		let mut irc = self.accept_irc().await;
		while irc.receive().await.unwrap() != "JOIN #channel\r\n" {}
		irc.send("@room-id=1;slow=0 :tmi.twitch.tv ROOMSTATE #channel\r\n")
			.await;
		irc
	}

	/// Fails a connection to the chat server before it is open.
	pub async fn refuse_irc(&mut self) {
		drop(self.irc.recv().await.unwrap());
	}

	pub async fn accept_hermes(&mut self) -> MockSocket {
		accept(&mut self.hermes).await
	}

	/// Accepts the next connection to a server of emotes, and returns the address that it asked
	/// for with it.
	pub async fn accept_emotes(&mut self) -> (Url, MockSocket) {
		loop {
			let (url, stream) = self.emotes.recv().await.unwrap();
			if let Ok(socket) = accept_async(stream).await {
				return (url, MockSocket(socket));
			}
		}
	}
}

/// Accepts the first connection that the client hasn't given up.
async fn accept(dialed: &mut mpsc::UnboundedReceiver<DuplexStream>) -> MockSocket {
	loop {
		if let Ok(socket) = accept_async(dialed.recv().await.unwrap()).await {
			return MockSocket(socket);
		}
	}
}

pub struct MockSocket(WebSocketStream<DuplexStream>);

impl MockSocket {
	/// Waits for the next text, or returns `None` if the client is gone.
	pub async fn receive(&mut self) -> Option<String> {
		match self.0.next().await {
			Some(Ok(Message::Text(text))) => Some(text.to_string()),
			Some(Ok(other)) => panic!("the client only sends texts, not {other:?}"),
			Some(Err(_)) | None => None,
		}
	}

	pub async fn send(&mut self, text: &str) {
		self.0.send(Message::text(text)).await.unwrap();
	}

	pub async fn receive_json(&mut self) -> Value {
		serde_json::from_str(&self.receive().await.unwrap()).unwrap()
	}

	async fn send_json(&mut self, value: Value) {
		self.send(&value.to_string()).await;
	}

	/// Welcomes a Hermes client and confirms its requests, and returns its two subscriptions.
	pub async fn subscribe(&mut self) -> [MockSubscription; 2] {
		self.welcome().await;
		self.subscribe_topics().await
	}

	/// Confirms the requests of a Hermes client that was welcomed.
	pub async fn subscribe_topics(&mut self) -> [MockSubscription; 2] {
		let mut request = self.receive_json().await;
		if request["type"] == "authenticate" {
			self.answer(&request, "authenticateResponse", "ok").await;
			request = self.receive_json().await;
		}
		let requests = [request, self.receive_json().await];
		for request in &requests {
			self.answer(request, "subscribeResponse", "ok").await;
		}
		requests.map(|request| MockSubscription {
			topic: request["subscribe"]["pubsub"]["topic"]
				.as_str()
				.unwrap()
				.to_owned(),
			id: request["subscribe"]["id"].as_str().unwrap().to_owned(),
		})
	}

	pub async fn welcome(&mut self) {
		let welcome = json!({"type": "welcome", "welcome": {"keepaliveSec": 10}});
		self.send_json(welcome).await;
	}

	pub async fn answer(&mut self, request: &Value, kind: &str, result: &str) {
		let answer = json!({"type": kind, "parentId": request["id"], kind: {"result": result}});
		self.send_json(answer).await;
	}

	pub async fn notify(&mut self, subscription: &MockSubscription, id: &str, payload: &Value) {
		let notification = json!({
			"type": "pubsub",
			"subscription": {"id": subscription.id},
			"pubsub": payload.to_string(),
		});
		let event = json!({"type": "notification", "id": id, "notification": notification});
		self.send_json(event).await;
	}
}

pub struct MockSubscription {
	pub topic: String,
	id: String,
}
