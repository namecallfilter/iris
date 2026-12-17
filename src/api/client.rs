use std::collections::HashSet;
use std::fmt::{self, Debug, Formatter};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use std::{future, io, mem, thread};

use parking_lot::Mutex;
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderValue, ORIGIN};
use reqwest::redirect::Policy;
use reqwest::{Client, RequestBuilder, Response};
use rustls::{ClientConfig, RootCertStore};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;
use tokio::runtime::{Builder, Handle};
use tokio::sync::oneshot;
use tokio_util::task::AbortOnDropHandle;
use uuid::Uuid;
use webpki_roots::TLS_SERVER_ROOTS;

use super::cache::{CacheKey, ResponseCache};
use super::session::{ActiveSession, CLIENT_ID_HEADER, DEVICE_ID_HEADER};
use super::watch_time::{self, Report};
use super::{
	ApiError, Auth, Cacheable, CurrentUser, GraphQlError, Operation, Paginated, Session, UserKeys,
	Users,
};

const ENDPOINT: &str = "https://gql.twitch.tv/gql";
/// The client ID that requests without credentials are sent with.
const ANONYMOUS_CLIENT_ID: &str = "ue6666qo983tsx6so1t0vnawi233wa";
const TIMEOUT: Duration = Duration::from_secs(20);
const CACHE_CAPACITY: usize = 128;

/// Sends [`Operation`]s to Twitch, with the credentials of the user once they sign in.
///
/// Its futures can be awaited on any executor. The requests and the parsing of the answers run on
/// a thread of the client. Dropping a future aborts its request.
///
/// Clones share the session, the connections and the cache.
#[derive(Clone)]
pub struct TwitchClient(Arc<Inner>);

struct Inner {
	http: Client,
	endpoint: String,
	watch_time_endpoint: String,
	/// Twitch ties recommendations and the cursors of its lists to the device.
	device_id: HeaderValue,
	state: Mutex<State>,
	network: Handle,
	/// Ends the network thread when it is dropped.
	_stop_network: oneshot::Sender<()>,
}

struct State {
	session: Option<Arc<ActiveSession>>,
	cache: ResponseCache,
}

impl TwitchClient {
	/// Creates a client without a session.
	///
	/// # Errors
	///
	/// Returns an error if the system cannot start the client's network thread.
	pub fn new() -> io::Result<Self> {
		Self::with_endpoints(ENDPOINT, watch_time::ENDPOINT)
	}

	/// Creates a client that sends its requests, credentials included, to `endpoint` instead of
	/// Twitch, such as a server of a test.
	///
	/// # Errors
	///
	/// Returns an error if the system cannot start the client's network thread.
	pub fn with_endpoint(endpoint: &str) -> io::Result<Self> {
		Self::with_endpoints(endpoint, endpoint)
	}

	fn with_endpoints(endpoint: &str, watch_time_endpoint: &str) -> io::Result<Self> {
		let runtime = Builder::new_current_thread().enable_all().build()?;
		let network = runtime.handle().clone();
		let (stop_network, stopped) = oneshot::channel::<()>();
		thread::Builder::new()
			.name("twitch-api".to_owned())
			.spawn(move || runtime.block_on(stopped))?;
		Ok(Self(Arc::new(Inner {
			http: http_client().map_err(io::Error::other)?,
			endpoint: endpoint.to_owned(),
			watch_time_endpoint: watch_time_endpoint.to_owned(),
			device_id: new_device_id(),
			state: Mutex::new(State {
				session: None,
				cache: ResponseCache::new(CACHE_CAPACITY),
			}),
			network,
			_stop_network: stop_network,
		})))
	}

	/// Starts to send requests with the credentials of `session`, and ends the previous session
	/// as [`Self::sign_out`] does.
	pub fn sign_in(&self, session: Session) {
		self.replace_session(Some(Arc::new(ActiveSession::new(session))));
	}

	/// Forgets the credentials and every cached output. Requests that were started with the
	/// credentials are aborted and fail with [`ApiError::SessionEnded`].
	pub fn sign_out(&self) {
		self.replace_session(None);
	}

