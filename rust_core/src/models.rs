use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Timeframe {
    M5,
    M15,
    H1,
    H4,
}

impl Timeframe {
    pub fn duration_seconds(self) -> i64 {
        match self {
            Timeframe::M5 => 5 * 60,
            Timeframe::M15 => 15 * 60,
            Timeframe::H1 => 60 * 60,
            Timeframe::H4 => 4 * 60 * 60,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tick {
    pub timestamp: DateTime<Utc>,
    pub bid: Decimal,
    pub ask: Decimal,
}

impl Tick {
    pub fn mid(&self) -> Decimal {
        (self.bid + self.ask) / Decimal::TWO
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candle {
    pub tf: Timeframe,
    pub open_time: DateTime<Utc>,
    pub close_time: DateTime<Utc>,
    pub open: Decimal,
    pub high: Decimal,
    pub low: Decimal,
    pub close: Decimal,
    pub ticks: u64,
}

/// Newtype enforcing that only finalized (closed) candles enter the engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedCandle(Candle);

impl ClosedCandle {
    pub fn new_closed(candle: Candle) -> Self {
        Self(candle)
    }

    pub fn inner(&self) -> &Candle {
        &self.0
    }

    pub fn tf(&self) -> Timeframe {
        self.0.tf
    }

    pub fn open_time(&self) -> DateTime<Utc> {
        self.0.open_time
    }

    pub fn close_time(&self) -> DateTime<Utc> {
        self.0.close_time
    }

    pub fn open(&self) -> Decimal {
        self.0.open
    }

    pub fn high(&self) -> Decimal {
        self.0.high
    }

    pub fn low(&self) -> Decimal {
        self.0.low
    }

    pub fn close(&self) -> Decimal {
        self.0.close
    }

    pub fn is_bullish(&self) -> bool {
        self.0.close > self.0.open
    }

    pub fn is_bearish(&self) -> bool {
        self.0.close < self.0.open
    }

    pub fn range(&self) -> Decimal {
        self.0.high - self.0.low
    }

    pub fn body(&self) -> Decimal {
        (self.0.close - self.0.open).abs()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Bias {
    Bullish,
    Bearish,
    Neutral,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tier {
    A,
    B,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    Buy,
    Sell,
}

/// JSON contract shared with Kotlin Signal.kt parser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EngineOutput {
    Signal {
        instrument: String,
        direction: Direction,
        tier: Tier,
        entry: Decimal,
        stop_loss: Decimal,
        take_profit: Decimal,
        reason: String,
        timestamp: DateTime<Utc>,
    },
    SetupArmed {
        instrument: String,
        bias: Bias,
        reason: String,
        timestamp: DateTime<Utc>,
    },
    NoTrade {
        instrument: String,
        reason: String,
        timestamp: DateTime<Utc>,
    },
    Error {
        message: String,
        timestamp: DateTime<Utc>,
    },
}
