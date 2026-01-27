use crate::streaming::stream_client::AccountUpdate;
use crate::signals::engine::Signal;
use async_trait::async_trait;
use std::sync::Arc;
use anyhow::Result;

pub mod pump_momentum;
pub mod orca_arbitrage;

#[async_trait]
pub trait Strategy: Send + Sync {
    /// Unique identifier for the strategy
    fn name(&self) -> &str;

    /// Process an incoming account update and optionally return a Signal
    async fn process_update(&self, update: &AccountUpdate) -> Result<Option<Signal>>;
}
