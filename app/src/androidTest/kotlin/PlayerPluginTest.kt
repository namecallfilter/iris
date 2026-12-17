package io.github.namecallfilter.iris

import android.app.PictureInPictureParams
import android.net.Uri
import android.os.SystemClock
import android.security.NetworkSecurityPolicy
import android.util.Rational
import androidx.annotation.OptIn
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSpec
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.namecallfilter.gpui.GpuiActivity
import io.github.namecallfilter.gpui.video.MediaContext
import io.github.namecallfilter.gpui.video.VideoPlugin
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.net.InetAddress
import java.net.ServerSocket
import java.net.SocketException
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

@OptIn(UnstableApi::class)
@RunWith(AndroidJUnit4::class)
class PlayerPluginTest {
	private val instrumentation = InstrumentationRegistry.getInstrumentation()

	@Test
	fun thePlayerPlaysAPlaylistOfTheAppsOwnServerToItsEnd() {
		val playlist = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\nsegment.ts#prefetch\n#EXT-X-ENDLIST\n"
		val segment = instrumentation.context.assets.open("segment.ts").use { it.readBytes() }
		ServerSocket(0, 50, InetAddress.getByName("127.0.0.1")).use { server ->
			thread { serve(server, mapOf("/media.m3u8" to playlist.toByteArray(), "/segment.ts" to segment)) }
			ActivityScenario.launch(GpuiActivity::class.java).use {
				val uri = "http://127.0.0.1:${server.localPort}/media.m3u8"
				val ended = CompletableFuture<Long>()
				lateinit var player: Player
				instrumentation.runOnMainSync {
					val dataSources = checkNotNull(VideoPlugin.dataSourceFactory).invoke(MediaContext(1, uri))
					player = VideoPlugin.playerBuilder(instrumentation.targetContext)
						.setMediaSourceFactory(DefaultMediaSourceFactory(dataSources))
						.build()
					player.addListener(object : Player.Listener {
						override fun onPlaybackStateChanged(state: Int) {
							if (state == Player.STATE_ENDED) ended.complete(player.currentPosition)
						}

						override fun onPlayerError(error: PlaybackException) {
							ended.completeExceptionally(error)
						}
					})
					player.setMediaItem(MediaItem.fromUri(uri))
					player.playWhenReady = true
					player.prepare()
				}
				try {
					val position = ended.get(30, TimeUnit.SECONDS)
					assertTrue("it ended at $position ms", position in 1_500..2_500)
				} finally {
					instrumentation.runOnMainSync { player.release() }
				}
			}
		}
	}

	@Test
	fun onlyMarkedSegmentsAreLeftOutOfTheEstimateOfTheBandwidth() {
		val segment = DataSpec(Uri.parse("https://video.example/1.ts?sig=a"))
		assertEquals(segment, withoutPrefetchMark(segment))

		val marked = segment.withUri(Uri.parse("https://video.example/1.ts?sig=a#prefetch"))
		val loaded = withoutPrefetchMark(marked)
		assertEquals(segment.uri, loaded.uri)
		assertTrue(loaded.isFlagSet(DataSpec.FLAG_MIGHT_NOT_USE_FULL_NETWORK_SPEED))
	}

	@Test
	fun onlyTheAppsOwnServerIsReachedWithoutEncryption() {
		val policy = NetworkSecurityPolicy.getInstance()
		assertTrue(policy.isCleartextTrafficPermitted("127.0.0.1"))
		for (host in listOf("localhost", "127.0.0.2", "10.0.2.2", "usher.ttvnw.net")) {
			assertFalse(host, policy.isCleartextTrafficPermitted(host))
		}
		assertFalse(policy.isCleartextTrafficPermitted)
	}

	@EmulatorOnly
	@Test
	fun theDecodersOfEveryPhoneAreKnown() {
		assertTrue(decoderMimeTypes().containsAll(listOf("video/avc", "audio/mp4a-latm")))
	}

	@EmulatorOnly
	@Test
	fun theAppGoesOnInPictureInPicture() {
		ActivityScenario.launch(GpuiActivity::class.java).use { scenario ->
			val shown = CompletableFuture<GpuiActivity>()
			scenario.onActivity {
				assertTrue(it.enterPictureInPictureMode(PictureInPictureParams.Builder().setAspectRatio(Rational(16, 9)).build()))
				shown.complete(it)
			}
			val activity = shown.get()
			val end = SystemClock.uptimeMillis() + 10_000
			while (!activity.isInPictureInPictureMode) {
				check(SystemClock.uptimeMillis() < end) { "the app does not go into picture-in-picture in time" }
				SystemClock.sleep(50)
			}
			assertFalse("the app keeps its activity", activity.isDestroyed)
		}
	}

	private fun serve(server: ServerSocket, files: Map<String, ByteArray>) {
		while (true) {
			val connection = try {
				server.accept()
			} catch (_: SocketException) {
				return
			}
			connection.use {
				val request = it.getInputStream().bufferedReader()
				val path = request.readLine().split(" ")[1]
				request.lineSequence().takeWhile(String::isNotEmpty).forEach { _ -> }
				val file = files.getValue(path)
				val out = it.getOutputStream()
				out.write("HTTP/1.1 200 OK\r\nContent-Length: ${file.size}\r\nConnection: close\r\n\r\n".toByteArray())
				out.write(file)
				out.flush()
			}
		}
	}
}
