package io.github.namecallfilter.iris

import android.content.Context
import androidx.annotation.OptIn
import androidx.media3.common.util.Log
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.ResolvingDataSource
import io.github.namecallfilter.gpui.GpuiPlugin
import io.github.namecallfilter.gpui.video.VideoPlugin

/** Sets up what `src/player/` needs of Media3 that `gpui-android-video`'s `Media` does not say. */
@OptIn(UnstableApi::class)
class PlayerPlugin : GpuiPlugin {
	override fun register(context: Context) {
		Log.setLogger(RedactingLogger)
		VideoPlugin.dataSourceFactory = { ResolvingDataSource.Factory(DefaultDataSource.Factory(context), ::withoutPrefetchMark) }
	}
}

/**
 * Keeps the segments that Twitch is still receiving out of the estimate of the bandwidth, since they load no faster than
 * the broadcast goes on. The playlists of `src/player/hls/media.rs` mark them.
 */
@OptIn(UnstableApi::class)
internal fun withoutPrefetchMark(segment: DataSpec): DataSpec {
	if (segment.uri.fragment != "prefetch") return segment
	return segment.buildUpon()
		.setUri(segment.uri.buildUpon().fragment(null).build())
		.setFlags(segment.flags or DataSpec.FLAG_MIGHT_NOT_USE_FULL_NETWORK_SPEED)
		.build()
}

/** Leaves the messages of exceptions out of Media3's log, which can quote the address of a playlist or a segment. */
@OptIn(UnstableApi::class)
private object RedactingLogger : Log.Logger {
	override fun d(tag: String, message: String, throwable: Throwable?) {
		android.util.Log.d(tag, line(message, throwable))
	}

	override fun i(tag: String, message: String, throwable: Throwable?) {
		android.util.Log.i(tag, line(message, throwable))
	}

	override fun w(tag: String, message: String, throwable: Throwable?) {
		android.util.Log.w(tag, line(message, throwable))
	}

	override fun e(tag: String, message: String, throwable: Throwable?) {
		android.util.Log.e(tag, line(message, throwable))
	}

	private fun line(message: String, throwable: Throwable?): String {
		val causes = generateSequence(throwable, Throwable::cause).joinToString(" caused by ") { it.javaClass.name }
		return if (causes.isEmpty()) message else "$message: $causes"
	}
}
