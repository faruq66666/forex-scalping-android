use chrono::{Duration, TimeZone, Utc};
use rust_decimal_macros::dec;
use signal_engine::aggregator::MultiTimeframeAggregator;
use signal_engine::config::EngineConfig;
use signal_engine::engine::Engine;
use signal_engine::models::{Candle, ClosedCandle, EngineOutput, Tick, Timeframe};
use signal_engine::poll_signal;

fn make_candle(
    tf: Timeframe,
    open_ts: chrono::DateTime<Utc>,
    open: rust_decimal::Decimal,
    high: rust_decimal::Decimal,
    low: rust_decimal::Decimal,
    close: rust_decimal::Decimal,
) -> ClosedCandle {
    ClosedCandle::new_closed(Candle {
        tf,
        open_time: open_ts,
        close_time: open_ts + Duration::seconds(tf.duration_seconds()),
        open,
        high,
        low,
        close,
        ticks: 10,
    })
}

#[test]
fn test_multi_tf_aggregator_emits_closed_candles() {
    let mut agg = MultiTimeframeAggregator::new();
    let t0 = Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 10).unwrap();
    let t1 = Utc.with_ymd_and_hms(2027, 1, 1, 0, 5, 1).unwrap();
    let t2 = Utc.with_ymd_and_hms(2027, 1, 1, 0, 10, 1).unwrap();

    // First bucket is forming
    assert!(agg
        .on_tick(Tick {
            timestamp: t0,
            bid: dec!(1.1000),
            ask: dec!(1.1002),
        })
        .is_empty());

    // First transition discards the partial startup candle
    assert!(agg
        .on_tick(Tick {
            timestamp: t1,
            bid: dec!(1.1010),
            ask: dec!(1.1012),
        })
        .is_empty());

    // Second transition emits the first full closed 5M candle
    let c2 = agg.on_tick(Tick {
        timestamp: t2,
        bid: dec!(1.1020),
        ask: dec!(1.1022),
    });
    assert_eq!(c2.len(), 1);
    assert_eq!(c2[0].tf(), Timeframe::M5);
    assert_eq!(c2[0].close(), dec!(1.1011));
    assert!(agg.m5.take_closed().is_some());
    assert!(agg.m5.take_closed().is_none());
}

#[test]
fn test_engine_wide_spread_filter() {
    let cfg = EngineConfig {
        warmup_4h: 2,
        warmup_1h: 2,
        warmup_15m: 2,
        warmup_5m: 2,
        max_spread: dec!(0.0003),
        ..EngineConfig::default()
    };
    let mut engine = Engine::new("EUR_USD", cfg);
    let now = Utc::now();
    for tf in [Timeframe::H4, Timeframe::H1, Timeframe::M15, Timeframe::M5] {
        let dur = tf.duration_seconds();
        engine.push_history(make_candle(tf, now - Duration::seconds(dur * 2), dec!(1.1), dec!(1.11), dec!(1.09), dec!(1.105)));
        engine.push_history(make_candle(tf, now - Duration::seconds(dur), dec!(1.105), dec!(1.12), dec!(1.1), dec!(1.115)));
    }
    engine.set_last_spread(dec!(0.0005));
    match engine.evaluate(now) {
        EngineOutput::NoTrade { reason, .. } => assert_eq!(reason, "WIDE_SPREAD"),
        other => panic!("Expected WIDE_SPREAD, got {:?}", other),
    }
}

#[test]
fn test_walk_forward_empty_does_not_pass_live_gate() {
    let report = signal_engine::backtest::run_walk_forward_70_30(
        "EUR_USD",
        &EngineConfig::default(),
        &[],
        dec!(0.0001),
        dec!(0.00005),
    );
    assert!(!report.passed_live_gate);
    assert_eq!(report.out_of_sample.total_trades, 0);
}

