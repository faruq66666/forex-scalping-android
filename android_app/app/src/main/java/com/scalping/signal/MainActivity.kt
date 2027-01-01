package com.scalping.signal

import android.Manifest
import android.annotation.SuppressLint
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

class MainActivity : ComponentActivity() {

    private val notificationPermissionLauncher =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { _ -> }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        // Fixes M6: request POST_NOTIFICATIONS runtime permission on Android 13+
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            notificationPermissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
        }

        setContent {
            MaterialTheme {
                Surface(modifier = Modifier.fillMaxSize()) {
                    var token by remember { mutableStateOf("") }
                    var accountId by remember { mutableStateOf("") }
                    var status by remember {
                        mutableStateOf(
                            if (NativeBridge.isLibraryLoaded) "Engine ready" else "libsignal_engine.so not loaded"
                        )
                    }

                    Column(
                        modifier = Modifier
                            .fillMaxSize()
                            .padding(20.dp),
                        verticalArrangement = Arrangement.spacedBy(12.dp)
                    ) {
                        Text(
                            text = "Forex Scalping Signal",
                            style = MaterialTheme.typography.headlineSmall
                        )
                        Text(text = "Status: $status")

                        OutlinedTextField(
                            value = accountId,
                            onValueChange = { accountId = it },
                            label = { Text("OANDA Practice Account ID") },
                            modifier = Modifier.fillMaxWidth()
                        )

                        OutlinedTextField(
                            value = token,
                            onValueChange = { token = it },
                            label = { Text("OANDA API Token") },
                            modifier = Modifier.fillMaxWidth()
                        )

                        Spacer(modifier = Modifier.height(4.dp))

                        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            Button(onClick = {
                                requestBatteryExemption()
                                val intent = Intent(this@MainActivity, SignalService::class.java).apply {
                                    putExtra(SignalService.EXTRA_TOKEN, token.trim())
                                    putExtra(SignalService.EXTRA_ACCOUNT, accountId.trim())
                                }
                                startForegroundService(intent)
                                status = "Service started"
                            }) {
                                Text("Start Live")
                            }

                            Button(onClick = {
                                stopService(Intent(this@MainActivity, SignalService::class.java))
                                status = "Service stopped"
                            }) {
                                Text("Stop")
                            }
                        }
                    }
                }
            }
        }
    }

    // Fixes M7: Battery optimization exemption request for reliable background streaming
    @SuppressLint("BatteryLife")
    private fun requestBatteryExemption() {
        val pm = getSystemService(POWER_SERVICE) as PowerManager
        if (!pm.isIgnoringBatteryOptimizations(packageName)) {
            val intent = Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS).apply {
                data = Uri.parse("package:$packageName")
            }
            startActivity(intent)
        }
    }
}
