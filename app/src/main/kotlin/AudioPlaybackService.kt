package io.github.namecallfilter.iris

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.IBinder
import android.util.Log
import androidx.core.content.IntentCompat
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow

/**
 * Keeps the app's process running for what plays without a window, with a notification of the media session of that. It
 * plays nothing itself: the player is in `src/player/`.
 */
class AudioPlaybackService : Service() {
	private var controller: MediaController? = null

	private val callback = object : MediaController.Callback() {
		override fun onPlaybackStateChanged(state: PlaybackState?) = show()

		override fun onMetadataChanged(metadata: MediaMetadata?) = show()
	}

	override fun onBind(intent: Intent?): IBinder? = null

	override fun onCreate() {
		super.onCreate()
		getSystemService(NotificationManager::class.java).createNotificationChannel(
			NotificationChannel(CHANNEL, getString(R.string.playback), NotificationManager.IMPORTANCE_LOW),
		)
	}

	override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
		when (intent?.action) {
			PLAY -> controller?.transportControls?.play()
			PAUSE -> controller?.transportControls?.pause()
			else -> {
				// The app's next program can have another session.
				controller?.unregisterCallback(callback)
				val session = intent?.let { IntentCompat.getParcelableExtra(it, SESSION, MediaSession.Token::class.java) }
				controller = session?.let { MediaController(this, it) }
				controller?.registerCallback(callback)
				show()
			}
		}
		return START_NOT_STICKY
	}

	override fun onTaskRemoved(rootIntent: Intent?) {
		end?.invoke()
		stopSelf()
	}

	override fun onDestroy() {
		controller?.unregisterCallback(callback)
		super.onDestroy()
	}

	private fun show() {
		val controller = controller ?: return
		try {
			startForeground(NOTIFICATION, notification(controller))
		} catch (e: IllegalStateException) {
			// Android 12 and later refuse it if the user left the app just as the service started.
			Log.w("iris", "the app does not play in the background", e)
			end?.invoke()
			stopSelf()
		}
	}

	private fun notification(controller: MediaController): Notification {
		val state = controller.playbackState?.state
		val toggle = if (state == PlaybackState.STATE_PLAYING || state == PlaybackState.STATE_BUFFERING) {
			action(PAUSE, R.drawable.ic_pause, R.string.pause)
		} else {
			action(PLAY, R.drawable.ic_play, R.string.play)
		}
		val app = packageManager.getLaunchIntentForPackage(packageName)
		return Notification.Builder(this, CHANNEL)
			.setSmallIcon(R.drawable.ic_play)
			.setContentTitle(controller.metadata?.getString(MediaMetadata.METADATA_KEY_TITLE))
			.setContentText(controller.metadata?.getString(MediaMetadata.METADATA_KEY_ARTIST))
			.setContentIntent(app?.let { PendingIntent.getActivity(this, 0, it, PendingIntent.FLAG_IMMUTABLE) })
			.setCategory(Notification.CATEGORY_TRANSPORT)
			.setVisibility(Notification.VISIBILITY_PUBLIC)
			.setStyle(Notification.MediaStyle().setMediaSession(controller.sessionToken).setShowActionsInCompactView(0))
			.addAction(toggle)
			.setOngoing(true)
			.build()
	}

	private fun action(name: String, icon: Int, label: Int): Notification.Action {
		val intent = Intent(this, AudioPlaybackService::class.java).setAction(name)
		val pending = PendingIntent.getService(this, 0, intent, PendingIntent.FLAG_IMMUTABLE)
		return Notification.Action.Builder(Icon.createWithResource(this, icon), getString(label), pending).build()
	}

	companion object {
		private const val CHANNEL = "playback"
		private const val NOTIFICATION = 1
		private const val PLAY = "play"
		private const val PAUSE = "pause"
		private const val SESSION = "session"

		// Main thread only.
		private var end: (() -> Unit)? = null

		/**
		 * Runs the service for [session] while the flow is collected, which starts while the user sees the app. The flow
		 * completes if the user removes the app from the recent ones or Android does not let the service run.
		 */
		fun run(context: Context, session: MediaSession.Token): Flow<Unit> = callbackFlow {
			val service = Intent(context, AudioPlaybackService::class.java).putExtra(SESSION, session)
			val end: () -> Unit = { close() }
			Companion.end = end
			context.startService(service)
			awaitClose {
				// The service runs on if it was started again in the meantime.
				if (Companion.end === end) {
					Companion.end = null
					context.stopService(service)
				}
			}
		}
	}
}