#[test]
fn test_config_max_spread_per_instrument() {
    assert_eq!(EngineConfig::for_instrument("EUR_USD").max_spread, dec!(0.0003));
    assert_eq!(EngineConfig::for_instrument("GBP_USD").max_spread, dec!(0.0003));
    assert_eq!(EngineConfig::for_instrument("USD_JPY").max_spread, dec!(0.03));
    assert_eq!(EngineConfig::for_instrument("XAU_USD").max_spread, dec!(0.40));
}

#[test]
fn test_blackout_parse_high_impact_only() {
    let json = r#"[
        {"title":"US NFP","impact":"HIGH","timestamp":"2027-01-01T13:30:00Z"},
        {"title":"Minor Speech","impact":"low","timestamp":"2027-01-01T14:00:00Z"},
        {"title":"CPI Release","impact":"High","timestamp":"2027-01-01T15:30:00Z"}
    ]"#;
    let events = signal_engine::blackout::parse_high_impact_events(json).unwrap();
    assert_eq!(events.len(), 2);
}

#[test]
fn test_engine_warmup_gate_g1() {
    let mut engine = Engine::new("EUR_USD", EngineConfig::default());
    let now = Utc::now();
    let c = make_candle(Timeframe::M5, now - Duration::minutes(5), dec!(1.1), dec!(1.101), dec!(1.099), dec!(1.1005));
    let out = engine.on_closed_candle(c, now).expect("M5 close must evaluate");
    match out {
        EngineOutput::NoTrade { reason, .. } => assert_eq!(reason, "WARMUP"),
        other => panic!("Expected WARMUP, got {:?}", other),
    }
}

#[test]
fn test_engine_stale_data_gate_g2() {
    let cfg = EngineConfig {
        warmup_4h: 2,
        warmup_1h: 2,
        warmup_15m: 2,
        warmup_5m: 2,
        ..EngineConfig::default()
    };
    let mut engine = Engine::new("EUR_USD", cfg);
    let old = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    let now = Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap();

    for tf in [Timeframe::H4, Timeframe::H1, Timeframe::M15, Timeframe::M5] {
        engine.push_history(make_candle(tf, old, dec!(1.1), dec!(1.11), dec!(1.09), dec!(1.105)));
        engine.push_history(make_candle(tf, old + Duration::seconds(tf.duration_seconds()), dec!(1.105), dec!(1.12), dec!(1.1), dec!(1.115)));
    }

    match engine.evaluate(now) {
        EngineOutput::NoTrade { reason, .. } => assert_eq!(reason, "STALE_DATA"),
        other => panic!("Expected STALE_DATA, got {:?}", other),
    }
}

#[test]
fn test_engine_event_blackout_gate_g3() {
    let cfg = EngineConfig {
        warmup_4h: 2,
        warmup_1h: 2,
        warmup_15m: 2,
        warmup_5m: 2,
        ..EngineConfig::default()
    };
    let mut engine = Engine::new("EUR_USD", cfg);
    let now = Utc::now();
    engine.set_blackout_events(vec![now + Duration::minutes(10)]);

    for tf in [Timeframe::H4, Timeframe::H1, Timeframe::M15, Timeframe::M5] {
        let dur = tf.duration_seconds();
        engine.push_history(make_candle(tf, now - Duration::seconds(dur * 2), dec!(1.1), dec!(1.11), dec!(1.09), dec!(1.105)));
        engine.push_history(make_candle(tf, now - Duration::seconds(dur), dec!(1.105), dec!(1.12), dec!(1.1), dec!(1.115)));
    }

    match engine.evaluate(now) {
        EngineOutput::NoTrade { reason, .. } => assert_eq!(reason, "EVENT_BLACKOUT"),
        other => panic!("Expected EVENT_BLACKOUT, got {:?}", other),
    }
}

#[test]
fn test_poll_signal_is_non_blocking_when_stopped() {
    assert!(poll_signal().is_none());
}
