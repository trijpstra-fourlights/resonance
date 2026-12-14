package com.resonance.music

import com.resonance.music.update.UpdatePolicy
import com.resonance.music.update.UpdatePolicy.Decision
import com.resonance.music.update.UpdatePolicy.Trigger
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Calendar
import java.util.TimeZone

/**
 * When the phone asks GitHub whether a newer build exists: every four hours,
 * only between 08:00 and 22:00 local time, and when the Settings screen opens —
 * never more than once per quarter of an hour however often it is opened, and
 * never twice at once. These are the rules the hourly background tick and the
 * Settings screen both go through (`update/UpdatePolicy.kt`).
 *
 * Pure JVM: no device, no network, no clock but the one passed in.
 */
class UpdatePolicyTest {

    private val amsterdam: TimeZone = TimeZone.getTimeZone("Europe/Amsterdam")

    /** 2026-12-14 at [hour]:[minute] in Amsterdam, as epoch milliseconds. */
    private fun at(hour: Int, minute: Int = 0, day: Int = 14, month: Int = Calendar.DECEMBER): Long {
        val c = Calendar.getInstance(amsterdam)
        c.clear()
        c.set(2026, month, day, hour, minute, 0)
        return c.timeInMillis
    }

    private val minute = 60_000L
    private val hour = 60 * minute

    // ── the window ───────────────────────────────────────────────────────────

    @Test
    fun the_window_is_eight_in_the_morning_to_ten_at_night() {
        assertFalse(UpdatePolicy.inWindow(at(7, 59), amsterdam))
        assertTrue(UpdatePolicy.inWindow(at(8, 0), amsterdam))
        assertTrue(UpdatePolicy.inWindow(at(13, 30), amsterdam))
        assertTrue(UpdatePolicy.inWindow(at(21, 59), amsterdam))
        assertFalse("22:00 is already outside", UpdatePolicy.inWindow(at(22, 0), amsterdam))
        assertFalse(UpdatePolicy.inWindow(at(3, 0), amsterdam))
    }

    @Test
    fun the_constants_are_the_ones_asked_for() {
        assertEquals(4 * hour, UpdatePolicy.CHECK_INTERVAL_MS)
        assertEquals(8, UpdatePolicy.WINDOW_START_HOUR)
        assertEquals(22, UpdatePolicy.WINDOW_END_HOUR)
        assertEquals(15 * minute, UpdatePolicy.SETTINGS_DEBOUNCE_MS)
        assertTrue(
            "the tick has to be well under the interval, or checks drift far past four hours",
            UpdatePolicy.TICK_MS <= UpdatePolicy.CHECK_INTERVAL_MS / 4
        )
        assertTrue(
            "the slack only absorbs a tick that runs a little early",
            UpdatePolicy.SCHEDULE_SLACK_MS < UpdatePolicy.TICK_MS
        )
    }

    // ── the background tick ──────────────────────────────────────────────────

    @Test
    fun a_scheduled_check_runs_when_none_ever_ran_inside_the_window() {
        assertEquals(Decision.CHECK, UpdatePolicy.decide(Trigger.SCHEDULED, at(9), 0L, amsterdam))
    }

    @Test
    fun a_scheduled_check_never_runs_outside_the_window() {
        assertEquals(Decision.OUTSIDE_WINDOW, UpdatePolicy.decide(Trigger.SCHEDULED, at(23), 0L, amsterdam))
        assertEquals(Decision.OUTSIDE_WINDOW, UpdatePolicy.decide(Trigger.SCHEDULED, at(7, 59), at(1), amsterdam))
    }

    @Test
    fun a_scheduled_check_waits_four_hours_after_the_last_one() {
        val last = at(9)
        assertEquals(Decision.TOO_SOON, UpdatePolicy.decide(Trigger.SCHEDULED, at(10), last, amsterdam))
        assertEquals(Decision.TOO_SOON, UpdatePolicy.decide(Trigger.SCHEDULED, at(12, 30), last, amsterdam))
        assertEquals(Decision.CHECK, UpdatePolicy.decide(Trigger.SCHEDULED, at(13), last, amsterdam))
        assertEquals(Decision.CHECK, UpdatePolicy.decide(Trigger.SCHEDULED, at(17), last, amsterdam))
    }

    @Test
    fun a_tick_a_little_early_still_counts_as_four_hours() {
        val last = at(9)
        val early = last + UpdatePolicy.CHECK_INTERVAL_MS - UpdatePolicy.SCHEDULE_SLACK_MS
        assertEquals(Decision.CHECK, UpdatePolicy.decide(Trigger.SCHEDULED, early, last, amsterdam))
        assertEquals(Decision.TOO_SOON, UpdatePolicy.decide(Trigger.SCHEDULED, early - minute, last, amsterdam))
    }

    @Test
    fun a_check_from_settings_moves_the_next_scheduled_one_too() {
        // Settings opened at 11:00: the 09:00-based tick at 13:00 is now too soon.
        val fromSettings = at(11)
        assertEquals(Decision.TOO_SOON, UpdatePolicy.decide(Trigger.SCHEDULED, at(13), fromSettings, amsterdam))
        assertEquals(Decision.CHECK, UpdatePolicy.decide(Trigger.SCHEDULED, at(15), fromSettings, amsterdam))
    }

    @Test
    fun a_clock_moved_backwards_does_not_block_checks_for_ever() {
        val lastInTheFuture = at(20, day = 20)
        assertEquals(Decision.CHECK, UpdatePolicy.decide(Trigger.SCHEDULED, at(9), lastInTheFuture, amsterdam))
        assertEquals(Decision.CHECK, UpdatePolicy.decide(Trigger.SETTINGS_OPENED, at(9), lastInTheFuture, amsterdam))
    }

