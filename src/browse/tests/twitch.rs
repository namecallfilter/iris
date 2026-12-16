use std::collections::HashMap;
use std::io::ErrorKind::{TimedOut, WouldBlock};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

/// A server on this machine that stands in for Twitch. It takes any number of requests at once,
/// and leaves it to the test when each is answered.
pub(super) struct Twitch {
	pub endpoint: String,
	requests: Receiver<Request>,
}

/// A request that waits for its answer.
pub(super) struct Request {
	pub operation: String,
	pub variables: Value,
	connection: TcpStream,
}

impl Twitch {
	pub fn start() -> Self {
		let listener = TcpListener::bind("127.0.0.1:0").unwrap();
		let endpoint = format!("http://{}/gql", listener.local_addr().unwrap());
		let (received, requests) = mpsc::channel();
		thread::spawn(move || {
			for connection in listener.incoming() {
				let received = received.clone();
				let connection = connection.unwrap();
				thread::spawn(move || {
					// The client can abort a request before all of it is here, and the test can be
					// over.
					if let Some(request) = Request::read(connection) {
						let _ = received.send(request);
					}
				});
			}
		});
		Self { endpoint, requests }
	}

	/// The requests that came in since the last call.
	pub fn take_requests(&self) -> impl Iterator<Item = Request> {
		self.requests.try_iter()
	}
}

impl Request {
	fn read(connection: TcpStream) -> Option<Self> {
		let mut reader = BufReader::new(&connection);
		let mut headers = HashMap::new();
		let mut line = String::new();
		reader.read_line(&mut line).ok()?;
		loop {
			line.clear();
			reader.read_line(&mut line).ok()?;
			let Some((name, value)) = line.trim_end().split_once(": ") else {
				break;
			};
			headers.insert(name.to_ascii_lowercase(), value.to_owned());
		}
		let mut body = vec![0; headers.get("content-length")?.parse().ok()?];
		reader.read_exact(&mut body).ok()?;
		let mut body: Value = serde_json::from_slice(&body).unwrap();
		Some(Self {
			operation: body["operationName"].as_str().unwrap().to_owned(),
			variables: body["variables"].take(),
			connection,
		})
	}

	pub fn answer(self, data: &Value) {
		self.send("200 OK", &json!({"data": data}).to_string());
	}

	pub fn fail(self) {
		self.send("503 Service Unavailable", "");
	}

	fn send(mut self, status: &str, body: &str) {
		let length = body.len();
		let answer = format!(
			"HTTP/1.1 {status}\r\nconnection: close\r\ncontent-length: {length}\r\n\r\n{body}"
		);
		self.connection.write_all(answer.as_bytes()).unwrap();
	}

	/// Waits until the client closes the connection of this request, which it does to abort it.
	pub fn assert_aborted(self) {
		let aborted = self.is_closed_within(Duration::from_secs(10));
		assert!(aborted, "{} {} still runs", self.operation, self.variables);
	}

	pub fn assert_still_runs(self) {
		let aborted = self.is_closed_within(Duration::from_millis(50));
		assert!(!aborted, "{} {} is aborted", self.operation, self.variables);
	}

	fn is_closed_within(&self, patience: Duration) -> bool {
		self.connection.set_read_timeout(Some(patience)).unwrap();
		match (&self.connection).read(&mut [0]) {
			Ok(read) => read == 0,
			Err(error) => !matches!(error.kind(), WouldBlock | TimedOut),
		}
	}
}
