use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use serde::{Deserialize, Serialize};

/// Single source of truth for strategy thresholds.
/// All values MUST be calibrated via walk-forward backtest (70/30 split).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineConfig {
    pub adx_min: Decimal,
    pub adx_tier_a: Decimal,
    pub range_mult: Decimal,
    pub blackout_window_min: i64,
    pub displacement_mult_a: Decimal,
    pub displacement_mult_b: Decimal,
    pub overlap_a: Decimal,
    pub overlap_b: Decimal,
    pub cooldown_min: i64,
    pub corr_threshold: Decimal,
    pub warmup_4h: usize,
    pub warmup_1h: usize,
    pub warmup_15m: usize,
    pub warmup_5m: usize,
    pub stale_4h_sec: i64,
    pub stale_1h_sec: i64,
    pub stale_15m_sec: i64,
    pub stale_5m_sec: i64,
    /// Maximum allowed bid-ask spread in price units (e.g. 0.0003 = 3 pips on EUR_USD).
    pub max_spread: Decimal,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            adx_min: dec!(20.0),
            adx_tier_a: dec!(25.0),
            range_mult: dec!(2.0),
            blackout_window_min: 30,
            displacement_mult_a: dec!(1.5),
            displacement_mult_b: dec!(1.0),
            overlap_a: dec!(0.50),
            overlap_b: dec!(0.30),
            cooldown_min: 30,
            corr_threshold: dec!(0.70),
            warmup_4h: 50,
            warmup_1h: 100,
            warmup_15m: 200,
            warmup_5m: 200,
            stale_4h_sec: 8 * 3600,
            stale_1h_sec: 2 * 3600,
            stale_15m_sec: 30 * 60,
            stale_5m_sec: 10 * 60,
            max_spread: dec!(0.0003),
        }
    }
}

impl EngineConfig {
    /// Returns default config with pair-appropriate `max_spread` (in price units).
    pub fn for_instrument(instrument: &str) -> Self {
        let mut cfg = Self::default();
        let sym = instrument.to_uppercase();
        cfg.max_spread = if sym.contains("JPY") {
            dec!(0.03)
        } else if sym.contains("XAU") {
            dec!(0.40)
        } else {
            dec!(0.0003)
        };
        cfg
    }
}
