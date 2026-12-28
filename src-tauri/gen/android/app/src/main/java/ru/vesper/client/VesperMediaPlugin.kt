package ru.vesper.client

import android.animation.Animator
import android.animation.AnimatorListenerAdapter
import android.animation.ValueAnimator
import android.app.Activity
import android.graphics.Color
import android.graphics.RenderEffect
import android.graphics.Shader
import android.os.Build
import android.util.Log
import android.util.TypedValue
import android.view.Gravity
import android.view.LayoutInflater
import android.view.View
import android.view.ViewGroup
import android.view.animation.DecelerateInterpolator
import android.webkit.WebView
import android.widget.FrameLayout
import androidx.annotation.OptIn
import androidx.annotation.RequiresApi
import androidx.appcompat.app.AppCompatActivity
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.text.CueGroup
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.analytics.AnalyticsListener
import androidx.media3.exoplayer.source.LoadEventInfo
import androidx.media3.exoplayer.source.MediaLoadData
import androidx.media3.session.MediaSession
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.CaptionStyleCompat
import androidx.media3.ui.PlayerView
import androidx.media3.ui.SubtitleView
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin
import ru.vesper.client.audio.LevelingMode

@InvokeArg
class LoadArgs {
  lateinit var url: String
  var startPositionTicks: Long = 0
  var paused: Boolean = false
  var audioOnly: Boolean = false
  var title: String? = null
  var subtitle: String? = null
  var audioTrack: Int? = null
  var subtitleTrack: Int? = null
  var mediaId: String? = null
}

@InvokeArg
class NextArgs {
  var url: String? = null
  var mediaId: String? = null
  var title: String? = null
  var subtitle: String? = null
}

@InvokeArg
class SeekArgs {
  var positionTicks: Long = 0
}

@InvokeArg
class VolumeArgs {
  var volume: Double = 100.0
}

@InvokeArg
class MutedArgs {
  var muted: Boolean = false
}

@InvokeArg
class AudioLevelingArgs {
  var mode: String = "off"
}

@InvokeArg
class SpeedArgs {
  var speed: Double = 1.0
}

@InvokeArg
class FillArgs {
  var fill: Boolean = false
}

@InvokeArg
class TrackArgs {
  var index: Int? = null
}

@InvokeArg
class ImmersiveArgs {
  var hidden: Boolean = false
}

@InvokeArg
class SystemBarsArgs {
  var color: String? = null
  var darkIcons: Boolean = false
}

@InvokeArg
class BlurArgs {
  var strength: Float = 0f
  var durationMs: Long = 0L
}

/**
 * Native Android playback bridge (Media3 / ExoPlayer).
 *
 * Rust owns the queue, Jellyfin reports and the hand-off protocol; this plugin
 * only decodes and renders the stream behind the transparent Tauri WebView and
 * exposes a small status/control contract through Tauri mobile plugin commands.
 */
@OptIn(UnstableApi::class)
@TauriPlugin
class VesperMediaPlugin(private val activity: Activity) : Plugin(activity) {
  companion object {
    const val TICKS_PER_MS = 10_000L

    @Volatile
    private var webViewRef: WebView? = null

    /** Delivers Android Back to the Vue keyboard handler (Escape). */
    fun dispatchBack(): Boolean {
      val wv = webViewRef ?: return false
      if (BuildConfig.DEBUG) Log.d("VesperBack", "dispatchBack url=${wv.url}")
      wv.evaluateJavascript(
        "window.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true,cancelable:true}))"
      ) { result ->
        if (BuildConfig.DEBUG) Log.d("VesperBack", "dispatchBack result=$result")
      }
      return true
    }
  }

  private val player: ExoPlayer?
    get() = VesperPlayback.player
  private var playbackListener: Player.Listener? = null
  private var playerView: PlayerView? = null
  private var subtitleView: SubtitleView? = null
  private var webView: WebView? = null
  private var lastError: String? = null
  private var muted: Boolean = false
  private var volume: Float = 1f
  private var desiredAudioTrack: Int? = null
  private var desiredSubtitleTrack: Int? = null
  private var tracksApplied = false
  private var blurAnimator: ValueAnimator? = null
  private var blurStrength: Float = 0f
  private val maxBlurRadiusPx: Float
    get() = 26f * activity.resources.displayMetrics.density

