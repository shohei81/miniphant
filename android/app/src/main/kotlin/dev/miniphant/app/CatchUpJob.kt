package dev.miniphant.app

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.mphant_ffi.Status

/** How often Android is asked to let the app catch up; it is the shortest period a job may have. */
private const val PERIOD_MILLIS = 15 * 60 * 1000L

/** How long a catch-up waits for the machines to answer, and then for what they report to be shown. */
private const val CONNECT_MILLIS = 30_000L
private const val SETTLE_MILLIS = 3_000L

/** Whether each of these machines has answered, or will not before the user does something about it. */
val List<MachineState>.settled: Boolean
    get() = none { it.active && (it.status is Status.Connecting || it.status is Status.Retrying) }

/**
 * Lets the app catch up with its machines now and then when [HubService]
 * is not running: Android stopped the process, and did not let the service
 * go back to the foreground when it started it again. A job with network
 * is what Android still runs then, at the latest in the maintenance windows
 * it opens while the phone sleeps. The run reconnects, which makes the
 * machines report what waits, and [Notifier] posts what is new. It also
 * puts the service back in the foreground where Android allows that.
 */
class CatchUpJob : JobService() {
    private var running: Job? = null

    override fun onStartJob(params: JobParameters): Boolean {
        val app = application as MiniphantApp
        running = app.scope.launch {
            HubService.startIfAllowed(app)
            app.hubs.reconnect()
            withTimeoutOrNull(CONNECT_MILLIS) {
                app.hubs.machines.first { it.settled }
            }
            delay(SETTLE_MILLIS)
            jobFinished(params, false)
        }
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean {
        running?.cancel()
        return false
    }

    companion object {
        private const val ID = 1

        /** Keeps the job scheduled while a machine is [MachineState.active]. Scheduling it again would restart its period. */
        fun schedule(context: Context) {
            val scheduler = context.getSystemService(JobScheduler::class.java)
            if (scheduler.getPendingJob(ID) != null) return
            scheduler.schedule(
                JobInfo.Builder(ID, ComponentName(context, CatchUpJob::class.java))
                    .setPeriodic(PERIOD_MILLIS)
                    .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                    // Also after the phone restarts.
                    .setPersisted(true)
                    .build(),
            )
        }

        fun cancel(context: Context) {
            context.getSystemService(JobScheduler::class.java).cancel(ID)
        }
    }
}
