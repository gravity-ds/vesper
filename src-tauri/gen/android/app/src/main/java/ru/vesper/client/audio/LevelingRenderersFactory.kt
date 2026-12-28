package ru.vesper.client.audio

import android.content.Context
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.audio.AudioSink
import androidx.media3.exoplayer.audio.DefaultAudioSink

/**
 * Injects [LevelingAudioProcessor] into ExoPlayer's audio sink. The processor
 * is always present so toggling night mode during playback is instant and
 * does not require rebuilding the player; when Off it copies PCM bit-exact.
 */
@UnstableApi
class LevelingRenderersFactory(
  context: Context,
  private val processor: LevelingAudioProcessor,
) : DefaultRenderersFactory(context) {
  override fun buildAudioSink(
    context: Context,
    enableFloatOutput: Boolean,
    enableAudioTrackPlaybackParams: Boolean,
  ): AudioSink {
    return DefaultAudioSink.Builder(context)
      .setEnableFloatOutput(enableFloatOutput)
      .setEnableAudioTrackPlaybackParams(enableAudioTrackPlaybackParams)
      .setAudioProcessors(arrayOf(processor))
      .build()
  }
}
