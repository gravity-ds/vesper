package ru.vesper.client.audio

import java.util.concurrent.atomic.AtomicLong
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.log10
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToInt
import kotlin.math.tan

/** Night-mode audio leveling presets. Wire values match the Rust `AudioLevelingMode`. */
enum class LevelingMode(val wire: String) {
  OFF("off"),
  COMFORT("comfort"),
  NIGHT("night");

  companion object {
    fun fromWire(value: String?): LevelingMode =
      value?.trim()?.lowercase()?.let { v -> entries.firstOrNull { it.wire == v } } ?: OFF
  }
}

/**
 * Tuning for the causal night-mode chain: fast peak compressor -> slow BS.1770
 * (K-weighted) loudness leveler -> peak limiter.
 *
 * Keep these presets aligned with the desktop mpv chains in
 * `crates/vesper-playback/src/audio_leveling.rs`: comfort is gentler and
 * slower, night reduces peaks harder and lifts dialogue further.
 */
data class LevelingProfile(
  val targetLufs: Float,
  val maxBoostDb: Float,
  val maxCutDb: Float,
  val levelerUpTauSec: Float,
  val levelerDownTauSec: Float,
  val gateLufs: Float,
  val compThresholdDb: Float,
  val compRatio: Float,
  val compKneeDb: Float,
  val compAttackSec: Float,
  val compReleaseSec: Float,
  val limiterCeilingDb: Float,
  val limiterReleaseSec: Float,
) {
  companion object {
    val COMFORT =
      LevelingProfile(
        targetLufs = -26f,
        maxBoostDb = 6f,
        maxCutDb = 6f,
        levelerUpTauSec = 2.5f,
        levelerDownTauSec = 1.5f,
        gateLufs = -55f,
        compThresholdDb = -16f,
        compRatio = 3.5f,
        compKneeDb = 6f,
        compAttackSec = 0.025f,
        compReleaseSec = 0.30f,
        limiterCeilingDb = -2f,
        limiterReleaseSec = 0.10f,
      )

    val NIGHT =
      LevelingProfile(
        targetLufs = -24f,
        maxBoostDb = 9f,
        maxCutDb = 10f,
        levelerUpTauSec = 1.5f,
        levelerDownTauSec = 0.9f,
        gateLufs = -55f,
        compThresholdDb = -18f,
        compRatio = 12f,
        compKneeDb = 6f,
        compAttackSec = 0.015f,
        compReleaseSec = 0.30f,
        limiterCeilingDb = -4f,
        limiterReleaseSec = 0.08f,
      )

    fun of(mode: LevelingMode): LevelingProfile? =
      when (mode) {
        LevelingMode.OFF -> null
        LevelingMode.COMFORT -> COMFORT
        LevelingMode.NIGHT -> NIGHT
      }
  }
}

/** Shared between the UI/plugin commands and the audio thread (lock-free state). */
class AudioLevelingState {
  @Volatile var mode: LevelingMode = LevelingMode.OFF

  private val epoch = AtomicLong(0L)

  fun onMediaItemTransition() {
    epoch.incrementAndGet()
  }

  internal fun currentEpoch(): Long = epoch.get()
}

/**
 * Pure Kotlin DSP (no Android dependencies) so it can be unit-tested on the
 * JVM. The processor calls [processFrame] on the audio thread; all buffers and
 * state are allocated in [configure] / reused, never per frame.
 */
class LevelingDsp {
  private var sampleRate = 48000
  private var channels = 2
  private var configured = false

  private var profile: LevelingProfile = LevelingProfile.COMFORT
  private var hasProfile = false

  // Compressor envelope and gain.
  private var compAttackCoef = 0.0
  private var compReleaseCoef = 0.0
  private var compEnv = 0.0
  private var compGainLin = 1.0

  // BS.1770 K-weighting filter state per channel (shelf then RLB high-pass).
  private var shelfB0 = 1.0
  private var shelfB1 = 0.0
  private var shelfB2 = 0.0
  private var shelfA1 = 0.0
  private var shelfA2 = 0.0
  private var hpA1 = 0.0
  private var hpA2 = 0.0
  private var shelfS1 = DoubleArray(2)
  private var shelfS2 = DoubleArray(2)
  private var hpS1 = DoubleArray(2)
  private var hpS2 = DoubleArray(2)
  private var weights = DoubleArray(2) { 1.0 }

