package com.resonance.music.update

import java.util.Calendar
import java.util.TimeZone

/**
 * When the phone asks GitHub whether a newer build of itself exists.
 *
 * The person's request of 2026-12-14: *"add auto-update for the android apk
 * based on polling the github releases once per 4 hours between 8 am and
 * 10pm. And whenever the settings is opened as well. Make sure to properly
 * debounce this."*
 *
 * Three doors lead to a check, and every one goes through [decide] against the
 * same stored time of the last check, so no door can make another one repeat
 * the call:
 *
 * * **The background tick** ([Trigger.SCHEDULED]): WorkManager wakes the app
 *   once an hour ([TICK_MS]); the tick asks GitHub only when the local clock is
 *   inside 08:00–22:00 and the last check is four hours old ([CHECK_INTERVAL_MS],
 *   less [SCHEDULE_SLACK_MS] for a tick that runs a little early). An hourly
 *   tick rather than one alarm per check means nothing has to be re-planned
 *   when a check from Settings moves the clock: the next due tick simply finds
 *   it four hours after *that* one.
 * * **Opening Settings** ([Trigger.SETTINGS_OPENED]): at any hour, the person is
 *   looking — but at most once per [SETTINGS_DEBOUNCE_MS], however often the
 *   screen is opened and closed.
 * * **The "Check now" button** ([Trigger.MANUAL]): only guarded against a
 *   double tap ([MANUAL_DEBOUNCE_MS]).
 *
 * "Never twice at once" is the other half of the debounce and lives in
 * [Updater]: one check runs at a time, and a door knocked while one is running
 * is answered by that one.
 *
 * Every number here is this rebuild's own choice (the original app is updated
 * by the Play Store and has no updater of its own) and is marked `estimated`
 * in `mechanics.json`, group `updates`; see `MECHANICS.md` §72.
 */
object UpdatePolicy {
    /** Four hours between automatic checks, as asked. */
    const val CHECK_INTERVAL_MS: Long = 4L * 60 * 60 * 1000

    /** The first hour automatic checks may run (08:00 local). */
    const val WINDOW_START_HOUR = 8

    /** The hour automatic checks stop (22:00 local, itself outside). */
    const val WINDOW_END_HOUR = 22

    /** Opening Settings asks GitHub at most once per quarter of an hour. */
    const val SETTINGS_DEBOUNCE_MS: Long = 15L * 60 * 1000

    /** "Check now" only refuses a second tap within ten seconds. */
    const val MANUAL_DEBOUNCE_MS: Long = 10L * 1000

    /** How often WorkManager wakes the app to see whether a check is due. Also
     *  how soon an update that was held back (music playing) is tried again. */
    const val TICK_MS: Long = 60L * 60 * 1000

    /** A periodic WorkManager run may come anywhere inside its period, so a
     *  tick a few minutes short of four hours still counts as four hours. */
    const val SCHEDULE_SLACK_MS: Long = 15L * 60 * 1000

    /** How long the music has to have been stopped before the app installs an
     *  update on its own (installing ends the app, and a paused queue with it). */
    const val QUIET_BEFORE_INSTALL_MS: Long = 10L * 60 * 1000

    /** Releases asked for per check:the rolling `dev` build and the tagged
     *  releases are all newest-first, so one short page holds the newest. */
    const val RELEASES_PER_PAGE = 20

    enum class Trigger { SCHEDULED, SETTINGS_OPENED, MANUAL }

    enum class Decision { CHECK, TOO_SOON, OUTSIDE_WINDOW }

    /** Whether [atMs] falls inside 08:00–22:00 on the local clock of [zone]. */
    fun inWindow(atMs: Long, zone: TimeZone): Boolean {
        val c = Calendar.getInstance(zone)
        c.timeInMillis = atMs
        return c.get(Calendar.HOUR_OF_DAY) in WINDOW_START_HOUR until WINDOW_END_HOUR
    }

