use super::*;

#[test]
fn live_playback_can_be_forbidden() {
	let operation = PlaybackAccessToken(PlaybackTarget::Live(id("a")));
	let data = |is_forbidden: bool| {
		json!({"streamPlaybackAccessToken": {
			"value": "token",
			"signature": "signature",
			"authorization": {"isForbidden": is_forbidden, "forbiddenReasonCode": "GEOBLOCKED"},
		}})
	};
	let token = answer(&operation, &data(/* is_forbidden= */ false)).unwrap();
	assert_eq!(token.signature.expose(), "signature");
	let error = answer(&operation, &data(/* is_forbidden= */ true)).unwrap_err();
	assert!(
		matches!(&error, ApiError::Rejected { code: Some(code), .. } if code == "GEOBLOCKED"),
		"{error:?}"
	);

	let offline = json!({"streamPlaybackAccessToken": null});
	let error = answer(&operation, &offline).unwrap_err();
	assert!(matches!(error, ApiError::NotFound(_)), "{error:?}");
}

#[test]
fn recorded_chat_leaves_out_comments_without_a_message() {
	let comment = |message: &Value| {
		json!({
			"id": "c1",
			"createdAt": null,
			"contentOffsetSeconds": 12,
			"commenter": null,
			"message": message,
		})
	};
	let written = comment(&json!({
		"fragments": [
			{"text": "Hi ", "emote": null},
			{"text": "Kappa", "emote": {"emoteID": "25"}},
			{"text": null, "emote": null},
		],
		"userBadges": null,
		"userColor": null,
	}));
	let operation = VodChat {
		video_id: id("1"),
		position: VodPosition::Cursor(id("c")),
	};
	let comments = last_page(&[written, comment(&json!(null))]);
	let page = answer(&operation, &json!({"video": {"comments": comments}})).unwrap();

	let [comment] = &page.items[..] else {
		panic!("only the written comment is kept: {page:?}");
	};
	assert_eq!(comment.offset_seconds, 12);
	assert_eq!(comment.sender, None);
	let emotes: Vec<_> = comment
		.fragments
		.iter()
		.map(|f| f.emote_id.as_deref())
		.collect();
	assert_eq!(emotes, [None, Some("25")]);
}

#[test]
fn seek_metadata_can_be_missing() {
	let operation = VodSeekMetadata { video_id: id("1") };
	let segments = json!({"nodes": [{"offset": 60, "duration": 30}]});
	let full = json!({"video": {
		"seekPreviewsURL": "https://images.test/previews.json",
		"muteInfo": {"mutedSegmentConnection": segments},
	}});
	let metadata = answer(&operation, &full).unwrap();
	assert_eq!(metadata.muted_segments, [MutedSegment {
		offset: 60,
		duration: 30
	}]);

	let bare = json!({"video": {"seekPreviewsURL": null, "muteInfo": null}});
	let metadata = answer(&operation, &bare).unwrap();
	assert_eq!(metadata.previews_url, None);
	assert_eq!(metadata.muted_segments.len(), 0);
}
