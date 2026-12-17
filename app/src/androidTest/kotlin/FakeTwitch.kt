package io.github.namecallfilter.iris

import org.json.JSONArray
import org.json.JSONObject
import java.net.InetAddress
import java.net.ServerSocket
import kotlin.concurrent.thread

/**
 * Twitch's GraphQL API as the tests see it, so that they run offline and see the same channels each time: [LIVE], who
 * streams [CATEGORY] and has a past broadcast with a recorded chat, and [OFFLINE]. A search finds [LIVE] and the
 * category [FOUND_CATEGORY], which nothing else shows. Twitch has nothing else.
 */
internal object FakeTwitch {
	const val CATEGORY = "Chess"
	const val FOUND_CATEGORY = "Chess Puzzles"
	const val LIVE = "Ann"
	const val STREAM_TITLE = "Ann plays chess"
	const val OFFLINE = "Bob"
	const val VIDEO_TITLE = "Opening theory"
	const val COMMENT = "good game"
	private const val VIDEO_ID = "42"

	/** Starts the server, and returns the endpoint that the app is to send its requests to. */
	fun start(): String {
		val server = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
		thread(isDaemon = true) { serve(server) { _, body -> answer(JSONObject(String(body))).toString().toByteArray() } }
		return "http://127.0.0.1:${server.localPort}/gql"
	}

	private fun answer(request: JSONObject): JSONObject {
		val variables = request.optJSONObject("variables") ?: JSONObject()
		val data = when (request.getString("operationName")) {
			"TopGames" -> json("games" to page(category()))
			"TopStreams" -> json("streams" to page(stream()))
			"GameStreams" -> json("game" to json("streams" to page(stream())))
			"SearchCategories" -> json("searchCategories" to page(category(json("id" to "2", "displayName" to FOUND_CATEGORY))))
			"SearchChannels" -> {
				val found = json("__typename" to "SearchSuggestionChannel", "isLive" to true, "user" to user(LIVE).put("stream", stream()))
				json("searchSuggestions" to json("edges" to JSONArray().put(json("node" to json("content" to found)))))
			}
			"ChannelDetails" -> json(
				"user" to when (variables.optString("login")) {
					LIVE.lowercase() -> channel(LIVE, stream(), video())
					OFFLINE.lowercase() -> channel(OFFLINE, null)
					else -> null
				},
			)
			"VideoDetails" -> json(
				"video" to json("id" to VIDEO_ID, "title" to VIDEO_TITLE, "owner" to user(LIVE), "game" to game())
					.takeIf { variables.optString("videoID") == VIDEO_ID },
			)
			"VodChat" -> json("video" to json("comments" to page(comment())).takeIf { variables.optString("videoID") == VIDEO_ID })
			else -> null
		}
		return json("data" to data)
	}

	private fun game() = json("id" to "1", "displayName" to CATEGORY)

	private fun category(game: JSONObject = game()) =
		game.put("boxArtURL", "https://images.test/{width}x{height}.jpg").put("viewersCount", 5_000)

	private fun user(name: String) = json(
		"id" to "id-${name.lowercase()}",
		"login" to name.lowercase(),
		"displayName" to name,
		"isPartner" to true,
		"profileImageURL" to null,
	)

	private fun stream() = json(
		"id" to "stream",
		"createdAt" to "2026-01-01T00:00:00Z",
		"viewersCount" to 1_200,
		"previewImageURL" to null,
		"freeformTags" to JSONArray(),
		"game" to game(),
		"broadcaster" to user(LIVE).put("broadcastSettings", json("title" to STREAM_TITLE)),
	)

	private fun channel(name: String, stream: JSONObject?, vararg videos: JSONObject) = user(name)
		.put("description", "Plays $CATEGORY")
		.put("broadcastSettings", json("title" to "$name's last stream"))
		.put("followers", json("totalCount" to 12_345))
		.put("stream", stream ?: JSONObject.NULL)
		.put("videos", page(*videos))

	private fun video() = json(
		"id" to VIDEO_ID,
		"title" to VIDEO_TITLE,
		"game" to game(),
		"lengthSeconds" to 3_723,
		"previewThumbnailURL" to "https://images.test/video.jpg",
		"publishedAt" to "2026-01-01T00:00:00Z",
		"createdAt" to null,
		"viewCount" to 2_000,
	)

	private fun comment() = json(
		"id" to "comment",
		"createdAt" to null,
		"contentOffsetSeconds" to 0,
		"commenter" to json("id" to "id-bob", "login" to "bob", "displayName" to OFFLINE),
		"message" to json(
			"fragments" to JSONArray().put(json("text" to COMMENT, "emote" to null)),
			"userBadges" to JSONArray(),
			"userColor" to null,
		),
	)

	private fun page(vararg nodes: JSONObject) = json(
		"edges" to JSONArray(nodes.map { json("cursor" to it.getString("id"), "node" to it) }),
		"pageInfo" to json("hasNextPage" to false),
	)

	/** An object of [fields], in which `null` is JSON's. */
	private fun json(vararg fields: Pair<String, Any?>) = JSONObject().apply {
		for ((name, value) in fields) put(name, value ?: JSONObject.NULL)
	}
}
