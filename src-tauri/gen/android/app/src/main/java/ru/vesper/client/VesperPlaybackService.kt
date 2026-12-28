package ru.vesper.client

import android.content.Intent
import android.util.Log
import androidx.core.app.NotificationManagerCompat
import androidx.media3.common.Player
import androidx.media3.session.DefaultMediaNotificationProvider
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService

/**
 * Foreground media session service: owns the Android media notification,
 * lock-screen / quick-settings media controls and background playback state.
 * The actual ExoPlayer and MediaSession live in [VesperPlayback] so the
 * in-app controls and system controls drive the same player instance.
 */
class VesperPlaybackService : MediaSessionService() {
  companion object {
    const val CHANNEL_ID = "vesper_playback"
    const val NOTIFICATION_ID = 1001
  }

  private var session: MediaSession? = null

  override fun onCreate() {
    super.onCreate()
    val provider = DefaultMediaNotificationProvider.Builder(this)
      .setChannelId(CHANNEL_ID)
      .setChannelName(R.string.playback_channel_name)
      .setNotificationId(NOTIFICATION_ID)
      .build()
    provider.setSmallIcon(R.drawable.ic_stat_vesper)
    setMediaNotificationProvider(provider)
    val current = VesperPlayback.ensureSession(this)
    session = current
    addSession(current)
    if (BuildConfig.DEBUG) Log.d("VesperMedia", "playback service created")
  }

  override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? {
    return session ?: VesperPlayback.session
  }

  override fun onTaskRemoved(rootIntent: Intent?) {
    val exo = VesperPlayback.player
    if (exo == null || !exo.playWhenReady || exo.playbackState == Player.STATE_IDLE) {
      stopSelf()
    }
    super.onTaskRemoved(rootIntent)
  }

  override fun onDestroy() {
    session?.let {
      try {
        removeSession(it)
      } catch (_: Exception) {
      }
    }
    session = null
    try {
      NotificationManagerCompat.from(this).cancel(NOTIFICATION_ID)
    } catch (_: Exception) {
    }
    try {
      stopForeground(STOP_FOREGROUND_REMOVE)
    } catch (_: Exception) {
    }
    if (BuildConfig.DEBUG) Log.d("VesperMedia", "playback service destroyed")
    super.onDestroy()
  }
}
