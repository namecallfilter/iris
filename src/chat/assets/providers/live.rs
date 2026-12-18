use std::time::Duration;

use reqwest::Url;
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep};

use super::super::super::backoff::Backoff;
use super::super::super::socket::{Dial, Endpoint, Socket};
use super::source::Source;
use super::step::{Closing, Step};
use super::{bttv, ffz, seven_tv};

/// How long a connection has to last for the next one to be made as soon as after a first loss.
const STEADY: Duration = Duration::from_mins(1);

/// A server that tells of changes to the emotes of a chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveServer {
	/// 7TV's, which tells of the objects that it subscribes to.
	SevenTv(Vec<seven_tv::Subscription>),
	Bttv {
		channel_id: String,
	},
	Ffz {
		channel_id: String,
	},
}

impl LiveServer {
	fn url(&self) -> Url {
		let url = match self {
			Self::SevenTv(_) => "wss://events.7tv.io/v3".to_owned(),
			Self::Bttv { .. } => "wss://sockets.betterttv.net/ws".to_owned(),
			Self::Ffz { channel_id } => {
				format!("wss://pubsub.workers.frankerfacez.com/ws?t=global&t=twitch/{channel_id}")
			}
		};
		Url::parse(&url).expect("the address of a server is valid")
	}

	/// What the client says as soon as it is connected.
	fn greeting(&self) -> Option<String> {
		match self {
			Self::Bttv { channel_id } => Some(bttv::join(channel_id)),
			Self::SevenTv(_) | Self::Ffz { .. } => None,
		}
	}

	fn received(&self, text: &str) -> Step {
		match self {
			Self::SevenTv(subscriptions) => seven_tv::received(text, subscriptions),
			Self::Bttv { channel_id } => bttv::received(text, channel_id),
			Self::Ffz { channel_id } => ffz::received(text, channel_id),
		}
	}

	/// The sources that it tells of, whose changes are missed while the client is not connected.
	fn sources(&self) -> Vec<Source> {
		match self {
			Self::SevenTv(subscriptions) => seven_tv::sources(subscriptions),
			Self::Bttv { .. } => vec![Source::BttvChannel],
			Self::Ffz { .. } => vec![Source::FfzGlobal, Source::FfzChannel],
		}
	}
}

/// Follows `server` through `dial` for as long as it wants, connecting again whenever it is lost,
/// and sends the sources that changed to `changed`. Those that the server told of while it was
/// lost are sent once it is back.
pub async fn follow(dial: Dial, server: LiveServer, changed: mpsc::UnboundedSender<Source>) {
	let mut backoff = Backoff::default();
	let mut was_connected = false;
	loop {
		let mut closing = Closing::Soon;
		if let Ok(mut socket) = Socket::open(&dial, Endpoint::Emotes(server.url())).await {
			let greeted = match server.greeting() {
				Some(greeting) => socket.send(greeting).await.is_ok(),
				None => true,
			};
			if greeted {
				if was_connected {
					for source in server.sources() {
						let _ = changed.send(source);
					}
				}
				was_connected = true;
				let connected_at = Instant::now();
				closing = listen(&mut socket, &server, &changed).await;
				if connected_at.elapsed() >= STEADY {
					backoff.reset();
				}
			}
		}
		let delay = match closing {
			Closing::Soon => backoff.next_delay(),
			Closing::After(delay) => delay,
			Closing::ForGood => return,
		};
		sleep(delay).await;
	}
}

/// Takes in what the server says until the connection ends, and returns how it did.
async fn listen(
	socket: &mut Socket, server: &LiveServer, changed: &mpsc::UnboundedSender<Source>,
) -> Closing {
	while let Ok(text) = socket.next().await {
		match server.received(&text) {
			Step::Send(messages) => {
				for message in messages {
					if socket.send(message).await.is_err() {
						return Closing::Soon;
					}
				}
			}
			Step::Reload(sources) => {
				for source in sources {
					let _ = changed.send(source);
				}
			}
			Step::Close(closing) => return closing,
			Step::Ignore => {}
		}
	}
	Closing::Soon
}

#[cfg(test)]
mod tests {
	use super::super::super::super::mock_twitch::MockTwitch;
	use super::*;

	#[tokio::test(start_paused = true)]
	async fn a_connection_that_is_lost_at_once_waits_longer_each_time() {
		let (mut twitch, dial) = MockTwitch::new();
		let (changed, _to_reload) = mpsc::unbounded_channel();
		let server = LiveServer::Ffz {
			channel_id: "1".to_owned(),
		};
		let _following = tokio::spawn(follow(dial, server, changed));
		let mut accepted_at = Vec::new();
		for _ in 0..4 {
			drop(twitch.accept_emotes().await);
			accepted_at.push(Instant::now());
		}
		let gaps: Vec<u64> = accepted_at
			.windows(2)
			.map(|pair| (pair[1] - pair[0]).as_secs())
			.collect();
		assert_eq!(gaps, [1, 2, 4]);
	}
}
