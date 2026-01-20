use crate::dex::types::SwapParams;
use crate::streaming::stream_client::AccountUpdate;
use solana_sdk::pubkey::Pubkey;
use tokio::sync::broadcast;
use log::info;

#[derive(Clone, Debug)]
pub enum Signal {
    Opportunity {
        dex: String,
        pool_id: Pubkey,
        confidence: f64,
        params: SwapParams,
        label: String, // e.g. "SOL/USDC" (Optional for display)
    },
    StopLoss {
        mint: Pubkey,
        price: f64,
    },
    AutoSell {
        mint: Pubkey,
        inflow_sol: f64,
    },
    Buyback {
        mint: Pubkey,
        amount_sol: f64,
    },
}

use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use crate::dex::pumpfun::PumpFunState;
use bytemuck::try_from_bytes;

pub struct SignalEngine {
    tx: broadcast::Sender<Signal>,
    last_sol_reserves: Arc<RwLock<HashMap<Pubkey, u64>>>,
    threshold_sol: f64,
}

impl SignalEngine {
    pub fn new(threshold_sol: f64) -> Self {
        let (tx, _) = broadcast::channel(100);
        Self {
            tx,
            last_sol_reserves: Arc::new(RwLock::new(HashMap::new())),
            threshold_sol
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Signal> {
        self.tx.subscribe()
    }

    /// Process an account update and potentially emit signals
    pub async fn process_update(&self, update: AccountUpdate) {
        // Pump.fun detection logic
        if update.data.len() >= std::mem::size_of::<PumpFunState>() {
            if let Ok(state) = try_from_bytes::<PumpFunState>(&update.data[..std::mem::size_of::<PumpFunState>()]) {
                let mut reserves = self.last_sol_reserves.write().await;
                let pool_id = update.pubkey; // Assuming the update is for the pool/bonding curve

                if let Some(prev_sol) = reserves.get(&pool_id) {
                    if state.virtual_sol_reserves > *prev_sol {
                        let inflow_lamports = state.virtual_sol_reserves - *prev_sol;
                        let inflow_sol = inflow_lamports as f64 / 1_000_000_000.0;

                        if inflow_sol >= self.threshold_sol {
                            info!("Threshold Triggered! Inflow: {} SOL on pool {}", inflow_sol, pool_id);
                            let _ = self.tx.send(Signal::AutoSell {
                                mint: pool_id, // In Pump.fun, pool == bonding curve often associated 1:1 with token
                                inflow_sol,
                            });
                        }
                    }
                }

                reserves.insert(pool_id, state.virtual_sol_reserves);
            }
        }

        // info!("SignalEngine processed update for {}", update.account);
    }

    pub fn emit_buyback(&self, mint: Pubkey, amount_sol: f64) {
        let _ = self.tx.send(Signal::Buyback { mint, amount_sol });
    }
}
