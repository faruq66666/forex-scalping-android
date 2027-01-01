use std::collections::VecDeque;

use chrono::{DateTime, Duration, Utc};
use rust_decimal::Decimal;
use rust_decimal_macros::dec;

use crate::config::EngineConfig;
use crate::models::{Bias, ClosedCandle, Direction, EngineOutput, Tier, Timeframe};

const MAX_HISTORY: usize = 300;

/// Deterministic SMC/FVG/POI signal engine.
/// Evaluates ONLY when a closed 5M candle arrives.
pub struct Engine {
    instrument: String,
    config: EngineConfig,
    m5: VecDeque<ClosedCandle>,
    m15: VecDeque<ClosedCandle>,
    h1: VecDeque<ClosedCandle>,
    h4: VecDeque<ClosedCandle>,
    blackout_events: Vec<DateTime<Utc>>,
    last_signal_at: Option<DateTime<Utc>>,
    last_spread: Option<Decimal>,
}

impl Engine {
    pub fn new(instrument: impl Into<String>, config: EngineConfig) -> Self {
        Self {
            instrument: instrument.into(),
            config,
            m5: VecDeque::with_capacity(MAX_HISTORY),
            m15: VecDeque::with_capacity(MAX_HISTORY),
            h1: VecDeque::with_capacity(MAX_HISTORY),
            h4: VecDeque::with_capacity(MAX_HISTORY),
            blackout_events: Vec::new(),
            last_signal_at: None,
            last_spread: None,
        }
    }

    pub fn set_blackout_events(&mut self, events: Vec<DateTime<Utc>>) {
        self.blackout_events = events;
    }

    pub fn set_last_spread(&mut self, spread: Decimal) {
        self.last_spread = Some(spread);
    }

    pub fn push_history(&mut self, candle: ClosedCandle) {
        let buf = match candle.tf() {
            Timeframe::M5 => &mut self.m5,
            Timeframe::M15 => &mut self.m15,
            Timeframe::H1 => &mut self.h1,
            Timeframe::H4 => &mut self.h4,
        };
        if buf.len() >= MAX_HISTORY {
            buf.pop_front();
        }
        buf.push_back(candle);
    }

    /// Feeds a closed candle into the appropriate buffer.
    /// Returns `Some(EngineOutput)` ONLY when a 5M candle closes.
    pub fn on_closed_candle(&mut self, candle: ClosedCandle, now: DateTime<Utc>) -> Option<EngineOutput> {
        let tf = candle.tf();
        self.push_history(candle);
        if tf != Timeframe::M5 {
            return None;
        }
        Some(self.evaluate(now))
    }

    fn no_trade(&self, reason: &str, now: DateTime<Utc>) -> EngineOutput {
        EngineOutput::NoTrade {
            instrument: self.instrument.clone(),
            reason: reason.to_string(),
            timestamp: now,
        }
    }

