package com.scalping.signal

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking

class SignalService : Service() {

    companion object {
        const val CHANNEL_ID = "forex_signal_channel"
        const val SERVICE_NOTIF_ID = 1001
        const val EXTRA_TOKEN = "oanda_token"
        const val EXTRA_ACCOUNT = "oanda_account"
        const val EXTRA_INSTRUMENT = "oanda_instrument"

        private val _latestStatus = MutableStateFlow("Idle")
        val latestStatus: StateFlow<String> = _latestStatus.asStateFlow()
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var pollJob: Job? = null

    override fun onCreate() {
        super.onCreate()
        createNotificationChannel()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val token = intent?.getStringExtra(EXTRA_TOKEN).orEmpty()
        val account = intent?.getStringExtra(EXTRA_ACCOUNT).orEmpty()
        val instrument = intent?.getStringExtra(EXTRA_INSTRUMENT).orEmpty().ifBlank { "EUR_USD" }
        val notification = buildStatusNotification("Running $instrument signal engine...")

        // Fixes C4 & C5: ServiceInfo import + API level guard for Android 14 (Q/UPSIDE_DOWN_CAKE).
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(
                SERVICE_NOTIF_ID,
                notification,
                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
            )
        } else {
            startForeground(SERVICE_NOTIF_ID, notification)
        }

        if (NativeBridge.isLibraryLoaded && token.isNotBlank() && account.isNotBlank()) {
            _latestStatus.value = "Starting $instrument (preloading history...)"
            NativeBridge.nativeStart(token, account, instrument)
            startPollingLoop()
        } else {
            _latestStatus.value = "Missing library or OANDA credentials"
        }

        // START_STICKY ensures the OS restarts the service if killed under memory pressure.
        return START_STICKY
    }

    private fun startPollingLoop() {
        pollJob?.cancel()
        pollJob = scope.launch {
            while (isActive) {
                val json = NativeBridge.nativePoll()
                if (json != null) {
                    when (val event = SignalEvent.parse(json)) {
                        is SignalEvent.Signal -> {
                            val summary = "SIGNAL ${event.direction} ${event.instrument} (Tier ${event.tier}) @ ${event.entry} | SL ${event.stopLoss} | TP ${event.takeProfit}"
                            _latestStatus.value = summary
                            postAlert(
                                "Signal ${event.direction} ${event.instrument} (Tier ${event.tier})",
                                "Entry ${event.entry} | SL ${event.stopLoss} | TP ${event.takeProfit} | ${event.reason}"
                            )
                        }
                        is SignalEvent.SetupArmed -> {
                            _latestStatus.value = "SETUP_ARMED ${event.instrument} (${event.bias}) - ${event.reason}"
                        }
                        is SignalEvent.NoTrade -> {
                            _latestStatus.value = "NO_TRADE ${event.instrument}: ${event.reason}"
                        }
                        is SignalEvent.Error -> {
                            _latestStatus.value = "ERROR: ${event.message}"
                            postAlert("Engine Warning", event.message)
                        }
                        null -> Unit
                    }
                }
                delay(1000)
            }
        }
    }

    private fun createNotificationChannel() {
        val channel = NotificationChannel(
            CHANNEL_ID,
            "Forex Scalping Signals",
            NotificationManager.IMPORTANCE_HIGH
        )
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(channel)
    }

    private fun buildStatusNotification(text: String): Notification {
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setContentTitle("Forex Signal Engine")
            .setContentText(text)
            .setSmallIcon(android.R.drawable.ic_dialog_info)
            .setOngoing(true)
            .build()
    }

    private fun postAlert(title: String, body: String) {
        val manager = getSystemService(NotificationManager::class.java)
        val notif = NotificationCompat.Builder(this, CHANNEL_ID)
            .setContentTitle(title)
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setSmallIcon(android.R.drawable.ic_dialog_alert)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .build()
        manager.notify((System.currentTimeMillis() and 0x7FFFFFFF).toInt(), notif)
    }

    override fun onDestroy() {
        if (NativeBridge.isLibraryLoaded) {
            NativeBridge.nativeStop()
        }
        // Fixes minor bug: join pollJob before cancelling scope.
        runBlocking {
            pollJob?.cancel()
            pollJob?.join()
        }
        scope.cancel()
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null
}
