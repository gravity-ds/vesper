package ru.vesper.client.audio

import androidx.media3.common.C
import androidx.media3.common.audio.AudioProcessor.AudioFormat
import androidx.media3.common.audio.BaseAudioProcessor
import androidx.media3.common.util.UnstableApi
import java.nio.ByteBuffer
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * Media3/ExoPlayer PCM audio processor for Vesper's night mode.
 *
 * The processor is always installed on the audio sink and stays bit-exact when
 * the mode is Off (raw bytes are copied without decoding). Enabling a leveling
 * mode fades in the DSP over ~30 ms; switching back fades out and returns to
 * the exact bypass path. Music playback is not routed through the processor
 * mode (the Rust side keeps audio-only playback at Off).
 *
 * Supported encodings: 16-bit PCM and 32-bit float PCM. Other formats keep the
 * normal ExoPlayer path (the processor reports itself inactive).
 */
@UnstableApi
class LevelingAudioProcessor(private val state: AudioLevelingState) : BaseAudioProcessor() {
  private val dsp = LevelingDsp()
  private var sampleRate = 48000
  private var channels = 2
  private var floatPcm = false
  private var rawFrame = FloatArray(2)
  private var wetFrame = FloatArray(2)
  private var processing = false
  private var mix = 0f
  private var lastEpoch = Long.MIN_VALUE

  override fun onConfigure(inputAudioFormat: AudioFormat): AudioFormat {
    val encoding = inputAudioFormat.encoding
    if (encoding != C.ENCODING_PCM_16BIT && encoding != C.ENCODING_PCM_FLOAT) {
      return AudioFormat.NOT_SET
    }
    if (inputAudioFormat.channelCount !in 1..8) {
      return AudioFormat.NOT_SET
    }
    sampleRate = inputAudioFormat.sampleRate
    channels = inputAudioFormat.channelCount
    floatPcm = encoding == C.ENCODING_PCM_FLOAT
    rawFrame = FloatArray(channels)
    wetFrame = FloatArray(channels)
    dsp.configure(sampleRate, channels)
    resetRuntime()
    return inputAudioFormat
  }

  override fun onFlush() {
    resetRuntime()
  }

  override fun onReset() {
    processing = false
    mix = 0f
    lastEpoch = Long.MIN_VALUE
  }

  private fun resetRuntime() {
    dsp.resetSignal()
    lastEpoch = state.currentEpoch()
    val mode = state.mode
    if (mode != LevelingMode.OFF) {
      dsp.setProfile(mode)
      processing = true
      mix = 0f
    } else {
      processing = false
      mix = 0f
    }
  }

  override fun queueInput(inputBuffer: ByteBuffer) {
    if (!inputBuffer.hasRemaining()) return
    val bytesPerFrame = channels * if (floatPcm) 4 else 2
    val totalFrames = inputBuffer.remaining() / bytesPerFrame
    if (totalFrames <= 0) return
    val totalBytes = totalFrames * bytesPerFrame

    val mode = state.mode
    val epoch = state.currentEpoch()
    if (epoch != lastEpoch) {
      lastEpoch = epoch
      dsp.resetSignal()
      if (mode != LevelingMode.OFF) {
        dsp.setProfile(mode)
        processing = true
        mix = 0f
      }
    }
    if (mode != LevelingMode.OFF) {
      if (!processing) {
        dsp.setProfile(mode)
        dsp.resetSignal()
        processing = true
        mix = 0f
      } else {
        dsp.setProfile(mode)
      }
    }

    // Fast path: Off and no fade in progress -> exact byte copy.
    if (!processing) {
      val out = replaceOutputBuffer(totalBytes)
      val oldLimit = inputBuffer.limit()
      inputBuffer.limit(inputBuffer.position() + totalBytes)
      out.put(inputBuffer)
      inputBuffer.limit(oldLimit)
      out.flip()
      return
    }

    val out = replaceOutputBuffer(totalBytes)
    val targetMix = if (mode != LevelingMode.OFF) 1f else 0f
    val mixStep = 1f / max(1, (0.03f * sampleRate).toInt())
    var i = 0
    while (i < totalFrames) {
      if (floatPcm) {
        for (c in 0 until channels) rawFrame[c] = inputBuffer.getFloat()
      } else {
        for (c in 0 until channels) rawFrame[c] = inputBuffer.getShort() / 32768f
      }
      dsp.processFrame(rawFrame, wetFrame)
      mix =
        when {
          mix < targetMix -> min(targetMix, mix + mixStep)
          mix > targetMix -> max(targetMix, mix - mixStep)
          else -> mix
        }
      if (mix >= 1f) {
        writeFrame(out, wetFrame)
      } else if (mix <= 0f) {
        writeFrame(out, rawFrame)
      } else {
        for (c in 0 until channels) {
          rawFrame[c] = rawFrame[c] + (wetFrame[c] - rawFrame[c]) * mix
        }
        writeFrame(out, rawFrame)
      }
      i += 1
    }
    out.flip()

    if (mode == LevelingMode.OFF && mix <= 0f) {
      processing = false
      dsp.resetSignal()
    }
  }

  private fun writeFrame(out: ByteBuffer, frame: FloatArray) {
    if (floatPcm) {
      for (c in 0 until channels) out.putFloat(frame[c].coerceIn(-1f, 1f))
    } else {
      for (c in 0 until channels) {
        val sample = (frame[c] * 32767f).roundToInt().coerceIn(-32768, 32767)
        out.putShort(sample.toShort())
      }
    }
  }
}