    pub fn evaluate(&mut self, now: DateTime<Utc>) -> EngineOutput {
        // Gate G1: Warmup
        if self.h4.len() < self.config.warmup_4h
            || self.h1.len() < self.config.warmup_1h
            || self.m15.len() < self.config.warmup_15m
            || self.m5.len() < self.config.warmup_5m
        {
            return self.no_trade("WARMUP", now);
        }

        // Gate G2: Staleness
        let is_stale = |buf: &VecDeque<ClosedCandle>, max_sec: i64| -> bool {
            match buf.back() {
                Some(c) => (now - c.close_time()).num_seconds() > max_sec,
                None => true,
            }
        };
        if is_stale(&self.h4, self.config.stale_4h_sec)
            || is_stale(&self.h1, self.config.stale_1h_sec)
            || is_stale(&self.m15, self.config.stale_15m_sec)
            || is_stale(&self.m5, self.config.stale_5m_sec)
        {
            return self.no_trade("STALE_DATA", now);
        }

        // Gate G3: Event blackout (+/- blackout_window_min)
        let window = Duration::minutes(self.config.blackout_window_min);
        if self
            .blackout_events
            .iter()
            .any(|ev| (now - *ev).abs() <= window)
        {
            return self.no_trade("EVENT_BLACKOUT", now);
        }

        // Cooldown check
        if let Some(last) = self.last_signal_at {
            if (now - last) < Duration::minutes(self.config.cooldown_min) {
                return self.no_trade("COOLDOWN", now);
            }
        }

        // Spread filter (protects 5M SL from widening spreads during rollover/news)
        if let Some(spread) = self.last_spread {
            if spread > self.config.max_spread {
                return self.no_trade("WIDE_SPREAD", now);
            }
        }

        // Gate G4: Regime (Wilder ADX(14) & range vs ATR on 4H)
        let atr_4h = Self::compute_atr(&self.h4, 14);
        let adx_4h = Self::compute_trend_strength_adx(&self.h4, 14);
        let range_20_4h = Self::compute_range(&self.h4, 20);
        if atr_4h <= Decimal::ZERO
            || adx_4h < self.config.adx_min
            || range_20_4h >= atr_4h * self.config.range_mult * dec!(3.0)
        {
            return self.no_trade("RANGING_REGIME", now);
        }

        // Alignment Layer: 4H Bias -> 1H Bias/POI -> 15M MSS -> 5M Rejection
        let bias_4h = Self::compute_bias(&self.h4, 20);
        let bias_1h = Self::compute_bias(&self.h1, 20);

        match (bias_4h, bias_1h) {
            (Bias::Neutral, _) => return self.no_trade("NO_BIAS", now),
            (Bias::Bullish, Bias::Bearish) | (Bias::Bearish, Bias::Bullish) => {
                return self.no_trade("COUNTER_ANCHOR", now);
            }
            _ => {}
        }

        let atr_15m = Self::compute_atr(&self.m15, 14);
        let (mss_dir, displacement_ratio) = Self::detect_mss_15m(&self.m15, atr_15m);
        let last_5m = match self.m5.back() {
            Some(c) => c,
            None => return self.no_trade("STALE_DATA", now),
        };

        let overlap = Self::compute_poi_overlap(&self.h1, last_5m.close());
        let has_rejection_bull = Self::is_bullish_rejection(last_5m);
        let has_rejection_bear = Self::is_bearish_rejection(last_5m);

        let direction = match (bias_4h, bias_1h, mss_dir) {
            (Bias::Bullish, Bias::Bullish, Some(Direction::Buy)) if has_rejection_bull => {
                Direction::Buy
            }
            (Bias::Bearish, Bias::Bearish, Some(Direction::Sell)) if has_rejection_bear => {
                Direction::Sell
            }
            (b, _, _) => {
                return EngineOutput::SetupArmed {
                    instrument: self.instrument.clone(),
                    bias: b,
                    reason: "AWAITING_MSS_OR_REJECTION".to_string(),
                    timestamp: now,
                };
            }
        };

        // Tier quality grading
        let tier = if adx_4h >= self.config.adx_tier_a
            && overlap >= self.config.overlap_a
            && displacement_ratio >= self.config.displacement_mult_a
        {
            Tier::A
        } else if adx_4h >= self.config.adx_min
            && overlap >= self.config.overlap_b
            && displacement_ratio >= self.config.displacement_mult_b
        {
            Tier::B
        } else {
            return self.no_trade("LOW_QUALITY", now);
        };

        let entry = last_5m.close();
        let atr_5m = Self::compute_atr(&self.m5, 14).max(dec!(0.0001));
        let (stop_loss, take_profit) = match direction {
            Direction::Buy => (entry - atr_5m * dec!(1.5), entry + atr_5m * dec!(3.0)),
            Direction::Sell => (entry + atr_5m * dec!(1.5), entry - atr_5m * dec!(3.0)),
        };

        self.last_signal_at = Some(now);
        EngineOutput::Signal {
            instrument: self.instrument.clone(),
            direction,
            tier,
            entry,
            stop_loss,
            take_profit,
            reason: format!(
                "4H+1H {:?} | ADX={} | Disp={}xATR | Overlap={}",
                bias_4h,
                adx_4h.round_dp(1),
                displacement_ratio.round_dp(2),
                overlap.round_dp(2)
            ),
            timestamp: now,
        }
    }

