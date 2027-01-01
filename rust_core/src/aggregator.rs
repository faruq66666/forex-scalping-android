use chrono::{DateTime, TimeZone, Utc};

use crate::models::{Candle, ClosedCandle, Tick, Timeframe};

/// Aggregates incoming ticks into a single timeframe's forming candle.
/// Only emits a ClosedCandle via `take_closed()` when the UTC bucket rolls over.
pub struct CandleAggregator {
    tf: Timeframe,
    current_bucket: Option<i64>,
    forming: Option<Candle>,
    last_closed: Option<ClosedCandle>,
    /// True until the first bucket transition completes, preventing a partial
    /// candle formed mid-bucket after restart from entering the engine.
    first_bucket_partial: bool,
}

impl CandleAggregator {
    pub fn new(tf: Timeframe) -> Self {
        Self {
            tf,
            current_bucket: None,
            forming: None,
            last_closed: None,
            first_bucket_partial: true,
        }
    }

    /// Computes the UTC bucket index for a given timestamp.
    fn bucket_of(&self, ts: DateTime<Utc>) -> i64 {
        ts.timestamp().div_euclid(self.tf.duration_seconds())
    }

    fn bucket_times(&self, bucket: i64) -> (DateTime<Utc>, DateTime<Utc>) {
        let dur = self.tf.duration_seconds();
        let open_sec = bucket * dur;
        let close_sec = open_sec + dur;
        let open_time = Utc.timestamp_opt(open_sec, 0).single().unwrap_or_else(Utc::now);
        let close_time = Utc.timestamp_opt(close_sec, 0).single().unwrap_or_else(Utc::now);
        (open_time, close_time)
    }

    /// Feed a tick into the aggregator.
    /// Returns `Some(ClosedCandle)` if this tick crossed into a new bucket and finalized the previous full candle.
    pub fn on_tick(&mut self, tick: Tick) -> Option<ClosedCandle> {
        let price = tick.mid();
        let bucket = self.bucket_of(tick.timestamp);

        match self.current_bucket {
            None => {
                let (open_time, close_time) = self.bucket_times(bucket);
                self.current_bucket = Some(bucket);
                self.forming = Some(Candle {
                    tf: self.tf,
                    open_time,
                    close_time,
                    open: price,
                    high: price,
                    low: price,
                    close: price,
                    ticks: 1,
                });
                None
            }
            Some(prev_bucket) if bucket == prev_bucket => {
                if let Some(c) = self.forming.as_mut() {
                    if price > c.high {
                        c.high = price;
                    }
                    if price < c.low {
                        c.low = price;
                    }
                    c.close = price;
                    c.ticks += 1;
                }
                None
            }
            Some(prev_bucket) if bucket > prev_bucket => {
                let prev_candle = self.forming.take();
                let (open_time, close_time) = self.bucket_times(bucket);
                self.current_bucket = Some(bucket);
                self.forming = Some(Candle {
                    tf: self.tf,
                    open_time,
                    close_time,
                    open: price,
                    high: price,
                    low: price,
                    close: price,
                    ticks: 1,
                });

                if self.first_bucket_partial {
                    self.first_bucket_partial = false;
                    return None;
                }

                let closed = prev_candle.map(ClosedCandle::new_closed);
                if let Some(ref c) = closed {
                    self.last_closed = Some(c.clone());
                }
                closed
            }
            Some(_) => {
                // Out-of-order late tick from an older bucket: ignore to preserve closed-candle integrity.
                None
            }
        }
    }

    /// Takes the most recently closed candle, clearing the internal slot.
    pub fn take_closed(&mut self) -> Option<ClosedCandle> {
        self.last_closed.take()
    }
}

/// Manages all 4 required timeframes simultaneously (fixes bug C3 where 15M/1H/4H weren't fed).
pub struct MultiTimeframeAggregator {
    pub m5: CandleAggregator,
    pub m15: CandleAggregator,
    pub h1: CandleAggregator,
    pub h4: CandleAggregator,
}

impl Default for MultiTimeframeAggregator {
    fn default() -> Self {
        Self::new()
    }
}

impl MultiTimeframeAggregator {
    pub fn new() -> Self {
        Self {
            m5: CandleAggregator::new(Timeframe::M5),
            m15: CandleAggregator::new(Timeframe::M15),
            h1: CandleAggregator::new(Timeframe::H1),
            h4: CandleAggregator::new(Timeframe::H4),
        }
    }

    /// Feeds a tick to ALL four timeframe aggregators and returns any newly closed candles.
    pub fn on_tick(&mut self, tick: Tick) -> Vec<ClosedCandle> {
        let mut closed = Vec::with_capacity(4);
        if let Some(c) = self.h4.on_tick(tick) {
            closed.push(c);
        }
        if let Some(c) = self.h1.on_tick(tick) {
            closed.push(c);
        }
        if let Some(c) = self.m15.on_tick(tick) {
            closed.push(c);
        }
        if let Some(c) = self.m5.on_tick(tick) {
            closed.push(c);
        }
        closed
    }
}
