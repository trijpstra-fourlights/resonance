package com.resonance.music.update

import android.content.Context
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import java.util.concurrent.TimeUnit

/**
 * The hourly background tick ([UpdatePolicy.TICK_MS]). It asks GitHub only
 * when [UpdatePolicy.decide] says a check is due — inside 08:00–22:00 and four
 * hours after the last one — and otherwise only installs an update already
 * downloaded and held back by the music. WorkManager keeps the tick across
 * restarts and reboots, and runs it only with a network.
 */
class UpdateWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        Updater.get(applicationContext).tick()
        // A failed check is written on the Settings screen and retried by the
        // next tick; WorkManager's own back-off would only add a second clock.
        return Result.success()
    }
}

object UpdateSchedule {
    private const val WORK = "resonance-update-tick"

    /** Puts the tick in place. Safe to call on every start: `UPDATE` keeps an
     *  existing tick's schedule (it is not pushed back) and only takes a
     *  changed period or constraint. */
    fun ensure(context: Context) {
        runCatching {
            val tick = PeriodicWorkRequestBuilder<UpdateWorker>(UpdatePolicy.TICK_MS, TimeUnit.MILLISECONDS)
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                .build()
            WorkManager.getInstance(context.applicationContext)
                .enqueueUniquePeriodicWork(WORK, ExistingPeriodicWorkPolicy.UPDATE, tick)
        }
    }
}
