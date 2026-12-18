package org.bark.bark_app

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.PowerManager
import io.flutter.embedding.engine.FlutterEngineCache
import io.flutter.plugin.common.MethodChannel

// Receives the alarm the fetch rules asked for (LinkService.wakeIn) and
// calls into the running Dart session, which fetches if a reason is due.
// A broadcast, not a start of the service: the service already runs, and
// Android 12 and later let an app in the background start a foreground
// service only in listed cases, an inexact alarm not among them. Android
// holds the phone awake only while onReceive runs, and the session answers
// later, once its fetch is written to the node: a wake lock of the app's
// covers that, released at the answer.
class WakeReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        // A process started for the alarm alone has no session: nothing
        // to wake. The app starts again as it does without an alarm.
        val engine = FlutterEngineCache.getInstance().get(Engine.ID) ?: return
        if (!engine.dartExecutor.isExecutingDart) return
        val lock = context.getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "bark:fetch")
        lock.acquire(HOLD_MS)
        fun release() {
            if (lock.isHeld) lock.release()
        }
        MethodChannel(engine.dartExecutor.binaryMessenger, Engine.LINK).invokeMethod(
            "wake",
            null,
            object : MethodChannel.Result {
                override fun success(result: Any?) = release()
                override fun error(code: String, message: String?, details: Any?) = release()
                override fun notImplemented() = release()
            },
        )
    }

    companion object {
        // The longest the phone is held awake for a wake: the time a
        // write to the node may take, the Bluetooth ATT transaction
        // timeout of 30 s (Core Specification, Vol 3, Part F, 3.3.3).
        private const val HOLD_MS = 30_000L
    }
}
