use crate::strategies::Strategy;
use crate::signals::engine::Signal;
use crate::streaming::stream_client::AccountUpdate;
use crate::dex::pumpfun::PumpFunState;
use solana_sdk::pubkey::Pubkey;
use async_trait::async_trait;
use std::sync::Arc;
use tokio::sync::RwLock;
use std::collections::HashMap;
use bytemuck::try_from_bytes;
use log::info;
use anyhow::Result;

pub struct PumpMomentumStrategy {
    threshold_sol: f64,
    // Track previous reserves to detect changes
    reserves_history: Arc<RwLock<HashMap<Pubkey, u64>>>,
}

impl PumpMomentumStrategy {
    pub fn new(threshold_sol: f64) -> Self {
        Self {
            threshold_sol,
            reserves_history: Arc::new(RwLock::new(HashMap::new())),
        }
    }
}

#[async_trait]
impl Strategy for PumpMomentumStrategy {
    fn name(&self) -> &str {
        "PumpMomentum"
    }

    async fn process_update(&self, update: &AccountUpdate) -> Result<Option<Signal>> {
        // Fast path: Check data size matches PumpFunState
        if update.data.len() < std::mem::size_of::<PumpFunState>() {
            return Ok(None);
        }

        // Try parsing
        if let Ok(state) = try_from_bytes::<PumpFunState>(&update.data[..std::mem::size_of::<PumpFunState>()]) {
            let pool_id = update.pubkey;
            let mut history = self.reserves_history.write().await;

            let mut signal = None;

            if let Some(prev_sol) = history.get(&pool_id) {
                if state.virtual_sol_reserves > *prev_sol {
                    let inflow_lamports = state.virtual_sol_reserves - *prev_sol;
                    let inflow_sol = inflow_lamports as f64 / 1_000_000_000.0;

                    if inflow_sol >= self.threshold_sol {
                        info!("[{}] Trigger: Inflow {:.2} SOL on {}", self.name(), inflow_sol, pool_id);
                        signal = Some(Signal::AutoSell {
                            mint: pool_id, // PumpFun: Pool ID (Bonding Curve) usually tracks Token implicitly 1:1 in this context
                            inflow_sol,
                        });
                    }
                }
            }

            history.insert(pool_id, state.virtual_sol_reserves);
            return Ok(signal);
        }

        Ok(None)
    }
}