  // Momentary loudness (400 ms = four 100 ms hops).
  private var hopFrames = 4800
  private var hopCount = 0
  private var hopFilled = 0
  private var hopEnergy = 0.0
  private val energyRing = DoubleArray(4)
  private var ringIndex = 0
  private var ringSum = 0.0

  // Leveler gain in dB.
  private var levelUpCoef = 0.001
  private var levelDownCoef = 0.001
  private var levelGainDb = 0.0
  private var targetGainDb = 0.0

  // Limiter.
  private var ceilingLin = 0.794
  private var limiterReleaseCoef = 0.01
  private var limiterGain = 1.0

  fun configure(sampleRate: Int, channels: Int) {
    require(sampleRate in 8000..384000) { "unsupported sample rate $sampleRate" }
    require(channels in 1..8) { "unsupported channel count $channels" }
    this.sampleRate = sampleRate
    this.channels = channels
    shelfS1 = DoubleArray(channels)
    shelfS2 = DoubleArray(channels)
    hpS1 = DoubleArray(channels)
    hpS2 = DoubleArray(channels)
    weights =
      DoubleArray(channels) { c ->
        if (channels == 6 || channels == 8) {
          when {
            c == 3 -> 0.0 // LFE is excluded from BS.1770 loudness
            c >= 4 -> 1.41 // surrounds
            else -> 1.0
          }
        } else {
          1.0
        }
      }
    computeKWeighting()
    hopFrames = max(1, (sampleRate * 0.1f).roundToInt())
    configured = true
    hasProfile = false
    applyProfile(profile, resetFilters = true)
  }

  private fun computeKWeighting() {
    // De Man's sample-rate-derived form of the ITU-R BS.1770 shelf + RLB filters.
    var k = tan(PI * 1681.974450955533 / sampleRate)
    val vh = 10.0.pow(3.999843853973347 / 20.0)
    val vb = vh.pow(0.4996667741545416)
    val q = 0.7071752369554196
    val a = 1.0 + k / q + k * k
    shelfB0 = (vh + vb * k / q + k * k) / a
    shelfB1 = 2.0 * (k * k - vh) / a
    shelfB2 = (vh - vb * k / q + k * k) / a
    shelfA1 = 2.0 * (k * k - 1.0) / a
    shelfA2 = (1.0 - k / q + k * k) / a
    k = tan(PI * 38.13547087602444 / sampleRate)
    val qh = 0.5003270373238773
    val ah = 1.0 + k / qh + k * k
    hpA1 = 2.0 * (k * k - 1.0) / ah
    hpA2 = (1.0 - k / qh + k * k) / ah
  }

  /** Selects the active profile. Initializes filters if the profile is new. */
  fun setProfile(mode: LevelingMode) {
    val next = LevelingProfile.of(mode) ?: return
    if (!hasProfile || next !== profile) {
      profile = next
      applyProfile(next, resetFilters = !hasProfile)
    }
    hasProfile = true
  }

  private fun applyProfile(p: LevelingProfile, resetFilters: Boolean) {
    profile = p
    compAttackCoef = exp(-1.0 / max(1.0, p.compAttackSec.toDouble() * sampleRate))
    compReleaseCoef = exp(-1.0 / max(1.0, p.compReleaseSec.toDouble() * sampleRate))
    levelUpCoef = 1.0 - exp(-1.0 / max(1.0, p.levelerUpTauSec.toDouble() * sampleRate))
    levelDownCoef = 1.0 - exp(-1.0 / max(1.0, p.levelerDownTauSec.toDouble() * sampleRate))
    ceilingLin = 10.0.pow(p.limiterCeilingDb.toDouble() / 20.0)
    limiterReleaseCoef =
      1.0 - exp(-1.0 / max(1.0, p.limiterReleaseSec.toDouble() * sampleRate))
    if (resetFilters) resetSignal()
  }

  /** Clears the signal state (seek / new media item / toggle on). */
  fun resetSignal() {
    compEnv = 0.0
    compGainLin = 1.0
    for (c in 0 until channels) {
      shelfS1[c] = 0.0
      shelfS2[c] = 0.0
      hpS1[c] = 0.0
      hpS2[c] = 0.0
    }
    hopCount = 0
    hopFilled = 0
    hopEnergy = 0.0
    for (i in energyRing.indices) energyRing[i] = 0.0
    ringIndex = 0
    ringSum = 0.0
    levelGainDb = 0.0
    targetGainDb = 0.0
    limiterGain = 1.0
  }