    // ── opening Settings ─────────────────────────────────────────────────────

    @Test
    fun opening_settings_checks_at_any_hour_but_is_debounced() {
        assertEquals(Decision.CHECK, UpdatePolicy.decide(Trigger.SETTINGS_OPENED, at(23, 30), 0L, amsterdam))
        val last = at(10)
        assertEquals(Decision.TOO_SOON, UpdatePolicy.decide(Trigger.SETTINGS_OPENED, at(10, 1), last, amsterdam))
        assertEquals(Decision.TOO_SOON, UpdatePolicy.decide(Trigger.SETTINGS_OPENED, at(10, 14), last, amsterdam))
        assertEquals(Decision.CHECK, UpdatePolicy.decide(Trigger.SETTINGS_OPENED, at(10, 15), last, amsterdam))
    }

    @Test
    fun a_tap_on_check_now_only_guards_against_a_double_tap() {
        val last = at(10)
        assertEquals(Decision.TOO_SOON, UpdatePolicy.decide(Trigger.MANUAL, last + 2_000, last, amsterdam))
        assertEquals(
            Decision.CHECK,
            UpdatePolicy.decide(Trigger.MANUAL, last + UpdatePolicy.MANUAL_DEBOUNCE_MS, last, amsterdam)
        )
        assertEquals(Decision.CHECK, UpdatePolicy.decide(Trigger.MANUAL, at(23), last, amsterdam))
    }

    // ── when the next automatic check is due (shown in Settings) ─────────────

    @Test
    fun the_next_automatic_check_is_four_hours_on_inside_the_window() {
        assertEquals(at(13), UpdatePolicy.nextDueAt(at(9, 5), at(9), amsterdam))
        assertEquals("nothing ever ran: now", at(9, 5), UpdatePolicy.nextDueAt(at(9, 5), 0L, amsterdam))
    }

    @Test
    fun a_check_due_at_night_moves_to_eight_the_next_morning() {
        assertEquals(at(8, day = 15), UpdatePolicy.nextDueAt(at(20), at(19), amsterdam))
        assertEquals(at(8, day = 15), UpdatePolicy.nextDueAt(at(23), 0L, amsterdam))
    }

    @Test
    fun a_check_due_before_eight_moves_to_eight_the_same_morning() {
        assertEquals(at(8), UpdatePolicy.nextDueAt(at(2), at(1), amsterdam))
    }

    @Test
    fun the_window_follows_the_local_clock_across_summer_time() {
        // 2026-03-29: clocks go forward at 02:00 in Amsterdam.
        val night = at(23, day = 28, month = Calendar.MARCH)
        val morning = at(8, day = 29, month = Calendar.MARCH)
        assertEquals(morning, UpdatePolicy.nextDueAt(night, night - hour, amsterdam))
        assertTrue(UpdatePolicy.inWindow(morning, amsterdam))
        assertFalse(UpdatePolicy.inWindow(morning - minute, amsterdam))
    }
    // ── when a downloaded update may install itself ──────────────────────────

    @Test
    fun an_update_installs_itself_only_after_the_music_has_been_quiet_a_while() {
        val now = at(15)
        assertFalse("playing now", UpdatePolicy.quietEnough(now, playing = true, lastPlayingMs = now))
        assertFalse(
            "paused a minute ago: the person may press play again",
            UpdatePolicy.quietEnough(now, playing = false, lastPlayingMs = now - minute)
        )
        assertTrue(
            UpdatePolicy.quietEnough(now, playing = false, lastPlayingMs = now - UpdatePolicy.QUIET_BEFORE_INSTALL_MS)
        )
        assertTrue("nothing played since the app started", UpdatePolicy.quietEnough(now, false, 0L))
        assertFalse(
            "a play stamped after the clock the caller read is a play just now, not none",
            UpdatePolicy.quietEnough(now, playing = false, lastPlayingMs = now + 30_000)
        )
    }

    @Test
    fun a_declined_version_is_never_offered_again_on_its_own() {
        for (t in Trigger.values()) {
            assertFalse(
                t.name,
                UpdatePolicy.mayAutoInstall(t, at(15), "1.32.4", lastAttemptVersion = null, lastAttemptMs = 0L, declinedVersion = "1.32.4")
            )
        }
        assertTrue(
            "a newer one is",
            UpdatePolicy.mayAutoInstall(Trigger.SCHEDULED, at(15), "1.32.5", null, 0L, declinedVersion = "1.32.4")
        )
    }

    @Test
    fun an_unanswered_prompt_is_not_repeated_every_tick() {
        val first = at(10)
        // the tick: once per four hours for the same version
        assertFalse(UpdatePolicy.mayAutoInstall(Trigger.SCHEDULED, at(11), "1.32.4", "1.32.4", first, null))
        assertTrue(UpdatePolicy.mayAutoInstall(Trigger.SCHEDULED, at(14), "1.32.4", "1.32.4", first, null))
        // a new version is tried at once
        assertTrue(UpdatePolicy.mayAutoInstall(Trigger.SCHEDULED, at(11), "1.32.5", "1.32.4", first, null))
        // opening Settings: the person is there, but not once per opening
        assertFalse(UpdatePolicy.mayAutoInstall(Trigger.SETTINGS_OPENED, at(10, 5), "1.32.4", "1.32.4", first, null))
        assertTrue(UpdatePolicy.mayAutoInstall(Trigger.SETTINGS_OPENED, at(10, 15), "1.32.4", "1.32.4", first, null))
        // a stamp in the future (clock moved back) does not block it
        assertTrue(UpdatePolicy.mayAutoInstall(Trigger.SCHEDULED, at(9), "1.32.4", "1.32.4", at(20), null))
    }
}
