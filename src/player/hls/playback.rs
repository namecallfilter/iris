//! Which of Twitch's playlists a player gets, and when an assignment with ads is replaced.
//!
//! Twitch decides on ads when it assigns a viewer to a media playlist. So only the master playlist
//! and the first load of each media playlist go through the ad proxies. The many reloads of a live
//! playlist are direct. If ads are stitched into a playlist anyway, the stream is assigned anew over
//! the other route.

use std::mem;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use jiff::Timestamp;
use reqwest::Url;
use thiserror::Error;
use tokio::sync::{Mutex as AsyncMutex, watch};
use tokio::time::timeout;

use super::ad_cue::AdCue;
use super::codecs::SupportedCodecs;
use super::fetch::{FetchError, Manifest, ManifestFetcher, Route};
use super::master::{MasterPlaylist, Quality, QualitySelection};
use super::media::MediaPlaylist;
use super::playlist::PlaylistError;
use super::server_time::find_server_time_ms;
use super::video_part::VideoPart;

/// How long replacing an assignment may hold up the playlist with the ads.
const REPLACEMENT_TIMEOUT: Duration = Duration::from_secs(5);
/// How many playlists without ads end a series of ads.
const CLEAN_PLAYLISTS_AFTER_ADS: u32 = 15;
/// How long an ad stays known after its end, which playback can be behind.
const ENDED_AD_RETENTION_MS: i64 = 30 * 60 * 1000;
/// The parameters of low-latency HLS, with which a player asks for the next update of a playlist.
const UPDATE_PARAMETERS: [&str; 3] = ["_HLS_msn", "_HLS_part", "_HLS_skip"];

/// What the playlists told about the stream so far.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HlsStatus {
	/// The qualities that a viewer can choose from, best first.
	pub qualities: Vec<Quality>,
	/// How far Twitch's clock is ahead of the device's, in milliseconds.
	pub server_clock_offset_ms: Option<i64>,
	/// The ads that are stitched into the stream, for [`AdProgress::at`](super::AdProgress::at).
	pub ad_cues: Vec<AdCue>,
	/// The part of a video that the playlists list now, or `None` if they list the whole.
	pub video_part: Option<VideoPart>,
	/// When what Media3 starts a low-latency stream with now was recorded, in milliseconds since
	/// the Unix epoch.
	pub live_start_ms: Option<i64>,
}

#[derive(Debug, Error)]
pub(super) enum PlaybackError {
	#[error("the player asked for an unknown playlist")]
	UnknownPlaylist,
	#[error(transparent)]
	Fetch(#[from] FetchError),
	#[error(transparent)]
	Playlist(#[from] PlaylistError),
	#[error("Twitch gave no new access token")]
	NoAccessToken,
	#[error("the new assignment lacks the rendition that plays")]
	MissingRendition,
}

/// Gets the address of the master playlist with a new access token.
pub(super) type FreshMasterUrl = Box<dyn Fn() -> super::BoxFuture<Option<Url>> + Send + Sync>;

/// How the kinds of stream differ.
pub(super) enum StreamKind {
	Live {
		/// Whether the player also gets the segments that the server is still receiving.
		low_latency: bool,
		fresh_master_url: FreshMasterUrl,
	},
	Vod {
		/// Where the player starts.
		start: Duration,
	},
}

/// What a [`Playback`] plays, and how.
pub(super) struct Stream {
	pub kind: StreamKind,
	pub master_url: Url,
	pub codecs: SupportedCodecs,
}

/// The playlists of one stream, as one player loads them.
pub(super) struct Playback {
	stream: Stream,
	fetcher: ManifestFetcher,
	quality: watch::Receiver<QualitySelection>,
	status: watch::Sender<HlsStatus>,
	state: Mutex<State>,
	/// Held while an assignment is replaced, so that it is replaced once for all renditions.
	replacing: AsyncMutex<()>,
}

#[derive(Default)]
struct State {
	assignment: Option<MasterPlaylist>,
	/// The ID of the assignment's first rendition. The IDs of earlier assignments are below it.
	first_id: usize,
	renditions: Vec<Rendition>,
	ads: AdSeries,
	started: bool,
}

struct Rendition {
	url: Url,
	replacement: Option<Url>,
	was_loaded: bool,
}

/// A series of playlists with ads, which brief gaps don't end.
#[derive(Default)]
struct AdSeries {
	with_ads: u32,
	clean_left: u32,
}

impl AdSeries {
	/// Counts a playlist with ads, and returns how many the series has.
	fn add(&mut self) -> u32 {
		self.with_ads += 1;
		self.clean_left = CLEAN_PLAYLISTS_AFTER_ADS;
		self.with_ads
	}

	fn add_clean(&mut self) {
		if self.clean_left > 0 {
			self.clean_left -= 1;
		} else {
			self.with_ads = 0;
		}
	}
}

impl State {
	/// Returns the address that each rendition has in `fresh`, by its ID.
	fn counterparts(&self, fresh: &MasterPlaylist) -> Vec<(usize, Url)> {
		let pairs = self
			.assignment
			.iter()
			.flat_map(|assignment| assignment.counterparts(fresh));
		pairs
			.map(|(index, url)| (self.first_id + index, url))
			.collect()
	}

	fn rendition_mut(&mut self, id: usize) -> Option<&mut Rendition> {
		self.renditions.get_mut(id.checked_sub(self.first_id)?)
	}

	fn replace(&mut self, replacements: Vec<(usize, Url)>) {
		for (id, url) in replacements {
			if let Some(rendition) = self.rendition_mut(id) {
				rendition.replacement = Some(url);
			}
		}
	}
}

/// One load of a media playlist.
struct Request<'a> {
	id: usize,
	query: Option<&'a str>,
	url: Url,
	replacement: Option<Url>,
	is_first: bool,
	/// Whether a playlist that has ended is refused, since the stream was said to be live.
	must_be_live: bool,
}

impl Request<'_> {
	fn with_update_parameters(&self, playlist_url: &Url) -> Url {
		with_update_parameters(playlist_url, self.query)
	}
}

