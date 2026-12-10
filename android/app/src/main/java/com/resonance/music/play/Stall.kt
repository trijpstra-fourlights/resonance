package com.resonance.music.play

/**
 * The original's own stall rule, on the phone.
 *
 * The desktop copy has had this rule since the report *"no sound — the audio
 * output stopped making progress"*; the phone never had it, which is why a track
 * that reaches the player, stops asking for data and makes no sound reads on a
 * phone as *"stops buffering but nothing plays"* — the buffering arc goes away
 * and nothing takes its place.
 *
 * The numbers are the original's own audio thread: `libusbaudio.so`,
 * `FUN_00105150` @ `0x5150` waits **120 ms** for a completion and lengthens the
 * wait to **500 ms** once **300** buffers have been reaped in the run —
 * `lVar18 = 0x78; if (299 < iVar7) { lVar18 = 500; } if (lVar18 < elapsed_ms) …`.
 * The desktop applies it as: a track that *has started* (`position > 0`) and has
 * then moved no further for **two** windows is stalled; a track that has not
 * started yet is buffering, not stalled. This is the same rule, the same two
 * numbers and the same sentence, so the two copies cannot explain the same
 * silence in two different ways.
 */
object Stall {

    /** `0x78` = 120 ms, then 500 ms — `STALL_WINDOW_MS` in the desktop's
     *  `src/audio.rs`. */
    val WINDOW_MS = longArrayOf(120L, 500L)

    /** How many finished buffers lengthen the window (`299 < iVar7`). */
    const val WINDOW_LONG_AFTER = 300

    /** The window for a run that has finished [reaped] tracks. */
    fun windowMs(reaped: Int): Long =
        if (reaped >= WINDOW_LONG_AFTER) WINDOW_MS[1] else WINDOW_MS[0]

    /**
     * The same sentence the desktop copy prints (`audio::stalled_line`), so the
     * person reads one explanation for one symptom on whichever copy they are
     * holding.
     */
    fun line(): String =
        "no sound — the audio output stopped making progress; press play to try that track again"

    /**
     * True when a track that had started has stopped making progress for two of
     * the original's windows. [sinceMs] is how long the position has stood still.
     */
    fun isStalled(positionMs: Long, lastPositionMs: Long, sinceMs: Long, reaped: Int): Boolean =
        positionMs > 0L && positionMs == lastPositionMs && sinceMs >= windowMs(reaped) * 2
}