  override fun load(webView: WebView) {
    super.load(webView)
    this.webView = webView
    webViewRef = webView
    webView.setBackgroundColor(Color.TRANSPARENT)
    attachSurface()
  }

  private fun attachSurface() {
    if (playerView != null) return
    val content = activity.findViewById<ViewGroup>(android.R.id.content) ?: return
    val view = LayoutInflater.from(activity)
      .inflate(R.layout.vesper_player_view, content, false) as PlayerView
    view.useController = false
    // The PlayerView is visible behind the transparent WebView. Letterbox
    // areas outside the video frame must stay black, not reveal the window.
    view.setBackgroundColor(Color.BLACK)
    view.setShutterBackgroundColor(Color.BLACK)
    view.setKeepContentOnPlayerReset(true)
    view.resizeMode = AspectRatioFrameLayout.RESIZE_MODE_FIT
    view.visibility = View.GONE
    // The PlayerView sits below the WebView; its built-in subtitle view would
    // be hidden behind the page, so a dedicated SubtitleView is placed above
    // the WebView (see attachSubtitleOverlay) and fed from onCues().
    view.subtitleView?.visibility = View.GONE
    val params = FrameLayout.LayoutParams(
      ViewGroup.LayoutParams.MATCH_PARENT,
      ViewGroup.LayoutParams.MATCH_PARENT,
      Gravity.CENTER
    )
    content.addView(view, 0, params)
    playerView = view
    VesperPlayback.player?.let { view.player = it }
    applyVideoBlur(blurStrength)
  }

  private fun attachSubtitleOverlay() {
    if (subtitleView != null) {
      subtitleView?.bringToFront()
      return
    }
    val content = activity.findViewById<ViewGroup>(android.R.id.content) ?: return
    val view = SubtitleView(activity)
    view.setBackgroundColor(Color.TRANSPARENT)
    view.setApplyEmbeddedStyles(true)
    view.setApplyEmbeddedFontSizes(false)
    view.setStyle(
      CaptionStyleCompat(
        Color.WHITE,
        Color.TRANSPARENT,
        Color.TRANSPARENT,
        CaptionStyleCompat.EDGE_TYPE_OUTLINE,
        Color.BLACK,
        null
      )
    )
    view.setFixedTextSize(TypedValue.COMPLEX_UNIT_SP, 22f)
    view.setBottomPaddingFraction(0.24f)
    view.isFocusable = false
    view.isFocusableInTouchMode = false
    view.isClickable = false
    view.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
    val params = FrameLayout.LayoutParams(
      ViewGroup.LayoutParams.MATCH_PARENT,
      ViewGroup.LayoutParams.MATCH_PARENT,
      Gravity.CENTER
    )
    content.addView(view, params)
    subtitleView = view
  }

