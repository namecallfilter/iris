use serde_json::json;

use super::phone::Phone;
use super::{DUPLICATE, NO_PROXIES, add, proxies};
use crate::settings::screen::ABOVE_PROXIES;

/// A phone whose list of proxies has a proxy at each of `urls`, in that order.
fn with_proxies(urls: &[&str]) -> Phone {
	let mut phone = Phone::new();
	for url in urls {
		add(&mut phone, url);
	}
	phone
}

/// Drags the proxy at `from` in the list of them to `to`, and lets go of it, as the list of the
/// screen is as the phone last showed it.
fn drag(phone: &mut Phone, from: usize, to: usize) {
	let list = phone.screen.list();
	let version = phone.screen.view(list).version;
	let item = |proxy: usize| u32::try_from(ABOVE_PROXIES.len() + proxy).unwrap();
	phone
		.screen
		.app
		.reorder_list(list, version, item(from), item(to));
	phone.settle();
}

#[test]
fn the_proxies_are_tried_in_the_order_they_are_dragged_into() {
	let mut phone = with_proxies(&["http://a.example", "http://b.example", "http://c.example"]);

	drag(&mut phone, 0, 2);
	assert_eq!(proxies(&phone), ["b.example", "c.example", "a.example"]);
	let urls = ["http://b.example", "http://c.example", "http://a.example"];
	assert_eq!(phone.kept_secret()["urls"], json!(urls));

	let mut phone = phone.restart();
	assert_eq!(proxies(&phone), ["b.example", "c.example", "a.example"]);
	drag(&mut phone, 2, 1);
	assert_eq!(proxies(&phone), ["b.example", "a.example", "c.example"]);
	let urls = ["http://b.example", "http://a.example", "http://c.example"];
	assert_eq!(phone.kept_secret()["urls"], json!(urls));
}

#[test]
fn a_proxy_is_edited_and_deleted_with_the_buttons_of_its_row() {
	let mut phone = with_proxies(&["http://a.example", "http://b.example", "http://c.example"]);
	// Accessibility services are offered to move a proxy on the list's item only while nothing in
	// it that they focus says all of its text, as a row that takes taps would.
	for text in ["Main", "a.example"] {
		assert_eq!(phone.screen.taps(text), None, "{text}");
	}

	phone.tap("Edit Fallback 1 proxy");
	phone.type_text("http://a.example");
	phone.tap("Save");
	assert!(phone.has(DUPLICATE));
	phone.type_text("http://d.example:3128");
	phone.tap("Save");
	assert_eq!(proxies(&phone), [
		"a.example",
		"d.example:3128",
		"c.example"
	]);

	phone.tap("Delete Main proxy");
	let mut phone = phone.restart();
	assert_eq!(proxies(&phone), ["d.example:3128", "c.example"]);

	phone.tap("Edit Main proxy");
	phone.tap("Save");
	assert!(!phone.is_covered(), "a proxy is no duplicate of itself");
	for _ in 0..2 {
		phone.tap("Delete Main proxy");
	}
	assert!(phone.has(NO_PROXIES));
	assert_eq!(phone.kept_secret()["urls"], json!([]));
}