    /** Whether [trigger] may ask GitHub now, given the last check began at
     *  [lastCheckMs] (0 when none ever ran). A last check stamped in the future
     *  (the clock was moved back) is treated as none, so a wrong clock cannot
     *  block updates for ever. */
    fun decide(trigger: Trigger, nowMs: Long, lastCheckMs: Long, zone: TimeZone): Decision {
        val since = sinceLast(nowMs, lastCheckMs)
        return when (trigger) {
            Trigger.SCHEDULED -> when {
                !inWindow(nowMs, zone) -> Decision.OUTSIDE_WINDOW
                since != null && since < CHECK_INTERVAL_MS - SCHEDULE_SLACK_MS -> Decision.TOO_SOON
                else -> Decision.CHECK
            }
            Trigger.SETTINGS_OPENED ->
                if (since != null && since < SETTINGS_DEBOUNCE_MS) Decision.TOO_SOON else Decision.CHECK
            Trigger.MANUAL ->
                if (since != null && since < MANUAL_DEBOUNCE_MS) Decision.TOO_SOON else Decision.CHECK
        }
    }

    /** When the next automatic check is due: four hours after the last one (or
     *  now, when none ran or the stamp is in the future), moved forward into
     *  the window — to 08:00 that morning, or the next morning after 22:00. */
    fun nextDueAt(nowMs: Long, lastCheckMs: Long, zone: TimeZone): Long {
        val since = sinceLast(nowMs, lastCheckMs)
        val due = if (since == null) nowMs else maxOf(nowMs, lastCheckMs + CHECK_INTERVAL_MS)
        return intoWindow(due, zone)
    }

    /** Whether nothing has played for [QUIET_BEFORE_INSTALL_MS]: an update the
     *  app installs on its own ends the app's process, and with it a paused
     *  queue the person may be about to resume. [lastPlayingMs] is 0 when
     *  nothing played since the process started; a play stamped after [nowMs]
     *  (a clock read before a long download) is a play just now, not none. */
    fun quietEnough(nowMs: Long, playing: Boolean, lastPlayingMs: Long): Boolean {
        if (playing) return false
        if (lastPlayingMs <= 0L) return true
        return nowMs - lastPlayingMs >= QUIET_BEFORE_INSTALL_MS
    }

    /**
     * Whether [trigger] may start installing [version] without a tap on
     * "Install". A version the person turned down at the system's prompt is
     * never offered again on its own (a newer one is). The same version is not
     * tried again sooner than its door's own spacing — four hours for the tick,
     * the Settings debounce for opening Settings — so a prompt the person left
     * unanswered does not come back every hour or every time Settings opens.
     */
    fun mayAutoInstall(
        trigger: Trigger,
        nowMs: Long,
        version: String,
        lastAttemptVersion: String?,
        lastAttemptMs: Long,
        declinedVersion: String?
    ): Boolean {
        if (version == declinedVersion) return false
        if (version != lastAttemptVersion) return true
        val since = sinceLast(nowMs, lastAttemptMs) ?: return true
        val gap = when (trigger) {
            Trigger.SCHEDULED -> CHECK_INTERVAL_MS - SCHEDULE_SLACK_MS
            Trigger.SETTINGS_OPENED -> SETTINGS_DEBOUNCE_MS
            Trigger.MANUAL -> MANUAL_DEBOUNCE_MS
        }
        return since >= gap
    }

    private fun sinceLast(nowMs: Long, lastCheckMs: Long): Long? =
        if (lastCheckMs <= 0L || lastCheckMs > nowMs) null else nowMs - lastCheckMs

    private fun intoWindow(atMs: Long, zone: TimeZone): Long {
        val c = Calendar.getInstance(zone)
        c.timeInMillis = atMs
        val hour = c.get(Calendar.HOUR_OF_DAY)
        if (hour in WINDOW_START_HOUR until WINDOW_END_HOUR) return atMs
        if (hour >= WINDOW_END_HOUR) c.add(Calendar.DAY_OF_YEAR, 1)
        c.set(Calendar.HOUR_OF_DAY, WINDOW_START_HOUR)
        c.set(Calendar.MINUTE, 0)
        c.set(Calendar.SECOND, 0)
        c.set(Calendar.MILLISECOND, 0)
        return c.timeInMillis
    }
}
