package ru.vesper.client.audio

import androidx.media3.common.C
import androidx.media3.common.audio.AudioProcessor.AudioFormat
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.abs
import kotlin.math.pow
import kotlin.math.sin
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class AudioLevelingTest {
  private val rate = 48000

  private fun rms(samples: FloatArray, from: Int, to: Int): Double {
    var sum = 0.0
    for (i in from until to) sum += samples[i].toDouble() * samples[i]
    return kotlin.math.sqrt(sum / (to - from))
  }

  private fun processDsp(mode: LevelingMode, input: FloatArray): FloatArray {
    val dsp = LevelingDsp()
    dsp.configure(rate, 1)
    dsp.setProfile(mode)
    dsp.resetSignal()
    val out = FloatArray(input.size)
    val src = FloatArray(1)
    val dst = FloatArray(1)
    for (i in input.indices) {
      src[0] = input[i]
      dsp.processFrame(src, dst)
      out[i] = dst[0]
    }
    return out
  }

  @Test
  fun mode_wire_values_match_rust_settings() {
    assertEquals(LevelingMode.OFF, LevelingMode.fromWire("off"))
    assertEquals(LevelingMode.COMFORT, LevelingMode.fromWire("comfort"))
    assertEquals(LevelingMode.NIGHT, LevelingMode.fromWire("night"))
    assertEquals(LevelingMode.OFF, LevelingMode.fromWire("unknown"))
  }

  @Test
  fun dsp_levels_quiet_and_loud_blocks_and_limits_peaks() {
    // 2.5 s quiet tone (-30 dBFS), then 2.5 s loud tone (-2 dBFS), then quiet.
    val quietAmp = 10.0.pow(-30.0 / 20.0)
    val loudAmp = 10.0.pow(-2.0 / 20.0)
    val n = rate * 6
    val input = FloatArray(n)
    for (i in 0 until n) {
      val t = i.toDouble() / rate
      val amp =
        when {
          i < rate * 2 -> quietAmp
          i < rate * 4 -> loudAmp
          else -> quietAmp
        }
      input[i] = (amp * sin(2.0 * Math.PI * 440.0 * t)).toFloat()
    }
    val out = processDsp(LevelingMode.NIGHT, input)
    // Quiet steady part after leveler settles (1-2 s) vs loud steady part (3-4 s).
    val quietOut = 20 * kotlin.math.log10(rms(out, rate, rate * 2) + 1e-12)
    val loudOut = 20 * kotlin.math.log10(rms(out, rate * 3, rate * 4) + 1e-12)
    val quietIn = 20 * kotlin.math.log10(rms(input, rate, rate * 2) + 1e-12)
    val loudIn = 20 * kotlin.math.log10(rms(input, rate * 3, rate * 4) + 1e-12)
    val spreadIn = loudIn - quietIn
    val spreadOut = loudOut - quietOut
    assertTrue("spread must shrink: in=$spreadIn out=$spreadOut", spreadOut < spreadIn - 3.0)
    val ceiling = 10.0.pow(-4.0 / 20.0)
    var peak = 0.0
    for (v in out) peak = maxOf(peak, abs(v.toDouble()))
    assertTrue("peak $peak must stay under limiter ceiling $ceiling", peak <= ceiling + 1e-4)
  }

  @Test
  fun processor_is_bit_exact_when_off() {
    val state = AudioLevelingState()
    val processor = LevelingAudioProcessor(state)
    val format = AudioFormat(rate, 2, C.ENCODING_PCM_16BIT)
    assertEquals(format, processor.configure(format))
    processor.flush()
    assertTrue(processor.isActive)

    val frames = 256
    val input =
      ByteBuffer.allocateDirect(frames * 4).order(ByteOrder.nativeOrder())
    for (i in 0 until frames * 2) {
      input.putShort(((i * 137) % 30000 - 15000).toShort())
    }
    input.flip()
    val expected = ByteArray(input.remaining())
    input.duplicate().get(expected)

    processor.queueInput(input)
    val output = processor.getOutput()
    val actual = ByteArray(output.remaining())
    output.get(actual)
    assertEquals(frames * 4, actual.size)
    assertTrue(expected.contentEquals(actual))
  }

  @Test
  fun processor_keeps_frame_count_and_changes_audio_when_engaged() {
    val state = AudioLevelingState()
    state.mode = LevelingMode.NIGHT
    val processor = LevelingAudioProcessor(state)
    val format = AudioFormat(rate, 2, C.ENCODING_PCM_16BIT)
    assertEquals(format, processor.configure(format))
    processor.flush()

    val frames = 4800 // 100 ms of a loud 1 kHz tone
    val input = ByteBuffer.allocateDirect(frames * 4).order(ByteOrder.nativeOrder())
    for (i in 0 until frames) {
      val s = (0.9 * sin(2 * Math.PI * 1000.0 * i / rate) * 32767).toInt().toShort()
      input.putShort(s)
      input.putShort(s)
    }
    input.flip()
    val expectedLen = input.remaining()
    val raw = ByteArray(expectedLen)
    input.duplicate().get(raw)

    processor.queueInput(input)
    val out = processor.getOutput()
    val processed = ByteArray(out.remaining())
    out.get(processed)
    assertEquals(expectedLen, processed.size)
    assertNotEquals(raw.toList(), processed.toList())
  }
}
