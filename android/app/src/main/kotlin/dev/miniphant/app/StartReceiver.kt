package dev.miniphant.app

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/**
 * Connects again after the phone restarted and after an update of the app,
 * which Android both lets an app start its service for. A new version also
 * leads back whoever asked for it. An app the user stopped in Android's
 * settings hears of neither.
 */
class StartReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val replaced = intent.action == Intent.ACTION_MY_PACKAGE_REPLACED
        if (!replaced && intent.action != Intent.ACTION_BOOT_COMPLETED) return
        val app = context.applicationContext as MiniphantApp
        if (replaced && app.habits.updateAsked.value != null) {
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