  private fun ensurePlayer(): ExoPlayer {
    val exo = VesperPlayback.ensurePlayer(activity)
    VesperPlayback.ensureSession(activity)
    attachSurface()
    if (playerView?.player !== exo) {
      playerView?.player = exo
    }
    if (playbackListener == null) {
      val listener = object : Player.Listener {
        override fun onPlayerError(error: PlaybackException) {
          lastError = "${error.errorCodeName}: ${error.message ?: "playback error"}"
        }

        override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) {
          log("media transition id=${mediaItem?.mediaId} reason=$reason")
          // Re-apply preferred audio/subtitle tracks for the new item.
          tracksApplied = false
          VesperPlayback.leveling.onMediaItemTransition()
        }

        override fun onTracksChanged(tracks: androidx.media3.common.Tracks) {
          logTracks("tracks changed applied=$tracksApplied")
          if (!tracksApplied) {
            tracksApplied = true
            applyTrackSelection()
            logTracks("after applyTrackSelection")
          }
        }

        override fun onCues(cueGroup: CueGroup) {
          if (BuildConfig.DEBUG) {
            val text = cueGroup.cues.joinToString(" / ") { it.text?.toString() ?: "" }
            log("cues count=${cueGroup.cues.size} text=${text.take(90)}")
          }
          subtitleView?.setCues(cueGroup.cues)
        }
      }
      playbackListener = listener
      exo.addListener(listener)
      exo.addAnalyticsListener(object : AnalyticsListener {
        override fun onLoadStarted(
          eventTime: AnalyticsListener.EventTime,
          loadEventInfo: LoadEventInfo,
          mediaLoadData: MediaLoadData
        ) {
          if (!BuildConfig.DEBUG) return
          val period = eventTime.mediaPeriodId
          val index = if (period != null) eventTime.timeline.getIndexOfPeriod(period.periodUid) else -1
          log("load start item=$index current=${eventTime.currentWindowIndex} pos=${eventTime.currentPlaybackPositionMs} totalBuf=${eventTime.totalBufferedDurationMs} type=${mediaLoadData.dataType}")
        }

        override fun onLoadCompleted(
          eventTime: AnalyticsListener.EventTime,
          loadEventInfo: LoadEventInfo,
          mediaLoadData: MediaLoadData
        ) {
          if (!BuildConfig.DEBUG) return
          val period = eventTime.mediaPeriodId
          val index = if (period != null) eventTime.timeline.getIndexOfPeriod(period.periodUid) else -1
          log("load done item=$index current=${eventTime.currentWindowIndex} pos=${eventTime.currentPlaybackPositionMs} totalBuf=${eventTime.totalBufferedDurationMs} bytes=${loadEventInfo.bytesLoaded}")
        }
      })
    }
    return exo
  }

  private fun makeMediaItem(
    url: String,
    mediaId: String?,
    title: String?,
    subtitle: String?
  ): MediaItem {
    val t = title?.trim()?.takeIf { it.isNotEmpty() } ?: "Vesper"
    val s = subtitle?.trim()?.takeIf { it.isNotEmpty() } ?: "Vesper"
    val metadata = MediaMetadata.Builder()
      .setTitle(t)
      .setDisplayTitle(t)
      .setArtist(s)
      .build()
    val builder = MediaItem.Builder()
      .setUri(url)
      .setMediaMetadata(metadata)
    if (!mediaId.isNullOrEmpty()) builder.setMediaId(mediaId)
    return builder.build()
  }

  private fun log(message: String) {
    if (BuildConfig.DEBUG) Log.d("VesperMedia", message)
  }

  private fun logTracks(prefix: String) {
    val exo = player ?: return
    if (!BuildConfig.DEBUG) return
    val summary = exo.currentTracks.groups.joinToString(" | ") { g ->
      val supported = (0 until g.length).joinToString(",") { i -> if (g.isTrackSupported(i)) "1" else "0" }
      "type=${g.type} len=${g.length} sel=${g.isSelected} supported=$supported id=${g.mediaTrackGroup.id}"
    }
    log("$prefix [$summary]")
  }

  private fun applyTrackSelection() {
    val exo = player ?: return
    val builder = exo.trackSelectionParameters.buildUpon()
    applyTrackType(exo, builder, C.TRACK_TYPE_AUDIO, desiredAudioTrack)
    applyTrackType(exo, builder, C.TRACK_TYPE_TEXT, desiredSubtitleTrack)
    exo.trackSelectionParameters = builder.build()
  }

  private fun applyTrackType(
    exo: ExoPlayer,
    builder: androidx.media3.common.TrackSelectionParameters.Builder,
    type: Int,
    ordinal: Int?
  ) {
    if (ordinal == null) return
    builder.setTrackTypeDisabled(type, ordinal < 0)
    builder.clearOverridesOfType(type)
    if (ordinal < 0) return
    var count = 0
    for (group in exo.currentTracks.groups) {
      if (group.type != type) continue
      count += 1
      if (count == ordinal) {
        // Only override when the device actually reports a decoder for this
        // track. Forcing an unsupported codec (e.g. EAC3 on devices without an
        // EAC3 decoder) makes ExoPlayer fail with DECODER_INIT_FAILED.
        var trackIndex = -1
        for (i in 0 until group.length) {
          if (group.isTrackSupported(i)) {
            trackIndex = i
            break
          }
        }
        log("applyTrackType type=$type ordinal=$ordinal trackIndex=$trackIndex")
        if (trackIndex >= 0) {
          builder.addOverride(TrackSelectionOverride(group.mediaTrackGroup, trackIndex))
        }
        return
      }
    }
  }

  private fun onUi(block: () -> Unit) {
    if (activity.isFinishing || activity.isDestroyed) return
    activity.runOnUiThread {
      try {
        block()
      } catch (e: Exception) {
        lastError = e.message ?: e.toString()
      }
    }
  }

  private fun applyVideoBlur(strength: Float) {
    blurStrength = strength.coerceIn(0f, 1f)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
      applyRenderEffect(blurStrength)
    }
  }

  @RequiresApi(Build.VERSION_CODES.S)
  private fun applyRenderEffect(strength: Float) {
    val view = playerView ?: return
    try {
      val radius = strength * maxBlurRadiusPx
      if (radius < 0.5f) {
        view.setRenderEffect(null)
      } else {
        view.setRenderEffect(
          RenderEffect.createBlurEffect(radius, radius, Shader.TileMode.CLAMP)
        )
      }
    } catch (e: Exception) {
      log("blur failed: ${e.message}")
      try {
        view.setRenderEffect(null)
      } catch (_: Exception) {
      }
    }
  }

  private fun animateVideoBlur(target: Float, durationMs: Long) {
    val to = target.coerceIn(0f, 1f)
    blurAnimator?.cancel()
    blurAnimator = null
    val from = blurStrength
    if (durationMs <= 0L || kotlin.math.abs(to - from) <= 0.001f) {
      applyVideoBlur(to)
      return
    }
    val animator = ValueAnimator.ofFloat(from, to)
    animator.duration = durationMs
    animator.interpolator = DecelerateInterpolator(1.6f)
    animator.addUpdateListener { anim ->
      applyVideoBlur((anim.animatedValue as Float).coerceIn(0f, 1f))
    }
    animator.addListener(object : AnimatorListenerAdapter() {
      override fun onAnimationEnd(animation: Animator) {
        if (blurAnimator === animation) {
          blurAnimator = null
          applyVideoBlur(to)
        }
      }
    })
    blurAnimator = animator
    animator.start()
  }

  @Command
  fun setVideoBlur(invoke: Invoke) {
    val args = invoke.parseArgs(BlurArgs::class.java)
    onUi {
      log("setVideoBlur strength=${args.strength} duration=${args.durationMs} sdk=${Build.VERSION.SDK_INT}")
      animateVideoBlur(args.strength, args.durationMs)
      invoke.resolve()
    }
  }

  @Command
  fun load(invoke: Invoke) {
    val args = invoke.parseArgs(LoadArgs::class.java)
    onUi {
      val exo = ensurePlayer()
      attachSubtitleOverlay()
      subtitleView?.setCues(emptyList())
      lastError = null
      tracksApplied = false
      desiredAudioTrack = args.audioTrack
      desiredSubtitleTrack = args.subtitleTrack
      VesperPlayback.onLoad(args.audioOnly)
      muted = false
      exo.volume = volume
      VesperPlayback.ensureSession(activity)
      VesperPlayback.startService(activity)
      val title = args.title?.trim()?.takeIf { it.isNotEmpty() } ?: "Vesper"
      val subtitle = args.subtitle?.trim()?.takeIf { it.isNotEmpty() } ?: "Vesper"
      // Keep the playlist to the current item; Rust primes the following
      // track via setNext() once its stream URL is resolved.
      exo.setMediaItem(makeMediaItem(args.url, args.mediaId, title, subtitle))
      exo.prepare()
      val startMs = args.startPositionTicks.coerceAtLeast(0) / TICKS_PER_MS
      if (startMs > 0) exo.seekTo(startMs)
      exo.playWhenReady = !args.paused
      playerView?.visibility = if (args.audioOnly) View.GONE else View.VISIBLE
      if (!args.audioOnly) animateVideoBlur(1f, 0L)
      invoke.resolve()
    }
  }

  /**
   * Priming the following item in the same ExoPlayer playlist lets Media3
   * transparently pre-buffer (and seamlessly auto-advance to) the next track
   * while the current one keeps playing. Rust observes the switch through the
   * mediaId token reported by status().
   */
  @Command
  fun setNext(invoke: Invoke) {
    val args = invoke.parseArgs(NextArgs::class.java)
    onUi {
      val exo = player
      if (exo != null) {
        val currentIndex = exo.currentMediaItemIndex
        val count = exo.mediaItemCount
        if (currentIndex >= 0 && count > 0) {
          // Drop any stale upcoming item and already played history.
          if (count > currentIndex + 1) exo.removeMediaItems(currentIndex + 1, count)
          if (currentIndex > 0) exo.removeMediaItems(0, currentIndex)
          if (!args.url.isNullOrEmpty() && !args.mediaId.isNullOrEmpty()) {
            exo.addMediaItem(makeMediaItem(args.url!!, args.mediaId, args.title, args.subtitle))
            log("setNext id=${args.mediaId} items=${exo.mediaItemCount} index=${exo.currentMediaItemIndex}")
          }
        }
      }
      invoke.resolve()
    }
  }

  @Command
  fun play(invoke: Invoke) {
    onUi {
      val exo = ensurePlayer()
      VesperPlayback.startService(activity)
      exo.playWhenReady = true
      invoke.resolve()
    }
  }

  @Command
  fun pause(invoke: Invoke) {
    onUi {
      player?.playWhenReady = false
      invoke.resolve()
    }
  }

  @Command
  fun seek(invoke: Invoke) {
    val args = invoke.parseArgs(SeekArgs::class.java)
    onUi {
      val exo = player
      if (exo != null) {
        exo.seekTo(args.positionTicks.coerceAtLeast(0) / TICKS_PER_MS)
      }
      invoke.resolve()
    }
  }

  @Command
  fun stop(invoke: Invoke) {
    onUi {
      val exo = player
      if (exo != null) {
        exo.stop()
        exo.clearMediaItems()
        exo.playWhenReady = false
      }
      lastError = null
      tracksApplied = false
      subtitleView?.setCues(emptyList())
      playerView?.player = player
      animateVideoBlur(0f, 0L)
      VesperPlayback.stopService(activity)
      invoke.resolve()
    }
  }

  @Command
  fun exitApp(invoke: Invoke) {
    onUi {
      VesperPlayback.stopService(activity)
      VesperPlayback.release()
      playbackListener = null
      invoke.resolve()
      activity.finishAndRemoveTask()
    }
  }

  @Command
  fun setImmersive(invoke: Invoke) {
    val args = invoke.parseArgs(ImmersiveArgs::class.java)
    onUi {
      (activity as? MainActivity)?.setPlayerImmersive(args.hidden)
      invoke.resolve()
    }
  }

  @Command
  fun setSystemBars(invoke: Invoke) {
    val args = invoke.parseArgs(SystemBarsArgs::class.java)
    onUi {
      (activity as? MainActivity)?.setStatusBarAppearance(args.color, args.darkIcons)
      invoke.resolve()
    }
  }

  @Command
  fun setVolume(invoke: Invoke) {
    val args = invoke.parseArgs(VolumeArgs::class.java)
    onUi {
      volume = (args.volume / 100.0).toFloat().coerceIn(0f, 1f)
      player?.volume = if (muted) 0f else volume
      invoke.resolve()
    }
  }

  @Command
  fun setMuted(invoke: Invoke) {
    val args = invoke.parseArgs(MutedArgs::class.java)
    onUi {
      muted = args.muted
      player?.volume = if (muted) 0f else volume
      invoke.resolve()
    }
  }

  @Command
  fun setAudioLeveling(invoke: Invoke) {
    val args = invoke.parseArgs(AudioLevelingArgs::class.java)
    onUi {
      val mode = LevelingMode.fromWire(args.mode)
      VesperPlayback.setAudioLeveling(mode)
      log("setAudioLeveling mode=$mode")
      invoke.resolve()
    }
  }

  @Command
  fun setSpeed(invoke: Invoke) {
    val args = invoke.parseArgs(SpeedArgs::class.java)
    onUi {
      player?.setPlaybackSpeed(args.speed.toFloat().coerceIn(0.25f, 4f))
      invoke.resolve()
    }
  }

  @Command
  fun setVideoFill(invoke: Invoke) {
    val args = invoke.parseArgs(FillArgs::class.java)
    onUi {
      // RESIZE_MODE_ZOOM crops overflowing edges while preserving the video
      // aspect ratio (RESIZE_MODE_FILL would stretch the picture).
      playerView?.resizeMode =
        if (args.fill) AspectRatioFrameLayout.RESIZE_MODE_ZOOM
        else AspectRatioFrameLayout.RESIZE_MODE_FIT
      invoke.resolve()
    }
  }

  @Command
  fun setAudioTrack(invoke: Invoke) {
    val args = invoke.parseArgs(TrackArgs::class.java)
    onUi {
      desiredAudioTrack = args.index ?: -1
      log("setAudioTrack index=${desiredAudioTrack}")
      applyTrackSelection()
      invoke.resolve()
    }
  }

  @Command
  fun setSubtitleTrack(invoke: Invoke) {
    val args = invoke.parseArgs(TrackArgs::class.java)
    onUi {
      desiredSubtitleTrack = args.index ?: -1
      log("setSubtitleTrack index=${desiredSubtitleTrack}")
      applyTrackSelection()
      invoke.resolve()
    }
  }

  private fun activeOrdinal(type: Int): Int? {
    val exo = player ?: return null
    var ordinal = 0
    for (group in exo.currentTracks.groups) {
      if (group.type != type) continue
      ordinal += 1
      if (group.isSelected) return ordinal
    }
    return null
  }

  @Command
  fun status(invoke: Invoke) {
    onUi {
      val exo = player
      if (exo == null) {
        invoke.resolveObject(
          mapOf(
            "loaded" to false,
            "idle" to true,
            "paused" to false,
            "buffering" to false,
            "ended" to false,
            "positionTicks" to 0L,
            "durationTicks" to 0L,
            "audioTrack" to null,
            "subtitleTrack" to null,
            "volume" to Math.round(volume * 100f).coerceIn(0, 100),
            "muted" to muted,
            "mediaId" to null,
            "bufferedTicks" to 0L,
            "error" to lastError
          )
        )
        return@onUi
      }
      val durationMs = if (exo.duration == C.TIME_UNSET) 0L else exo.duration.coerceAtLeast(0)
      val positionMs = exo.currentPosition.coerceAtLeast(0)
      val bufferedMs = exo.bufferedPosition.coerceAtLeast(0)
      val hasItem = exo.mediaItemCount > 0
      val state = exo.playbackState
      val loaded = hasItem && (state == Player.STATE_BUFFERING || state == Player.STATE_READY || state == Player.STATE_ENDED)
      val idle = !hasItem || state == Player.STATE_IDLE
      val result = mapOf(
        "loaded" to loaded,
        "idle" to idle,
        "paused" to !exo.playWhenReady,
        "buffering" to (state == Player.STATE_BUFFERING),
        "ended" to (state == Player.STATE_ENDED),
        "positionTicks" to positionMs * TICKS_PER_MS,
        "durationTicks" to durationMs * TICKS_PER_MS,
        "audioTrack" to activeOrdinal(C.TRACK_TYPE_AUDIO),
        "subtitleTrack" to activeOrdinal(C.TRACK_TYPE_TEXT),
        "volume" to Math.round(volume * 100f).coerceIn(0, 100),
        "muted" to muted,
        "mediaId" to exo.currentMediaItem?.mediaId,
        "bufferedTicks" to bufferedMs * TICKS_PER_MS,
        "error" to lastError
      )
      invoke.resolveObject(result)
    }
  }

  override fun onDestroy(activity: AppCompatActivity) {
    super.onDestroy(activity)
    val finishing = activity.isFinishing
    activity.runOnUiThread {
      blurAnimator?.cancel()
      blurAnimator = null
      playbackListener?.let { listener ->
        VesperPlayback.player?.removeListener(listener)
      }
      playbackListener = null
      playerView?.let { view ->
        view.player = null
        (view.parent as? ViewGroup)?.removeView(view)
      }
      playerView = null
      subtitleView?.let { view ->
        (view.parent as? ViewGroup)?.removeView(view)
      }
      subtitleView = null
      if (webViewRef === webView) webViewRef = null
      if (finishing) {
        VesperPlayback.stopService(activity)
        VesperPlayback.release()
      }
    }
  }
}
