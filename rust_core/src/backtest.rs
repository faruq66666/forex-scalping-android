use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use serde::{Deserialize, Serialize};

use crate::config::EngineConfig;
use crate::engine::Engine;
use crate::models::{ClosedCandle, Direction, EngineOutput};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BacktestMetrics {
    pub total_trades: usize,
    pub wins: usize,
    pub losses: usize,
    pub win_rate: Decimal,
    pub expectancy_r: Decimal,
    pub total_r: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WalkForwardReport {
    pub in_sample: BacktestMetrics,
    pub out_of_sample: BacktestMetrics,
    /// Hard rule: system MUST NOT go live if out-of-sample expectancy <= 0.
    pub passed_live_gate: bool,
}

#[derive(Debug, Clone)]
struct OpenTrade {
    direction: Direction,
    entry: Decimal,
    stop_loss: Decimal,
    take_profit: Decimal,
    risk: Decimal,
}

/// Runs a closed-candle-only backtest over a chronological stream of candles
/// with explicit spread and slippage costs (in price units).
pub fn run_backtest(
    instrument: &str,
    config: &EngineConfig,
    candles: &[ClosedCandle],
    spread: Decimal,
    slippage: Decimal,
) -> BacktestMetrics {
    let mut engine = Engine::new(instrument, config.clone());
    engine.set_last_spread(spread);

    let mut open_trade: Option<OpenTrade> = None;
    let mut wins: usize = 0;
    let mut losses: usize = 0;
    let mut total_r = Decimal::ZERO;
    let half_cost = (spread + slippage) / Decimal::TWO;

    for candle in candles {
        // Check exit on open trade first using conservative SL-before-TP ordering.
        if let Some(ref trade) = open_trade {
            let closed_r = match trade.direction {
                Direction::Buy => {
                    if candle.low() <= trade.stop_loss {
                        Some(dec!(-1.0))
                    } else if candle.high() >= trade.take_profit {
                        Some((trade.take_profit - trade.entry) / trade.risk)
                    } else {
                        None
                    }
                }
                Direction::Sell => {
                    if candle.high() >= trade.stop_loss {
                        Some(dec!(-1.0))
                    } else if candle.low() <= trade.take_profit {
                        Some((trade.entry - trade.take_profit) / trade.risk)
                    } else {
                        None
                    }
                }
            };

            if let Some(r) = closed_r {
                if r > Decimal::ZERO {
                    wins += 1;
                } else {
                    losses += 1;
                }
                total_r += r;
                open_trade = None;
            }
        }

        if let Some(output) = engine.on_closed_candle(candle.clone(), candle.close_time()) {
            if open_trade.is_none() {
                if let EngineOutput::Signal {
                    direction,
                    entry,
                    stop_loss,
                    take_profit,
                    ..
                } = output
                {
                    let adj_entry = match direction {
                        Direction::Buy => entry + half_cost,
                        Direction::Sell => entry - half_cost,
                    };
                    let risk = (adj_entry - stop_loss).abs().max(dec!(0.00001));
                    open_trade = Some(OpenTrade {
                        direction,
                        entry: adj_entry,
                        stop_loss,
                        take_profit,
                        risk,
                    });
                }
            }
        }
    }

    let total_trades = wins + losses;
    let (win_rate, expectancy_r) = if total_trades > 0 {
        let tt = Decimal::from(total_trades as u64);
        (Decimal::from(wins as u64) / tt, total_r / tt)
    } else {
        (Decimal::ZERO, Decimal::ZERO)
    };

    BacktestMetrics {
        total_trades,
        wins,
        losses,
        win_rate,
        expectancy_r,
        total_r,
    }
}

/// Executes a strict 70% in-sample / 30% out-of-sample walk-forward validation.
pub fn run_walk_forward_70_30(
    instrument: &str,
    config: &EngineConfig,
    candles: &[ClosedCandle],
    spread: Decimal,
    slippage: Decimal,
) -> WalkForwardReport {
    let split_idx = (candles.len() * 7) / 10;
    let in_sample = run_backtest(instrument, config, &candles[..split_idx], spread, slippage);
    let out_of_sample = run_backtest(instrument, config, &candles[split_idx..], spread, slippage);
    let passed_live_gate = out_of_sample.total_trades > 0 && out_of_sample.expectancy_r > Decimal::ZERO;

    WalkForwardReport {
        in_sample,
        out_of_sample,
        passed_live_gate,
    }
}