  private fun compressorGainDb(envDb: Double): Double {
    val over = envDb - profile.compThresholdDb
    val knee = profile.compKneeDb.toDouble()
    val slope = 1.0 / profile.compRatio - 1.0 // negative
    return when {
      over <= -knee / 2.0 -> 0.0
      over >= knee / 2.0 -> slope * over
      else -> slope * (over + knee / 2.0) * (over + knee / 2.0) / (2.0 * knee)
    }
  }

  /** Processes one interleaved frame in place into [output] (same length as [input]). */
  fun processFrame(input: FloatArray, output: FloatArray) {
    if (!configured) {
      System.arraycopy(input, 0, output, 0, channels)
      return
    }
    // ---- 1. Fast peak compressor (linked across channels) -------------------
    var peakIn = 0.0
    for (c in 0 until channels) {
      val v = abs(input[c].toDouble())
      if (v > peakIn) peakIn = v
    }
    if (peakIn > compEnv) {
      compEnv = peakIn + (compEnv - peakIn) * compAttackCoef
    } else {
      compEnv = peakIn + (compEnv - peakIn) * compReleaseCoef
    }
    if (compEnv > 1e-7) {
      val envDb = 20.0 * log10(compEnv)
      val grDb = compressorGainDb(envDb)
      compGainLin = 10.0.pow(grDb / 20.0)
    } else {
      compGainLin = 1.0
    }

    // ---- 2. K-weighted momentary loudness + slow leveler --------------------
    var frameEnergy = 0.0
    for (c in 0 until channels) {
      val x = input[c].toDouble() * compGainLin
      // High shelf biquad (transposed direct form II).
      val y1 = shelfB0 * x + shelfS1[c]
      shelfS1[c] = shelfB1 * x - shelfA1 * y1 + shelfS2[c]
      shelfS2[c] = shelfB2 * x - shelfA2 * y1
      // RLB high-pass biquad.
      val y2 = y1 + hpS1[c]
      hpS1[c] = -2.0 * y1 - hpA1 * y2 + hpS2[c]
      hpS2[c] = y1 - hpA2 * y2
      frameEnergy += weights[c] * y2 * y2
    }
    hopEnergy += frameEnergy
    hopCount += 1
    if (hopCount >= hopFrames) {
      ringSum -= energyRing[ringIndex]
      energyRing[ringIndex] = hopEnergy
      ringSum += hopEnergy
      ringIndex = (ringIndex + 1) % 4
      if (hopFilled < 4) hopFilled += 1
      hopEnergy = 0.0
      hopCount = 0
      if (hopFilled >= 4) {
        val meanSquare = ringSum / (4.0 * hopFrames)
        if (meanSquare > 1e-12) {
          val lufs = -0.691 + 10.0 * log10(meanSquare)
          if (lufs > profile.gateLufs) {
            targetGainDb =
              (profile.targetLufs - lufs).toDouble().coerceIn(
                -profile.maxCutDb.toDouble(),
                profile.maxBoostDb.toDouble(),
              )
          }
        }
      }
    }
    val levelCoef = if (targetGainDb > levelGainDb) levelUpCoef else levelDownCoef
    levelGainDb += (targetGainDb - levelGainDb) * levelCoef
    val levelLin = 10.0.pow(levelGainDb / 20.0)

    // ---- 3. Zero-latency feed-forward peak limiter --------------------------
    var peakOut = 0.0
    for (c in 0 until channels) {
      val v = input[c] * compGainLin.toFloat() * levelLin.toFloat()
      output[c] = v
      val a = abs(v.toDouble())
      if (a > peakOut) peakOut = a
    }
    if (peakOut > ceilingLin) {
      limiterGain = min(limiterGain, ceilingLin / peakOut)
    } else if (limiterGain < 1.0) {
      limiterGain += (1.0 - limiterGain) * limiterReleaseCoef
    }
    val lim = limiterGain.toFloat()
    for (c in 0 until channels) {
      output[c] *= lim
    }
  }
}