    fn compute_atr(candles: &VecDeque<ClosedCandle>, period: usize) -> Decimal {
        if candles.len() < period + 1 {
            return Decimal::ZERO;
        }
        let start = candles.len() - period;
        let mut sum = Decimal::ZERO;
        for i in start..candles.len() {
            let cur = &candles[i];
            let prev_close = candles[i - 1].close();
            let tr1 = cur.high() - cur.low();
            let tr2 = (cur.high() - prev_close).abs();
            let tr3 = (cur.low() - prev_close).abs();
            sum += tr1.max(tr2).max(tr3);
        }
        sum / Decimal::from(period as u64)
    }

    fn compute_range(candles: &VecDeque<ClosedCandle>, period: usize) -> Decimal {
        if candles.is_empty() {
            return Decimal::ZERO;
        }
        let slice = candles.iter().rev().take(period);
        let mut hi = Decimal::MIN;
        let mut lo = Decimal::MAX;
        for c in slice {
            if c.high() > hi {
                hi = c.high();
            }
            if c.low() < lo {
                lo = c.low();
            }
        }
        hi - lo
    }

    /// Wilder's smoothed ADX(period) in range 0..100.
    /// Falls back to single-window DX if fewer than `2 * period + 1` candles are available.
    fn compute_trend_strength_adx(candles: &VecDeque<ClosedCandle>, period: usize) -> Decimal {
        if candles.len() < period + 1 {
            return Decimal::ZERO;
        }
        let p = Decimal::from(period as u64);
        let p_minus_1 = Decimal::from((period - 1) as u64);

        // Compute TR, +DM, -DM series for all available pairs
        let n = candles.len() - 1;
        let mut trs = Vec::with_capacity(n);
        let mut pdms = Vec::with_capacity(n);
        let mut mdms = Vec::with_capacity(n);

        for i in 1..candles.len() {
            let cur = &candles[i];
            let prev = &candles[i - 1];
            let up = cur.high() - prev.high();
            let down = prev.low() - cur.low();
            let pdm = if up > down && up > Decimal::ZERO { up } else { Decimal::ZERO };
            let mdm = if down > up && down > Decimal::ZERO { down } else { Decimal::ZERO };
            let tr = (cur.high() - cur.low())
                .max((cur.high() - prev.close()).abs())
                .max((cur.low() - prev.close()).abs());
            trs.push(tr);
            pdms.push(pdm);
            mdms.push(mdm);
        }

        // Initial Wilder sums over the first `period` bars
        let mut sm_tr: Decimal = trs[..period].iter().copied().sum();
        let mut sm_pdm: Decimal = pdms[..period].iter().copied().sum();
        let mut sm_mdm: Decimal = mdms[..period].iter().copied().sum();

        let calc_dx = |tr: Decimal, pdm: Decimal, mdm: Decimal| -> Decimal {
            if tr <= Decimal::ZERO {
                return Decimal::ZERO;
            }
            let pdi = (pdm / tr) * dec!(100);
            let mdi = (mdm / tr) * dec!(100);
            let sum = pdi + mdi;
            if sum <= Decimal::ZERO {
                Decimal::ZERO
            } else {
                ((pdi - mdi).abs() / sum) * dec!(100)
            }
        };

        let mut dxs = Vec::with_capacity(n - period + 1);
        dxs.push(calc_dx(sm_tr, sm_pdm, sm_mdm));

        for i in period..n {
            sm_tr = sm_tr - (sm_tr / p) + trs[i];
            sm_pdm = sm_pdm - (sm_pdm / p) + pdms[i];
            sm_mdm = sm_mdm - (sm_mdm / p) + mdms[i];
            dxs.push(calc_dx(sm_tr, sm_pdm, sm_mdm));
        }

        if dxs.len() < period {
            return *dxs.last().unwrap_or(&Decimal::ZERO);
        }

        let mut adx: Decimal = dxs[..period].iter().copied().sum::<Decimal>() / p;
        for dx in &dxs[period..] {
            adx = ((adx * p_minus_1) + *dx) / p;
        }
        adx
    }