struct Loaded {
	route: Route,
	playlist: MediaPlaylist,
}

struct Replacement {
	loaded: Loaded,
	/// The new address of each rendition, by its ID.
	urls: Vec<(usize, Url)>,
}

impl Playback {
	pub(super) fn new(
		stream: Stream, fetcher: ManifestFetcher, quality: watch::Receiver<QualitySelection>,
		status: watch::Sender<HlsStatus>,
	) -> Self {
		Self {
			stream,
			fetcher,
			quality,
			status,
			state: Mutex::default(),
			replacing: AsyncMutex::default(),
		}
	}

	/// Loads the master playlist, with the address that `media_address` returns for the ID of each
	/// media playlist.
	pub(super) async fn master(
		&self, media_address: impl Fn(usize) -> String,
	) -> Result<String, PlaybackError> {
		let manifest = self
			.fetcher
			.fetch_through_proxies(&self.stream.master_url)
			.await?;
		let assignment = self.parse_master(&manifest)?;
		log::info!("loaded the master playlist {}", manifest.route);
		self.publish(&manifest.text, Some(assignment.qualities()), []);

		let mut state = self.state();
		let first_id = state.first_id + state.renditions.len();
		let selection = *self.quality.borrow();
		let rendered = assignment.render(selection, |index| media_address(first_id + index));
		state.first_id = first_id;
		state.renditions = assignment
			.media()
			.iter()
			.map(|url| Rendition {
				url: url.clone(),
				replacement: None,
				was_loaded: false,
			})
			.collect();
		state.assignment = Some(assignment);
		state.ads = AdSeries::default();
		Ok(rendered)
	}

	/// Loads the media playlist with the ID that the master playlist has for it. `query` is that of
	/// the player's request.
	pub(super) async fn media(
		&self, id: usize, query: Option<&str>,
	) -> Result<String, PlaybackError> {
		let request = self
			.request(id, query)
			.ok_or(PlaybackError::UnknownPlaylist)?;
		let playlist = match self.load(&request).await {
			Ok(playlist) => playlist,
			Err(error) => {
				self.drop_replacement(&request);
				return Err(error);
			}
		};
		self.publish(playlist.text(), None, playlist.ad_cues());
		self.state().started = true;

		Ok(match self.stream.kind {
			StreamKind::Live {
				low_latency: true, ..
			} => {
				let start = playlist.live_start_ms();
				self.status.send_if_modified(|status| {
					mem::replace(&mut status.live_start_ms, start) != start
				});
				playlist.render_low_latency()
			}
			StreamKind::Live { .. } => playlist.render(),
			StreamKind::Vod { start } => {
				let part = playlist.video_part();
				self.status
					.send_if_modified(|status| mem::replace(&mut status.video_part, part) != part);
				playlist.render_video(start)
			}
		})
	}