	#[must_use]
	pub fn is_signed_in(&self) -> bool {
		self.0.state.lock().session.is_some()
	}

	/// Waits until Twitch refuses the credentials that the client is signed in with now, as it does
	/// once they have expired or were revoked. It waits forever if the client is signed out, or if
	/// the session ends for another reason.
	pub fn rejected(&self) -> impl Future<Output = ()> + use<> {
		let rejected =
			(self.0.state.lock().session.as_ref()).map(|session| session.rejected.clone());
		async move {
			match rejected {
				Some(rejected) => rejected.cancelled_owned().await,
				None => future::pending().await,
			}
		}
	}

	fn replace_session(&self, session: Option<Arc<ActiveSession>>) {
		let mut state = self.0.state.lock();
		let previous = mem::replace(&mut state.session, session);
		state.cache.clear();
		drop(state);
		if let Some(previous) = previous {
			previous.ended.cancel();
		}
	}

	/// Sends `operation` and returns its output.
	///
	/// # Errors
	///
	/// Returns an error if the request fails or its answer has no output.
	pub async fn send<O: Operation>(&self, operation: O) -> Result<O::Output, ApiError> {
		let session = self.session_for(&operation)?;
		self.send_as(session, operation).await
	}

	/// Sends `operation` with the credentials of `session`, whether or not the client is signed in,
	/// and returns its output.
	///
	/// # Errors
	///
	/// Returns an error if the request fails or its answer has no output.
	pub async fn send_with<O: Operation>(
		&self, session: Session, operation: O,
	) -> Result<O::Output, ApiError> {
		let session = Arc::new(ActiveSession::new(session));
		self.send_as(Some(session), operation).await
	}

	/// Returns the cached output of `operation`, or sends it if there is none that is fresh.
	///
	/// # Errors
	///
	/// Returns an error if the request fails or its answer has no output.
	pub async fn cached<O: Cacheable>(&self, operation: O) -> Result<Arc<O::Output>, ApiError> {
		let key = CacheKey::new(&operation);
		let hit = (self.0.state.lock().cache).get::<O>(&key, SystemTime::now());
		if let Some(output) = hit {
			return Ok(output);
		}
		self.refresh(operation).await
	}

	/// Sends `operation` even if its output is cached, and caches the new one.
	///
	/// # Errors
	///
	/// Returns an error if the request fails or its answer has no output. The cached output is
	/// kept then.
	pub async fn refresh<O: Cacheable>(&self, operation: O) -> Result<Arc<O::Output>, ApiError> {
		let key = CacheKey::new(&operation);
		let is_personal = operation.auth() != Auth::Anonymous;
		let session = self.session_for(&operation)?;
		let output = Arc::new(self.send_as(session.clone(), operation).await?);
		let mut state = self.0.state.lock();
		let session_changed = match (&state.session, &session) {
			(Some(current), Some(sent)) => !Arc::ptr_eq(current, sent),
			(None, None) => false,
			_ => true,
		};
		if !(is_personal && session_changed) {
			state
				.cache
				.insert::<O>(key, Arc::clone(&output), SystemTime::now());
		}
		Ok(output)
	}

	/// Sends `operation` for its page and every later one, and returns the items of all of them
	/// without repetitions.
	///
	/// # Errors
	///
	/// Returns an error if a request fails, or [`ApiError::StalledPagination`] if Twitch's
	/// cursors do not lead to the last page.
	pub async fn all_pages<O: Paginated>(
		&self, mut operation: O,
	) -> Result<Vec<O::Item>, ApiError> {
		let session = self.session_for(&operation)?;
		let inner = Arc::clone(&self.0);
		self.run(session.clone(), async move {
			let mut items = Vec::new();
			let mut keys = HashSet::new();
			let mut cursors = HashSet::new();
			loop {
				let page = inner.execute(session.as_deref(), &operation).await?;
				for item in page.items {
					if keys.insert(O::key(&item).to_owned()) {
						items.push(item);
					}
				}
				if !page.has_next_page {
					return Ok(items);
				}
				let cursor = page
					.next_cursor
					.filter(|cursor| cursors.insert(cursor.clone()))
					.ok_or(ApiError::StalledPagination(O::NAME))?;
				operation.set_cursor(cursor);
			}
		})
		.await
	}