    /// Determines higher-timeframe bias from close vs SMA and recent swing midpoint.
    fn compute_bias(candles: &VecDeque<ClosedCandle>, period: usize) -> Bias {
        if candles.len() < period {
            return Bias::Neutral;
        }
        let sum: Decimal = candles.iter().rev().take(period).map(|c| c.close()).sum();
        let sma = sum / Decimal::from(period as u64);
        let last = match candles.back() {
            Some(c) => c.close(),
            None => return Bias::Neutral,
        };
        let threshold = sma * dec!(0.0002);
        if last > sma + threshold {
            Bias::Bullish
        } else if last < sma - threshold {
            Bias::Bearish
        } else {
            Bias::Neutral
        }
    }

    /// Detects 15M Market Structure Shift (MSS) and displacement ratio relative to 15M ATR.
    fn detect_mss_15m(candles: &VecDeque<ClosedCandle>, atr_15m: Decimal) -> (Option<Direction>, Decimal) {
        if candles.len() < 10 || atr_15m <= Decimal::ZERO {
            return (None, Decimal::ZERO);
        }
        let last = &candles[candles.len() - 1];
        let prev_high = candles
            .iter()
            .rev()
            .skip(1)
            .take(8)
            .map(|c| c.high())
            .max()
            .unwrap_or(Decimal::ZERO);
        let prev_low = candles
            .iter()
            .rev()
            .skip(1)
            .take(8)
            .map(|c| c.low())
            .min()
            .unwrap_or(Decimal::ZERO);

        let disp = last.body() / atr_15m;
        if last.close() > prev_high && last.is_bullish() {
            (Some(Direction::Buy), disp)
        } else if last.close() < prev_low && last.is_bearish() {
            (Some(Direction::Sell), disp)
        } else {
            (None, disp)
        }
    }

    /// Checks whether price is inside a recent 1H Fair Value Gap (FVG) / Order Block POI.
    fn compute_poi_overlap(h1: &VecDeque<ClosedCandle>, price: Decimal) -> Decimal {
        if h1.len() < 3 {
            return Decimal::ZERO;
        }
        for i in (2..h1.len()).rev().take(12) {
            let c1 = &h1[i - 2];
            let c3 = &h1[i];
            // Bullish FVG: c3.low > c1.high
            if c3.low() > c1.high() && price >= c1.high() && price <= c3.low() {
                return dec!(0.60);
            }
            // Bearish FVG: c3.high < c1.low
            if c3.high() < c1.low() && price <= c1.low() && price >= c3.high() {
                return dec!(0.60);
            }
        }
        // Fallback: within 1H recent swing band (35% overlap proxy)
        let hi = h1.iter().rev().take(6).map(|c| c.high()).max().unwrap_or(price);
        let lo = h1.iter().rev().take(6).map(|c| c.low()).min().unwrap_or(price);
        if price >= lo && price <= hi {
            dec!(0.35)
        } else {
            Decimal::ZERO
        }
    }

    fn is_bullish_rejection(c: &ClosedCandle) -> bool {
        let range = c.range();
        if range <= Decimal::ZERO {
            return false;
        }
        let body_bottom = c.open().min(c.close());
        let lower_wick = body_bottom - c.low();
        lower_wick >= range * dec!(0.40) && c.close() >= c.low() + range * dec!(0.50)
    }

    fn is_bearish_rejection(c: &ClosedCandle) -> bool {
        let range = c.range();
        if range <= Decimal::ZERO {
            return false;
        }
        let body_top = c.open().max(c.close());
        let upper_wick = c.high() - body_top;
        upper_wick >= range * dec!(0.40) && c.close() <= c.high() - range * dec!(0.50)
    }
}
