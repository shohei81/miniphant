package dev.miniphant.app

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/**
 * Has [Updates] bring the app to the version of its machines while nobody
 * uses the phone, over a network that is not paid by the byte. An update ends
 * the app, and Google Play Protect may put a question on the screen about a
 * release it has not met yet; neither should happen under someone's fingers.
 */
class UpdateJob : JobService() {
    private var running: Job? = null

    override fun onStartJob(params: JobParameters): Boolean {
        val app = application as MiniphantApp
        running = app.scope.launch { jobFinished(params, app.updates.alone()) }
        return true
    }

    /** The phone is in use again, or left that network. */
    override fun onStopJob(params: JobParameters): Boolean {
        running?.cancel()
        return true
    }

    companion object {
        private const val ID = 2

        fun schedule(context: Context) {
            val scheduler = context.getSystemService(JobScheduler::class.java)
            if (scheduler.getPendingJob(ID) != null) return
            val job = JobInfo.Builder(ID, ComponentName(context, UpdateJob::class.java))
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_UNMETERED)
                .setRequiresDeviceIdle(true)
            scheduler.schedule(job.build())
        }
    }
}