	/// Reports that the user watched another minute of the live stream of the channel with this
	/// login, which Twitch counts for watch streaks and Channel Points.
	///
	/// # Errors
	///
	/// Returns an error if the user is signed out, the channel is offline or a request fails. Twitch
	/// may have counted the minute even so, so it must not be reported again.
	pub async fn report_minute_watched(&self, login: &str) -> Result<(), ApiError> {
		let session = self.session_for(&CurrentUser)?;
		let channel = Users(UserKeys::Logins(vec![login.to_owned()]));
		let inner = Arc::clone(&self.0);
		self.run(session.clone(), async move {
			let viewer = inner.execute(session.as_deref(), &CurrentUser).await?;
			let channels = inner.execute(None, &channel).await?;
			let report = channels
				.first()
				.and_then(|channel| Report::new(&viewer, channel))
				.ok_or(ApiError::NotFound(watch_time::EVENT))?;
			let request = (inner.http)
				.post(&inner.watch_time_endpoint)
				.header(ORIGIN, "https://www.twitch.tv")
				.form(&report);
			send(request).await?;
			Ok(())
		})
		.await
	}

	/// Returns the session to send `operation` with.
	fn session_for<O: Operation>(
		&self, operation: &O,
	) -> Result<Option<Arc<ActiveSession>>, ApiError> {
		let auth = operation.auth();
		if auth == Auth::Anonymous {
			return Ok(None);
		}
		let session = self.0.state.lock().session.clone();
		if auth == Auth::Required && session.is_none() {
			return Err(ApiError::SignedOut(O::NAME));
		}
		Ok(session)
	}

	async fn send_as<O: Operation>(
		&self, session: Option<Arc<ActiveSession>>, operation: O,
	) -> Result<O::Output, ApiError> {
		let inner = Arc::clone(&self.0);
		self.run(session.clone(), async move {
			inner.execute(session.as_deref(), &operation).await
		})
		.await
	}

	/// Runs `work` on the network thread, until it ends, `session` ends or the future is dropped.
	async fn run<T: Send + 'static>(
		&self, session: Option<Arc<ActiveSession>>,
		work: impl Future<Output = Result<T, ApiError>> + Send + 'static,
	) -> Result<T, ApiError> {
		let task = AbortOnDropHandle::new(self.0.network.spawn(work));
		let result = match session {
			None => task.await,
			Some(session) => {
				let result = session.ended.run_until_cancelled(task).await;
				// The work may have ended just before the session did.
				let result = result.filter(|_| !session.ended.is_cancelled());
				result.ok_or(ApiError::SessionEnded)?
			}
		};
		result.expect("the network thread outlives the client, and no work panics on it")
	}
}

impl Debug for TwitchClient {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("TwitchClient").finish_non_exhaustive()
	}
}

impl Inner {
	/// Sends `operation` with the credentials of `session`, or without any if there is none.
	async fn execute<O: Operation>(
		&self, session: Option<&ActiveSession>, operation: &O,
	) -> Result<O::Output, ApiError> {
		let request = Request {
			operation_name: O::NAME,
			query: O::DOCUMENT,
			variables: operation.variables(),
		};
		let request =
			serde_json::to_string(&request).expect("strings and JSON values can be serialized");
		if let Some(session) = session {
			let output = self.execute_signed(session, operation, &request).await;
			if output.is_ok() || operation.auth() != Auth::Preferred {
				return output;
			}
		}
		let answer = self.post(self.headers(), request).await?;
		parse::<O>(&answer)?.output(operation)
	}

