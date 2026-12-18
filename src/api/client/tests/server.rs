use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;
use std::{str, thread};

use base64::prelude::{BASE64_STANDARD, Engine as _};
use reqwest::Url;
use serde_json::{Value, json};

/// An HTTP server on this machine that stands in for Twitch. It serves one request at a time.
pub struct Server {
	/// Where its GraphQL API is.
	pub endpoint: String,
	/// The start of every address that it serves, such as `http://127.0.0.1:8000`.
	pub origin: String,
	events: Receiver<Event>,
}

enum Event {
	Received(Request),
	/// The client closed the connection of a request that was not answered.
	Aborted,
}

#[derive(Debug, Clone)]
pub struct Request {
	/// The path of the address that was asked for, such as `/gql`.
	pub path: String,
	headers: HashMap<String, String>,
	/// The events of a report, or else the body itself, which is null if there is none.
	pub body: Value,
}

impl Request {
	pub fn header(&self, name: &str) -> Option<&str> {
		self.headers.get(name).map(String::as_str)
	}
}

pub enum Reply {
	Body(String),
	Status(u16),
	/// Asks the client to send the same request to this URL.
	Redirect(String),
	/// Leaves the request without an answer until the client closes the connection.
	Never,
}

impl Reply {
	pub fn data(data: &Value) -> Self {
		Self::Body(json!({"data": data}).to_string())
	}

	/// What Twitch says of the channel `login`, which streams `game`.
	pub fn live_channel(login: &str, game: &Value) -> Self {
		let mut channel = json!({
			"id": "20",
			"login": login,
			"displayName": login,
			"isPartner": true,
			"profileImageURL": null,
		});
		channel["stream"] = json!({
			"id": "40",
			"createdAt": null,
			"viewersCount": 5,
			"previewImageURL": null,
			"freeformTags": null,
			"game": game,
			"broadcaster": channel,
		});
		Self::data(&json!({"users": [channel]}))
	}

	pub fn error(message: &str) -> Self {
		Self::Body(json!({"data": null, "errors": [{"message": message}]}).to_string())
	}
}

impl Server {
	/// Starts a server that answers each request with what `reply` returns for it.
	pub fn start(mut reply: impl FnMut(&Request) -> Reply + Send + 'static) -> Self {
		let listener = TcpListener::bind("127.0.0.1:0").unwrap();
		let origin = format!("http://{}", listener.local_addr().unwrap());
		let (events, received) = mpsc::channel();
		thread::spawn(move || {
			for stream in listener.incoming() {
				let mut stream = stream.unwrap();
				let Some(request) = read_request(&stream) else {
					continue;
				};
				if events.send(Event::Received(request.clone())).is_err() {
					return;
				}
				let (status, body) = match reply(&request) {
					Reply::Body(body) => ("200 ".to_owned(), body),
					Reply::Status(status) => (format!("{status} "), String::new()),
					Reply::Redirect(url) => (format!("307 \r\nlocation: {url}"), String::new()),
					Reply::Never => {
						// The read ends once the client closes the connection, with or without
						// an error.
						let _ = stream.read(&mut [0]);
						let _ = events.send(Event::Aborted);
						continue;
					}
				};
				let length = body.len();
				// The client may have closed the connection already, as it does with a request that
				// it aborts.
				let _ = write!(
					stream,
					"HTTP/1.1 {status}\r\nconnection: close\r\ncontent-length: {length}\r\n\r\n{body}"
				);
			}
		});
		Self {
			endpoint: format!("{origin}/gql"),
			origin,
			events: received,
		}
	}

	/// Starts a server that gives `replies` in order.
	pub fn script(replies: impl IntoIterator<Item = Reply, IntoIter: Send + 'static>) -> Self {
		let mut replies = replies.into_iter();
		Self::start(move |request| {
			replies
				.next()
				.unwrap_or_else(|| panic!("the test expects no request like {request:?}"))
		})
	}

	/// Waits for the next request.
	pub fn received(&self) -> Request {
		match self.events.recv_timeout(Duration::from_secs(10)) {
			Ok(Event::Received(request)) => request,
			Ok(Event::Aborted) => panic!("the client aborted a request instead of sending one"),
			Err(error) => panic!("the client sent no request: {error}"),
		}
	}

	/// Waits until the client aborts the request that it sent last.
	pub fn aborted(&self) {
		match self.events.recv_timeout(Duration::from_secs(10)) {
			Ok(Event::Aborted) => {}
			Ok(Event::Received(request)) => panic!("the client sent {request:?} instead"),
			Err(error) => panic!("the client did not abort its request: {error}"),
		}
	}

	/// Returns how many requests arrived that the test has not looked at.
	pub fn unseen(&self) -> usize {
		self.events.try_iter().count()
	}
}

/// The request that the client sent on `stream`, or `None` if it closed the connection first, as it
/// does with a request that it aborts before it is sent.
fn read_request(stream: &TcpStream) -> Option<Request> {
	let mut reader = BufReader::new(stream);
	let mut headers = HashMap::new();
	let mut line = String::new();
	if reader.read_line(&mut line).unwrap() == 0 {
		return None;
	}
	let path = line.split(' ').nth(1).unwrap().to_owned();
	loop {
		line.clear();
		reader.read_line(&mut line).unwrap();
		let Some((name, value)) = line.trim_end().split_once(": ") else {
			break;
		};
		headers.insert(name.to_ascii_lowercase(), value.to_owned());
	}
	let length = headers
		.get("content-length")
		.map_or(0, |length| length.parse().unwrap());
	let mut body = vec![0; length];
	reader.read_exact(&mut body).unwrap();
	let is_report = headers
		.get("content-type")
		.is_some_and(|kind| kind == "application/x-www-form-urlencoded");
	let body = if body.is_empty() {
		Value::Null
	} else if is_report {
		events(str::from_utf8(&body).unwrap())
	} else {
		serde_json::from_slice(&body).unwrap()
	};
	Some(Request {
		path,
		headers,
		body,
	})
}

/// Reads a form as Twitch does, which takes its events as JSON in base64.
fn events(form: &str) -> Value {
	let form = Url::parse(&format!("form:?{form}")).unwrap();
	let fields: HashMap<_, _> = form.query_pairs().collect();
	let events = BASE64_STANDARD.decode(&*fields["data"]).unwrap();
	serde_json::from_slice(&events).unwrap()
}
