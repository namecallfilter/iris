//! Integrity grants, which Twitch issues to the scripts of its website alone: a page of the website
//! that the user does not see gets one, and the app takes it from the page's requests.

use std::collections::BTreeMap;
use std::fmt::{self, Debug, Formatter};
use std::sync::Arc;
use std::time::Duration;

use gpui::android::{Accessibility, AccessibleElement, HostItems};
use gpui::prelude::*;
use gpui::{App, AsyncApp, Div, Entity, EventEmitter, Task, WeakEntity, Window, div};
use gpui_android_webview::{PageEvent, UrlRule, WebPage, WebPageOptions};
use tokio::select;
use tokio::sync::{mpsc, oneshot};

use crate::api::{IntegrityGrant, IntegrityLoader, Secret};

/// A page that asks for recommendations, which Twitch gives only for a grant.
const PAGE: &str = "https://www.twitch.tv/directory/all";
const GRAPHQL: UrlRule<'static> = UrlRule::Endpoint("https://gql.twitch.tv/gql");
const TIMEOUT: Duration = Duration::from_secs(20);
/// Has the page ask for more and more streams, as it may show the first ones without a grant.
const SCROLL: &str = "setInterval(() => scrollTo(0, document.documentElement.scrollHeight), 1000)";

type Request = oneshot::Sender<Option<IntegrityGrant>>;

/// Renews the integrity grant of a session for as long as it is kept.
#[derive(Debug)]
pub(super) struct Integrity {
	pub page: Entity<IntegrityPage>,
	_serving: Task<()>,
}

/// The page of Twitch's website that gets a grant, while one is renewed. It needs room in the
/// window to lay itself out, and is to be shown [behind](Self::behind) something else.
pub struct IntegrityPage {
	page: Option<WebPage>,
	/// The last grant that Twitch issued to the page.
	pub(super) grant: Option<IntegrityGrant>,
}

/// Twitch issued another grant to an [`IntegrityPage`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntegrityGranted;

impl EventEmitter<IntegrityGranted> for IntegrityPage {}

impl Debug for IntegrityPage {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("IntegrityPage")
			.field("is_open", &self.page.is_some())
			.finish_non_exhaustive()
	}
}

impl Integrity {
	/// Returns the loader for the session of Twitch's website whose token is `token`, and what
	/// serves it.
	pub fn serve(token: &Secret, cx: &mut App) -> (IntegrityLoader, Self) {
		let (ask, mut requests) = mpsc::unbounded_channel::<Request>();
		let load: IntegrityLoader = Arc::new(move || {
			let (request, grant) = oneshot::channel();
			// Once nobody serves it, the request is dropped and the grant with it.
			let _ = ask.send(request);
			Box::pin(async move { grant.await.ok().flatten() })
		});
		let page = cx.new(|_| IntegrityPage {
			page: None,
			grant: None,
		});
		let authorization = format!("OAuth {}", token.expose());
		let served = page.downgrade();
		let serving = cx.spawn(async move |cx| {
			while let Some(mut request) = requests.recv().await {
				let timeout = cx.background_executor().timer(TIMEOUT);
				let grant = select! {
					grant = renew(&served, &authorization, cx) => grant,
					() = timeout => None,
					() = request.closed() => None,
				};
				let closed = served.update(cx, |this, cx| this.close(grant.clone(), cx));
				if closed.is_err() {
					return;
				}
				// The session that asked may have ended.
				let _ = request.send(grant);
			}
		});
		(load, Self {
			page,
			_serving: serving,
		})
	}
}

/// Opens the page and waits until Twitch has issued a grant to it for the user that it sends
/// `authorization` for. The page is closed once the future is done or dropped.
async fn renew(
	this: &WeakEntity<IntegrityPage>, authorization: &str, cx: &mut AsyncApp,
) -> Option<IntegrityGrant> {
	let (page, mut events) = this.update(cx, IntegrityPage::open).ok()?;
	while let Some(event) = events.next().await {
		match event.ok()? {
			PageEvent::Requested {
				method, headers, ..
			} if method == "POST" => {
				// The page sends some requests before it knows that a user is logged in.
				let Some(sender) = header(&headers, "authorization") else {
					continue;
				};
				if sender.trim() != authorization {
					log::warn!("another user is logged in on Twitch's website than in the app");
					return None;
				}
				if let Some(grant) = grant(&headers) {
					return Some(grant);
				}
			}
			PageEvent::Finished { .. } => {
				// If the script does not run, the page may still ask for a grant on its own.
				let _ = cx.update(|cx| page.evaluate_javascript(cx, SCROLL)).await;
			}
			PageEvent::Failed { .. } | PageEvent::RendererGone { .. } => return None,
			_ => {}
		}
	}
	None
}

fn header<'a>(headers: &'a BTreeMap<String, String>, name: &str) -> Option<&'a str> {
	let mut headers = headers.iter();
	headers.find_map(|(key, value)| key.eq_ignore_ascii_case(name).then_some(&**value))
}

fn grant(headers: &BTreeMap<String, String>) -> Option<IntegrityGrant> {
	// Some clients of the website send the device's ID under another name.
	let device_id = header(headers, "device-id").map(|id| ("x-device-id", id));
	let headers = headers.iter().map(|(name, value)| (&**name, &**value));
	IntegrityGrant::from_web_headers(device_id.into_iter().chain(headers))
}

impl IntegrityPage {
	fn open(&mut self, cx: &mut Context<Self>) -> (WebPage, HostItems<PageEvent>) {
		let (page, events) = WebPage::open(cx, &WebPageOptions {
			url: PAGE,
			dom_storage: true,
			observe_requests: &[GRAPHQL],
			..WebPageOptions::default()
		});
		self.page = Some(page);
		cx.notify();
		(page, events)
	}

	fn close(&mut self, grant: Option<IntegrityGrant>, cx: &mut Context<Self>) {
		self.page = None;
		if grant.is_some() {
			self.grant = grant;
			cx.emit(IntegrityGranted);
		}
		cx.notify();
	}

	/// Shows `content` and behind it `page`, if there is one, which neither the user's touches nor
	/// accessibility services reach. `content` is to cover all of it.
	pub fn behind(page: Option<Entity<Self>>, content: impl IntoElement) -> Div {
		div()
			.relative()
			.size_full()
			.children(page)
			.child(div().size_full().occlude().child(content))
	}
}

impl Render for IntegrityPage {
	fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
		div()
			.absolute()
			.inset_0()
			.accessibility(Accessibility::hidden)
			.children(self.page.map(|page| page.view().size_full()))
	}
}
