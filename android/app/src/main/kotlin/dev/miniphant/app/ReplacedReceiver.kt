package dev.miniphant.app

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** The first thing a new version does: it goes on with what the old one did, and leads back whoever asked for it. */
class ReplacedReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
        val app = context.applicationContext as MiniphantApp
        if (app.habits.updateAsked.value != null) {
            app.habits.updateAsked.value = null
            app.notifier.updated()
        }
        if (app.hubs.machines.value.any { it.active }) {
            HubService.startIfAllowed(app)
            CatchUpJob.schedule(app)
        } else {
            // The old version may have left it scheduled.
            CatchUpJob.cancel(app)
        }
    }
}
