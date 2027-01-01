package com.scalping.signal

import org.json.JSONObject

/**
 * Explicit JSON contract matching Rust `EngineOutput` (fixes C6 & M5).
 */
sealed class SignalEvent {
    data class Signal(
        val instrument: String,
        val direction: String,
        val tier: String,
        val entry: String,
        val stopLoss: String,
        val takeProfit: String,
        val reason: String,
        val timestamp: String
    ) : SignalEvent()

    data class SetupArmed(
        val instrument: String,
        val bias: String,
        val reason: String,
        val timestamp: String
    ) : SignalEvent()

    data class NoTrade(
        val instrument: String,
        val reason: String,
        val timestamp: String
    ) : SignalEvent()

    data class Error(
        val message: String,
        val timestamp: String
    ) : SignalEvent()

    companion object {
        fun parse(json: String): SignalEvent? {
            return try {
                val obj = JSONObject(json)
                when (obj.optString("type")) {
                    "SIGNAL" -> Signal(
                        instrument = obj.optString("instrument"),
                        direction = obj.optString("direction"),
                        tier = obj.optString("tier"),
                        entry = obj.optString("entry"),
                        stopLoss = obj.optString("stop_loss"),
                        takeProfit = obj.optString("take_profit"),
                        reason = obj.optString("reason"),
                        timestamp = obj.optString("timestamp")
                    )
                    "SETUP_ARMED" -> SetupArmed(
                        instrument = obj.optString("instrument"),
                        bias = obj.optString("bias"),
                        reason = obj.optString("reason"),
                        timestamp = obj.optString("timestamp")
                    )
                    "NO_TRADE" -> NoTrade(
                        instrument = obj.optString("instrument"),
                        reason = obj.optString("reason"),
                        timestamp = obj.optString("timestamp")
                    )
                    "ERROR" -> Error(
                        message = obj.optString("message"),
                        timestamp = obj.optString("timestamp")
                    )
                    else -> null
                }
            } catch (_: Exception) {
                null
            }
        }
    }
}
