package ru.vesper.client

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.session.MediaSession

/**
 * Process-wide playback core shared by the Tauri media plugin (UI surface,
 * controls, status polling) and [VesperPlaybackService] (foreground media
 * notification and Android system media controls).
 *
 * Keeping the ExoPlayer/MediaSession here lets playback keep running while
 * the Activity is stopped or the screen is off, and lets the plugin re-attach
 * a new Activity surface without recreating the decoder state.
 */
object VesperPlayback {
  var player: ExoPlayer? = null
    private set
  var session: MediaSession? = null
    private set

  fun ensurePlayer(context: Context): ExoPlayer {
    val app = context.applicationContext
    player?.let { return it }
    // Keep up to two minutes buffered: ExoPlayer finishes filling the current
    // track first and then pre-buffers the following playlist item, so music
    // moves on without a network stall. Playback still starts after 1.5 s.
    val loadControl = DefaultLoadControl.Builder()
      .setBufferDurationsMs(25_000, 120_000, 1_500, 3_000)
      .build()
    val exo = ExoPlayer.Builder(app)
      .setLoadControl(loadControl)
      .build()
    val attrs = AudioAttributes.Builder()
      .setUsage(C.USAGE_MEDIA)
      .setContentType(C.AUDIO_CONTENT_TYPE_MOVIE)
      .build()
    exo.setAudioAttributes(attrs, true)
    exo.setHandleAudioBecomingNoisy(true)
    // Partial wake lock + Wi-Fi lock while playing (streaming continues with
    // the screen off / app in the background).
    exo.setWakeMode(C.WAKE_MODE_NETWORK)
    player = exo
    return exo
  }

  fun ensureSession(context: Context): MediaSession {
    val app = context.applicationContext
    val exo = ensurePlayer(app)
    session?.let { return it }
    val launch = Intent(app, MainActivity::class.java).apply {
      flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
    }
    val pending = PendingIntent.getActivity(
      app,
      0,
      launch,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
    )
    val created = MediaSession.Builder(app, exo)
      .setId("vesper")
      .setSessionActivity(pending)
      .build()
    session = created
    return created
  }

  fun startService(context: Context) {
    val app = context.applicationContext
    try {
      app.startService(Intent(app, VesperPlaybackService::class.java))
    } catch (_: Exception) {
    }
  }

  fun stopService(context: Context) {
    val app = context.applicationContext
    try {
      app.stopService(Intent(app, VesperPlaybackService::class.java))
    } catch (_: Exception) {
    }
  }

  fun release() {
    try {
      session?.release()
    } catch (_: Exception) {
    }
    session = null
    try {
      player?.release()
    } catch (_: Exception) {
    }
    player = null
  }
}
