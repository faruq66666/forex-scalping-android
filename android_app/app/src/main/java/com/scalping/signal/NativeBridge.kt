package com.scalping.signal

import android.util.Log

object NativeBridge {
    private const val TAG = "NativeBridge"
    var isLibraryLoaded: Boolean = false
        private set

    init {
        try {
            System.loadLibrary("signal_engine")
            isLibraryLoaded = true
        } catch (e: UnsatisfiedLinkError) {
            Log.e(TAG, "Failed to load libsignal_engine.so", e)
            isLibraryLoaded = false
        }
    }

    external fun nativeStart(token: String, accountId: String, instrument: String)
    external fun nativePoll(): String?
    external fun nativeStop()
}
