use serde::Deserialize;

use super::{ApiError, Operation};

/// One page of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
	pub items: Vec<T>,
	/// The cursor to ask for the next page with.
	pub next_cursor: Option<String>,
	/// Whether Twitch says that more items follow. It can do so without giving a cursor.
	pub has_next_page: bool,
}

impl<T> Page<T> {
	pub(super) fn flat_map<U, I: IntoIterator<Item = U>>(
		self, convert: impl FnMut(T) -> I,
	) -> Page<U> {
		Page {
			items: self.items.into_iter().flat_map(convert).collect(),
			next_cursor: self.next_cursor,
			has_next_page: self.has_next_page,
		}
	}
}

/// An [`Operation`] that answers with one page of a list which is only useful as a whole.
///
/// [`TwitchClient::all_pages`](super::TwitchClient::all_pages) collects the list.
pub trait Paginated: Operation<Output = Page<Self::Item>> {
	type Item: Send + Sync + 'static;

	fn set_cursor(&mut self, cursor: String);

	/// What tells `item` apart from the others. The list can shift between two requests, which
	/// repeats items.
	fn key(item: &Self::Item) -> &str;
}

/// A GraphQL connection whose edges are `E`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection<E> {
	edges: Option<Vec<Option<E>>>,
	page_info: Option<PageInfo>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
	has_next_page: bool,
}

pub trait CursorEdge {
	fn cursor(&self) -> Option<&str>;
}

#[derive(Debug, Deserialize)]
pub struct Edge<T> {
	cursor: Option<String>,
	pub node: Option<T>,
}

impl<T> CursorEdge for Edge<T> {
	fn cursor(&self) -> Option<&str> {
		self.cursor.as_deref()
	}
}

impl<T> Connection<Edge<T>> {
	/// Like [`Self::into_edges`], for the nodes of the edges.
	pub fn into_nodes(self, operation: &'static str, overlap: usize) -> Result<Page<T>, ApiError> {
		let edges = self.into_edges(operation, overlap)?;
		Ok(edges.flat_map(|edge| edge.node))
	}
}

impl<E: CursorEdge> Connection<E> {
	/// Returns the page of the edges. The next page repeats the last `overlap` of them.
	pub fn into_edges(self, operation: &'static str, overlap: usize) -> Result<Page<E>, ApiError> {
		let (Some(edges), Some(page_info)) = (self.edges, self.page_info) else {
			return Err(ApiError::Incomplete(operation));
		};
		let items: Vec<E> = edges.into_iter().flatten().collect();
		let next_cursor = if page_info.has_next_page {
			items
				.iter()
				.rev()
				.nth(overlap)
				.or_else(|| items.last())
				.and_then(E::cursor)
				.filter(|cursor| !cursor.is_empty())
				.map(str::to_owned)
		} else {
			None
		};
		Ok(Page {
			items,
			next_cursor,
			has_next_page: page_info.has_next_page,
		})
	}
}