	async fn execute_signed<O: Operation>(
		&self, session: &ActiveSession, operation: &O, request: &str,
	) -> Result<O::Output, ApiError> {
		let mut headers = self.headers();
		let renewals = session.sign(&mut headers);
		let answer = self.post_signed(session, headers, request).await?;
		let answer = parse::<O>(&answer)?;
		if !(answer.failed_integrity_check() && session.renew_integrity(renewals).await) {
			return answer.output(operation);
		}
		let mut headers = self.headers();
		session.sign(&mut headers);
		let answer = self.post_signed(session, headers, request).await?;
		parse::<O>(&answer)?.output(operation)
	}

	async fn post_signed(
		&self, session: &ActiveSession, headers: HeaderMap, request: &str,
	) -> Result<String, ApiError> {
		let answer = self.post(headers, request.to_owned()).await;
		if let Err(ApiError::Status(401)) = answer {
			session.rejected.cancel();
		}
		answer
	}

	fn headers(&self) -> HeaderMap {
		HeaderMap::from_iter([
			(CONTENT_TYPE, HeaderValue::from_static("application/json")),
			(
				CLIENT_ID_HEADER,
				HeaderValue::from_static(ANONYMOUS_CLIENT_ID),
			),
			(DEVICE_ID_HEADER, self.device_id.clone()),
		])
	}

	async fn post(&self, headers: HeaderMap, request: String) -> Result<String, ApiError> {
		let request = self
			.http
			.post(&self.endpoint)
			.headers(headers)
			.body(request);
		let response = send(request).await?;
		response.text().await.map_err(ApiError::Transport)
	}
}

async fn send(request: RequestBuilder) -> Result<Response, ApiError> {
	let response = request.send().await.map_err(ApiError::Transport)?;
	let status = response.status();
	if !status.is_success() {
		return Err(ApiError::Status(status.as_u16()));
	}
	Ok(response)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Request {
	operation_name: &'static str,
	query: &'static str,
	variables: Value,
}

#[derive(Deserialize)]
struct Answer<'a> {
	#[serde(borrow)]
	data: Option<&'a RawValue>,
	errors: Option<Vec<GraphQlError>>,
}

fn parse<O: Operation>(answer: &str) -> Result<Answer<'_>, ApiError> {
	serde_json::from_str(answer).map_err(|error| ApiError::malformed(O::NAME, &error))
}

impl Answer<'_> {
	fn failed_integrity_check(&self) -> bool {
		self.errors.iter().flatten().any(|error| {
			let message = error.message.to_ascii_lowercase();
			message.contains("failed integrity check")
		})
	}

	fn output<O: Operation>(self, operation: &O) -> Result<O::Output, ApiError> {
		let data = self
			.data
			.map(|data| serde_json::from_str::<O::Data>(data.get()));
		match self.errors.filter(|errors| !errors.is_empty()) {
			None => {
				let data = data.ok_or(ApiError::Incomplete(O::NAME))?;
				operation.output(data.map_err(|error| ApiError::malformed(O::NAME, &error))?)
			}
			Some(errors) => match data {
				Some(Ok(data)) => operation.partial_output(data, errors),
				_ => Err(ApiError::GraphQl {
					operation: O::NAME,
					errors,
				}),
			},
		}
	}
}

fn new_device_id() -> HeaderValue {
	HeaderValue::from_str(&Uuid::new_v4().simple().to_string())
		.expect("hexadecimal digits are allowed in a header")
}

fn http_client() -> reqwest::Result<Client> {
	let provider = Arc::new(rustls_graviola::default_provider());
	let mut tls = ClientConfig::builder_with_provider(provider)
		.with_safe_default_protocol_versions()
		.expect("the provider supports the default TLS versions")
		.with_root_certificates(RootCertStore::from_iter(TLS_SERVER_ROOTS.iter().cloned()))
		.with_no_client_auth();
	tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
	Client::builder()
		.tls_backend_preconfigured(tls)
		.timeout(TIMEOUT)
		// A redirect would carry the integrity headers to wherever it leads.
		.redirect(Policy::none())
		.build()
}

#[cfg(test)]
pub(super) mod tests;
