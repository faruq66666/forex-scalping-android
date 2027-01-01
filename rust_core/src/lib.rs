pub mod aggregator;
pub mod backtest;
pub mod blackout;
pub mod config;
pub mod engine;
pub mod models;
pub mod oanda;

use std::sync::{Arc, Mutex};

use jni::objects::{JClass, JString};
use jni::sys::jstring;
use jni::JNIEnv;
use once_cell::sync::Lazy;
use tokio::runtime::Runtime;
use tokio::sync::{mpsc, oneshot};

use crate::config::EngineConfig;
use crate::engine::Engine;

struct EngineHandle {
    runtime: Runtime,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

static ENGINE_HANDLE: Lazy<Mutex<Option<EngineHandle>>> = Lazy::new(|| Mutex::new(None));

/// Separated receiver wrapped in Arc<Mutex<...>> so `nativePoll` can non-blockingly `try_recv()`
/// without holding the ENGINE_HANDLE lock (fixes the stub bug in lib.rs + M4).
static SIGNAL_RX: Lazy<Arc<Mutex<Option<mpsc::Receiver<String>>>>> =
    Lazy::new(|| Arc::new(Mutex::new(None)));

/// Pure Rust helper for starting the engine (testable without JVM).
pub fn start_engine(token: String, account_id: String, instrument: String) -> anyhow::Result<()> {
    // Cleanly stop any existing handle first (fixes M1 handle leak).
    stop_engine();

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;

    let (tx, rx) = mpsc::channel::<String>(128);
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let engine = Engine::new(instrument.clone(), EngineConfig::for_instrument(&instrument));

    runtime.spawn(oanda::run_stream_loop(
        token,
        account_id,
        instrument,
        engine,
        tx,
        shutdown_rx,
    ));

    if let Ok(mut rx_guard) = SIGNAL_RX.lock() {
        *rx_guard = Some(rx);
    }
    if let Ok(mut handle_guard) = ENGINE_HANDLE.lock() {
        *handle_guard = Some(EngineHandle {
            runtime,
            shutdown_tx: Some(shutdown_tx),
        });
    }
    Ok(())
}

/// Pure Rust non-blocking poll (fixes the nativePoll stub + M4).
pub fn poll_signal() -> Option<String> {
    let mut rx_guard = SIGNAL_RX.try_lock().ok()?;
    let rx = rx_guard.as_mut()?;
    rx.try_recv().ok()
}

/// Pure Rust stop helper ensuring graceful shutdown and clearing receiver.
pub fn stop_engine() {
    if let Ok(mut handle_guard) = ENGINE_HANDLE.lock() {
        if let Some(mut handle) = handle_guard.take() {
            if let Some(tx) = handle.shutdown_tx.take() {
                let _ = tx.send(());
            }
            handle.runtime.shutdown_background();
        }
    }
    if let Ok(mut rx_guard) = SIGNAL_RX.lock() {
        *rx_guard = None;
    }
}

#[no_mangle]
pub extern "system" fn Java_com_scalping_signal_NativeBridge_nativeStart(
    mut env: JNIEnv,
    _class: JClass,
    token: JString,
    account_id: JString,
    instrument: JString,
) {
    let token_str: String = match env.get_string(&token) {
        Ok(s) => s.into(),
        Err(_) => return,
    };
    let account_str: String = match env.get_string(&account_id) {
        Ok(s) => s.into(),
        Err(_) => return,
    };
    let instrument_str: String = match env.get_string(&instrument) {
        Ok(s) => {
            let v: String = s.into();
            if v.trim().is_empty() {
                "EUR_USD".to_string()
            } else {
                v.trim().to_uppercase()
            }
        }
        Err(_) => "EUR_USD".to_string(),
    };

    let _ = std::panic::catch_unwind(|| {
        let _ = start_engine(token_str, account_str, instrument_str);
    });
}

#[no_mangle]
pub extern "system" fn Java_com_scalping_signal_NativeBridge_nativePoll(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let result = std::panic::catch_unwind(poll_signal).ok().flatten();
    match result {
        Some(json) => match env.new_string(json) {
            Ok(jstr) => jstr.into_raw(),
            Err(_) => std::ptr::null_mut(),
        },
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "system" fn Java_com_scalping_signal_NativeBridge_nativeStop(
    _env: JNIEnv,
    _class: JClass,
) {
    let _ = std::panic::catch_unwind(stop_engine);
}
