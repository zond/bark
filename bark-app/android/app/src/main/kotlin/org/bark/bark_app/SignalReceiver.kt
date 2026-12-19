package org.bark.bark_app

import android.bluetooth.le.BluetoothLeScanner
import android.bluetooth.le.ScanResult
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.PowerManager
import android.os.SystemClock
import io.flutter.embedding.engine.FlutterEngineCache
import io.flutter.plugin.common.MethodChannel

// Receives the reports of the watch (LinkService.watch): the public node
// the app uses as a guest sends its second advertisement with the person's
// bit set, something having come for them there (docs/phone-link.md,
// "Public nodes", The guests' bits). It calls the running Dart session,
// which links to the node unless a link of its own read it lately, under
// a wake lock as WakeReceiver does. Reports come about once a second while
// the bit is up, so it does nothing while a call is out.
class SignalReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.getIntExtra(BluetoothLeScanner.EXTRA_ERROR_CODE, 0) != 0) return
        val engine = FlutterEngineCache.getInstance().get(Engine.ID)
        if (engine == null || !engine.dartExecutor.isExecutingDart) {
            // A process Android started for the report alone: no session
            // to tell, and the scan would start it again at every report.
            LinkService.unwatch(context)
            return
        }
        val device = LinkService.watchedDevice() ?: return
        // The scan's filter on the address is not known to work for a
        // node's random static address everywhere, so it is checked here.
        if (results(intent).none { it.device.address.equals(device, ignoreCase = true) }) return
        val now = SystemClock.elapsedRealtime()
        if (callAt?.let { now - it < WakeReceiver.HOLD_MS } == true) return
        callAt = now
        val lock = context.getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "bark:signal")
        lock.acquire(WakeReceiver.HOLD_MS)
        fun done() {
            callAt = null
            if (lock.isHeld) lock.release()
        }
        MethodChannel(engine.dartExecutor.binaryMessenger, Engine.LINK).invokeMethod(
            "signal",
            device,
            object : MethodChannel.Result {
                override fun success(result: Any?) = done()
                override fun error(code: String, message: String?, details: Any?) = done()
                override fun notImplemented() = done()
            },
        )
    }

    private fun results(intent: Intent): List<ScanResult> =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            intent.getParcelableArrayListExtra(BluetoothLeScanner.EXTRA_LIST_SCAN_RESULT, ScanResult::class.java)
        } else {
            @Suppress("DEPRECATION")
            intent.getParcelableArrayListExtra(BluetoothLeScanner.EXTRA_LIST_SCAN_RESULT)
        } ?: emptyList()

    companion object {
        // When the call to the session that is out was made, on the clock
        // of SystemClock.elapsedRealtime; reports run on the main thread.
        // One unanswered past the wake lock's time no longer holds the
        // next back.
        private var callAt: Long? = null
    }
}
