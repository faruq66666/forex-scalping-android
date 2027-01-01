use std::time::Duration;

use anyhow::Result;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use futures_util::StreamExt;
use rust_decimal::Decimal;
use serde::Deserialize;
use tokio::sync::mpsc;

use crate::aggregator::MultiTimeframeAggregator;
use crate::engine::Engine;
use crate::models::{Candle, ClosedCandle, EngineOutput, Tick, Timeframe};

#[derive(Debug, Deserialize)]
struct OandaStreamLine {
    #[serde(rename = "type")]
    msg_type: String,
    time: Option<DateTime<Utc>>,
    bids: Option<Vec<OandaPrice>>,
    asks: Option<Vec<OandaPrice>>,
}

#[derive(Debug, Deserialize)]
struct OandaPrice {
    price: Decimal,
}

#[derive(Debug, Deserialize)]
struct OandaCandlesResponse {
    candles: Vec<OandaCandleItem>,
}

#[derive(Debug, Deserialize)]
struct OandaCandleItem {
    complete: bool,
    time: DateTime<Utc>,
    mid: OandaOhlc,
}

#[derive(Debug, Deserialize)]
struct OandaOhlc {
    o: Decimal,
    h: Decimal,
    l: Decimal,
    c: Decimal,
}

/// Preloads historical closed candles from OANDA v20 Practice REST API
/// so Gate G1 (WARMUP) passes in seconds instead of waiting ~8 days.
pub async fn preload_history(
    client: &reqwest::Client,
    token: &str,
    instrument: &str,
    engine: &mut Engine,
) -> Result<()> {
    let specs = [
        (Timeframe::H4, "H4", 60),
        (Timeframe::H1, "H1", 120),
        (Timeframe::M15, "M15", 220),
        (Timeframe::M5, "M5", 220),
    ];

    for (tf, granularity, count) in specs {
        let url = format!(
            "https://api-fxpractice.oanda.com/v3/instruments/{}/candles?granularity={}&count={}&price=M",
            instrument, granularity, count
        );
        let resp: OandaCandlesResponse = client
            .get(&url)
            .bearer_auth(token)
            .timeout(Duration::from_secs(15))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        let dur = ChronoDuration::seconds(tf.duration_seconds());
        for item in resp.candles.into_iter().filter(|c| c.complete) {
            let candle = Candle {
                tf,
                open_time: item.time,
                close_time: item.time + dur,
                open: item.mid.o,
                high: item.mid.h,
                low: item.mid.l,
                close: item.mid.c,
                ticks: 0,
            };
            engine.push_history(ClosedCandle::new_closed(candle));
        }
    }

    Ok(())
}

/// Runs the OANDA v20 Practice streaming loop with historical preload,
/// exponential backoff reconnect, and error reporting back to Kotlin via `tx`.
pub async fn run_stream_loop(
    token: String,
    account_id: String,
    instrument: String,
    mut engine: Engine,
    tx: mpsc::Sender<String>,
    mut shutdown_rx: tokio::sync::oneshot::Receiver<()>,
) {
    let url = format!(
        "https://stream-fxpractice.oanda.com/v3/accounts/{}/pricing/stream?instruments={}",
        account_id, instrument
    );
    let client = reqwest::Client::new();
    let mut agg = MultiTimeframeAggregator::new();
    let mut backoff_sec: u64 = 1;
    let mut preloaded = false;

    loop {
        if !preloaded {
            match preload_history(&client, &token, &instrument, &mut engine).await {
                Ok(()) => {
                    preloaded = true;
                }
                Err(err) => {
                    let msg = serde_json::to_string(&EngineOutput::Error {
                        message: format!("OANDA preload error (retry in {}s): {}", backoff_sec, err),
                        timestamp: Utc::now(),
                    })
                    .unwrap_or_default();
                    let _ = tx.try_send(msg);
                }
            }
        }

        tokio::select! {
            _ = &mut shutdown_rx => {
                break;
            }
            res = stream_once(&client, &url, &token, &mut agg, &mut engine, &tx) => {
                match res {
                    Ok(()) => {
                        backoff_sec = 1;
                    }
                    Err(err) => {
                        let msg = serde_json::to_string(&EngineOutput::Error {
                            message: format!("OANDA stream error (retry in {}s): {}", backoff_sec, err),
                            timestamp: Utc::now(),
                        }).unwrap_or_default();
                        let _ = tx.try_send(msg);
                    }
                }
            }
        }

        tokio::select! {
            _ = &mut shutdown_rx => break,
            _ = tokio::time::sleep(Duration::from_secs(backoff_sec)) => {}
        }
        backoff_sec = (backoff_sec * 2).min(60);
    }
}

async fn stream_once(
    client: &reqwest::Client,
    url: &str,
    token: &str,
    agg: &mut MultiTimeframeAggregator,
    engine: &mut Engine,
    tx: &mpsc::Sender<String>,
) -> Result<()> {
    let resp = client
        .get(url)
        .bearer_auth(token)
        .timeout(Duration::from_secs(30))
        .send()
        .await?
        .error_for_status()?;

    let mut stream = resp.bytes_stream();
    let mut buffer = String::new();

    while let Some(chunk) = stream.next().await {
        let bytes = chunk?;
        buffer.push_str(&String::from_utf8_lossy(&bytes));

        while let Some(pos) = buffer.find('\n') {
            let line = buffer[..pos].trim().to_string();
            buffer.drain(..=pos);
            if line.is_empty() {
                continue;
            }
            if let Ok(parsed) = serde_json::from_str::<OandaStreamLine>(&line) {
                if parsed.msg_type == "PRICE" {
                    if let (Some(ts), Some(bids), Some(asks)) =
                        (parsed.time, parsed.bids, parsed.asks)
                    {
                        if let (Some(b), Some(a)) = (bids.first(), asks.first()) {
                            let tick = Tick {
                                timestamp: ts,
                                bid: b.price,
                                ask: a.price,
                            };
                            engine.set_last_spread((tick.ask - tick.bid).max(Decimal::ZERO));
                            for closed in agg.on_tick(tick) {
                                if let Some(output) = engine.on_closed_candle(closed, Utc::now()) {
                                    if let Ok(json) = serde_json::to_string(&output) {
                                        let _ = tx.try_send(json);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(())
}
