package io.github.namecallfilter.iris

import android.app.Notification
import android.app.NotificationManager
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.SystemClock
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.namecallfilter.gpui.GpuiActivity
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit

@RunWith(AndroidJUnit4::class)
class AudioPlaybackServiceTest {
	private val instrumentation = InstrumentationRegistry.getInstrumentation()
	private val context = instrumentation.targetContext
	private val notifications = context.getSystemService(NotificationManager::class.java)

	@EmulatorOnly
	@Test
	fun theServiceShowsTheSessionAndControlsItUntilTheAppEndsIt() {
		val paused = CompletableFuture<Unit>()
		val scope = MainScope()
		lateinit var session: MediaSession
		ActivityScenario.launch(GpuiActivity::class.java).use {
			instrumentation.runOnMainSync {
				session = MediaSession(context, "test").apply {
					setCallback(object : MediaSession.Callback() {
						override fun onPause() {
							paused.complete(Unit)
						}
					})
					setMetadata(MediaMetadata.Builder().putString(MediaMetadata.METADATA_KEY_TITLE, "A stream").build())
					setPlaybackState(playbackState(PlaybackState.STATE_PLAYING))
				}
				scope.launch { AudioPlaybackService.run(context, session.sessionToken).collect {} }
			}
			try {
				val playing = await("Pause")
				assertEquals("A stream", playing.extras.getString(Notification.EXTRA_TITLE))
				playing.actions.single().actionIntent.send()
				paused.get(TIMEOUT, TimeUnit.MILLISECONDS)

				session.setPlaybackState(playbackState(PlaybackState.STATE_PAUSED))
				await("Play")
			} finally {
				instrumentation.runOnMainSync {
					scope.cancel()
					session.release()
				}
			}
			awaitTrue("the notification is gone") { notifications.activeNotifications.isEmpty() }
		}
	}

	private fun playbackState(state: Int): PlaybackState = PlaybackState.Builder()
		.setState(state, 0, 1f)
		.setActions(PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE)
		.build()

	/** The service's notification, once its button has the label [action]. */
	private fun await(action: String): Notification {
		val shown = { notifications.activeNotifications.map { it.notification }.find { it.actions?.singleOrNull()?.title == action } }
		awaitTrue("the notification offers $action") { shown() != null }
		return checkNotNull(shown())
	}

	private fun awaitTrue(what: String, isTrue: () -> Boolean) {
		val end = SystemClock.uptimeMillis() + TIMEOUT
		while (!isTrue()) {
			check(SystemClock.uptimeMillis() < end) { "not in time: $what" }
			SystemClock.sleep(50)
		}
	}

	private companion object {
		const val TIMEOUT = 10_000L
	}
}
