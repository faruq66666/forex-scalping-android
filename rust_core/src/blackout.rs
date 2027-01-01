use std::time::Duration;

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Minimal economic calendar event structure for Gate G3 (EVENT_BLACKOUT).
/// Only high-impact events are used to block new signals around news releases.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlackoutEvent {
    pub title: String,
    pub impact: String,
    pub timestamp: DateTime<Utc>,
}

/// Parses a JSON array of `BlackoutEvent` and returns UTC timestamps
/// for events marked as HIGH impact (case-insensitive).
pub fn parse_high_impact_events(json: &str) -> Result<Vec<DateTime<Utc>>> {
    let events: Vec<BlackoutEvent> = serde_json::from_str(json)?;
    Ok(events
        .into_iter()
        .filter(|e| e.impact.eq_ignore_ascii_case("HIGH"))
        .map(|e| e.timestamp)
        .collect())
}

/// Fetches high-impact blackout events from a JSON endpoint.
/// Intended to be called best-effort; callers should keep existing events on failure.
pub async fn fetch_blackout_events(
    client: &reqwest::Client,
    url: &str,
) -> Result<Vec<DateTime<Utc>>> {
    let text = client
        .get(url)
        .timeout(Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    parse_high_impact_events(&text)
}