	fn state(&self) -> MutexGuard<'_, State> {
		self.state
			.lock()
			.expect("nothing panics while it holds the lock")
	}

	fn request<'a>(&self, id: usize, query: Option<&'a str>) -> Option<Request<'a>> {
		let mut state = self.state();
		let must_be_live = matches!(self.stream.kind, StreamKind::Live { .. }) && !state.started;
		let rendition = state.rendition_mut(id)?;
		Some(Request {
			id,
			query,
			url: rendition.url.clone(),
			replacement: rendition.replacement.clone(),
			is_first: !mem::replace(&mut rendition.was_loaded, true),
			must_be_live,
		})
	}

	async fn load(&self, request: &Request<'_>) -> Result<MediaPlaylist, PlaybackError> {
		let url =
			request.with_update_parameters(request.replacement.as_ref().unwrap_or(&request.url));
		let manifest = if request.is_first {
			self.fetcher.fetch_through_proxies(&url).await?
		} else {
			self.fetcher.fetch_directly(&url).await?
		};
		let loaded = self.parse_media(manifest)?;
		let playlist = if !loaded.playlist.has_stitched_ad() {
			self.state().ads.add_clean();
			loaded.playlist
		} else if self.fetcher.has_proxies() {
			self.avoid_ads(request, loaded).await
		} else {
			loaded.playlist
		};
		if request.must_be_live && playlist.ended() {
			return Err(PlaylistError::Ended.into());
		}
		Ok(playlist)
	}

	fn parse_master(&self, manifest: &Manifest) -> Result<MasterPlaylist, PlaylistError> {
		MasterPlaylist::parse(&manifest.text, &manifest.url, self.stream.codecs)
	}

	fn parse_media(&self, manifest: Manifest) -> Result<Loaded, PlaylistError> {
		let playlist = MediaPlaylist::parse(manifest.text, manifest.url)?;
		// Without it, a player can't tell which segments a reload of the playlist added.
		if matches!(self.stream.kind, StreamKind::Live { .. }) && !playlist.has_media_sequence() {
			return Err(PlaylistError::InvalidSequence);
		}
		Ok(Loaded {
			route: manifest.route,
			playlist,
		})
	}

	/// Returns a playlist to play instead of `with_ads`, or that one if there is none better.
	async fn avoid_ads(&self, request: &Request<'_>, with_ads: Loaded) -> MediaPlaylist {
		let series = self.state().ads.add();
		log::info!("found ads in a playlist loaded {}", with_ads.route);
		let _replacing = self.replacing.lock().await;
		if let Some(playlist) = self.load_other_replacement(request).await {
			return playlist;
		}
		match series {
			1 => self.replace_assignment(request, with_ads).await,
			2 => self
				.restore_assignment(request)
				.await
				.unwrap_or(with_ads.playlist),
			_ => with_ads.playlist,
		}
	}

	/// Loads the replacement that another request made in the meantime, if it has no ads.
	async fn load_other_replacement(&self, request: &Request<'_>) -> Option<MediaPlaylist> {
		let replacement = self.state().rendition_mut(request.id)?.replacement.clone();
		if replacement == request.replacement {
			return None;
		}
		let url = request.with_update_parameters(&replacement?);
		let manifest = self.fetcher.fetch_directly(&url).await.ok()?;
		let playlist = self.parse_media(manifest).ok()?.playlist;
		if playlist.has_stitched_ad() || (request.must_be_live && playlist.ended()) {
			return None;
		}
		self.state().ads.add_clean();
		Some(playlist)
	}

	async fn replace_assignment(&self, request: &Request<'_>, with_ads: Loaded) -> MediaPlaylist {
		let replacing = self.request_replacement(request, with_ads.route);
		let replacement = match timeout(REPLACEMENT_TIMEOUT, replacing).await {
			Ok(Ok(replacement)) => replacement,
			Ok(Err(error)) => {
				log::warn!("replacing the playlists with ads failed: {error}");
				return with_ads.playlist;
			}
			Err(_) => {
				log::warn!("replacing the playlists with ads took too long");
				return with_ads.playlist;
			}
		};
		let Loaded { route, playlist } = replacement.loaded;
		let mut state = self.state();
		if playlist.has_stitched_ad() {
			state.ads.add();
			// A proxy can still shorten the ads, so its playlist is the better of the two.
			if route == Route::Direct {
				log::info!("the new playlists have ads too");
				return with_ads.playlist;
			}
		} else {
			state.ads.add_clean();
		}
		state.replace(replacement.urls);
		log::info!("replaced the playlists with ads by ones loaded {route}");
		playlist
	}

	/// Has Twitch assign the stream anew, over the other route than `route`.
	async fn request_replacement(
		&self, request: &Request<'_>, route: Route,
	) -> Result<Replacement, PlaybackError> {
		let StreamKind::Live {
			fresh_master_url, ..
		} = &self.stream.kind
		else {
			return Err(PlaybackError::NoAccessToken);
		};
		let master_url = fresh_master_url()
			.await
			.ok_or(PlaybackError::NoAccessToken)?;
		let fetch = async |url: &Url| match route {
			Route::Direct => self.fetcher.fetch_through_proxies(url).await,
			Route::Proxy(_) => self.fetcher.fetch_directly(url).await,
		};
		let fresh = self.parse_master(&fetch(&master_url).await?)?;
		let urls = self.state().counterparts(&fresh);
		let (_, url) = urls
			.iter()
			.find(|(id, _)| *id == request.id)
			.ok_or(PlaybackError::MissingRendition)?;
		let loaded = self.parse_media(fetch(url).await?)?;
		if request.must_be_live && loaded.playlist.ended() {
			return Err(PlaylistError::Ended.into());
		}
		Ok(Replacement { loaded, urls })
	}

	/// Returns to the original assignment after its replacement got ads.
	async fn restore_assignment(&self, request: &Request<'_>) -> Option<MediaPlaylist> {
		request.replacement.as_ref()?;
		self.drop_replacement(request);
		let url = request.with_update_parameters(&request.url);
		let manifest = self.fetcher.fetch_directly(&url).await.ok()?;
		let playlist = self.parse_media(manifest).ok()?.playlist;
		if !playlist.has_stitched_ad() {
			self.state().ads.add_clean();
		}
		log::info!("returned to the original playlists, since the new ones have ads");
		Some(playlist)
	}

	/// Forgets the replacement that `request` was loaded from.
	fn drop_replacement(&self, request: &Request<'_>) {
		if let Some(rendition) = self.state().rendition_mut(request.id)
			&& rendition.replacement == request.replacement
		{
			rendition.replacement = None;
		}
	}

	fn publish(
		&self, playlist: &str, qualities: Option<Vec<Quality>>,
		ad_cues: impl IntoIterator<Item = AdCue>,
	) {
		let now_ms = Timestamp::now().as_millisecond();
		self.status.send_if_modified(|status| {
			let before = status.clone();
			if let Some(qualities) = qualities {
				status.qualities = qualities;
			}
			if status.server_clock_offset_ms.is_none() {
				status.server_clock_offset_ms =
					find_server_time_ms(playlist).map(|server_ms| server_ms - now_ms);
			}
			let server_now_ms = now_ms + status.server_clock_offset_ms.unwrap_or(0);
			status
				.ad_cues
				.retain(|cue| cue.end_ms() + ENDED_AD_RETENTION_MS > server_now_ms);
			for cue in ad_cues {
				match status.ad_cues.iter_mut().find(|known| known.id == cue.id) {
					Some(known) => *known = cue,
					None => status.ad_cues.push(cue),
				}
			}
			*status != before
		});
	}
}

/// Returns `playlist_url` with the parameters of `query` that ask for an update of a playlist, in
/// place of its own.
fn with_update_parameters(playlist_url: &Url, query: Option<&str>) -> Url {
	let is_update = |parameter: &&str| {
		let name = parameter
			.split_once('=')
			.map_or(*parameter, |(name, _)| name);
		UPDATE_PARAMETERS.contains(&name)
	};
	let own = playlist_url.query().into_iter().flat_map(|q| q.split('&'));
	let requested = query.into_iter().flat_map(|q| q.split('&'));
	let parameters: Vec<&str> = own
		.filter(|parameter| !is_update(parameter))
		.chain(requested.filter(is_update))
		.collect();
	let mut url = playlist_url.clone();
	url.set_query(
		(!parameters.is_empty())
			.then(|| parameters.join("&"))
			.as_deref(),
	);
	url.set_fragment(None);
	url
}

#[cfg(test)]
mod tests;
