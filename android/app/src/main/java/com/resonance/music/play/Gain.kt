package com.resonance.music.play

/**
 * The original's own gain rule, which is the one the desktop copy applies too.
 *
 * Read out of the original package's native audio module: `nativeSetGain`
 * (`libusbaudio.so` @ 0x60f4, bytes 0x60f8–0x6114) caps the gain at 1.0 and
 * floors it at 0.0 — `fmaxnm` against a zeroed register, then `fcsel` against
 * 1.0. Because `fmaxnm` is the *number* max, a gain that is not a number (NaN)
 * lands on the floor rather than passing through to the sound card, which is
 * what a plain clamp would do. `nativeInit` (@ 0x49cc) allocates the pipeline
 * with its gain already 0x3f800000 = 1.0, so a fresh player starts at full
 * gain.
 *
 * The desktop copy states the same three values (`src/audio.rs`: `GAIN_MIN`,
 * `GAIN_MAX`, `GAIN_DEFAULT`, rule in `gain_rule`), and this file keeps them
 * identical on purpose: the same rule, the same numbers, both copies.
 */
object Gain {
    /** The floor (`nativeSetGain`, 0x60f8). */
    const val MIN = 0f

    /** The ceiling (`nativeSetGain`, `fcsel` against 1.0). */
    const val MAX = 1f

    /** What the pipeline is allocated with (`nativeInit` @ 0x49cc). */
    const val DEFAULT = 1f

    /**
     * The rule itself: the number-max against the floor, then the ceiling — so
     * a NaN lands on [MIN] exactly as the module's `fmaxnm` would, instead of
     * being passed through by `coerceIn`.
     */
    fun apply(v: Float): Float = maxNum(v, MIN).coerceAtMost(MAX)

    /** IEEE-754 maxNum, the operation `fmaxnm` computes: a NaN is not a number
     *  here, so the other operand is the answer. */
    private fun maxNum(a: Float, b: Float): Float =
        if (a.isNaN()) b else if (b.isNaN()) a else maxOf(a, b)
}
