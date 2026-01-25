use solana_sdk::pubkey::Pubkey;
use crate::config::AppConfig;
use std::collections::HashMap;
use tokio::sync::{RwLock, mpsc};
use std::sync::Arc;
use anyhow::{Result, bail};
use serde::{Serialize, Deserialize};
use tokio::fs;
use crate::risk::checks::PreTradeChecks;
use crate::wallet::manager::WalletManager;
use solana_client::nonblocking::rpc_client::RpcClient;

use log::{info, warn, error};

const STATE_FILE: &str = ".solmm_risk_state.json";

mod serde_pubkey {
    use super::*;
    use serde::{self, Serializer, Deserializer, Deserialize};
    use std::str::FromStr;

    pub fn serialize<S>(pubkey: &Pubkey, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&pubkey.to_string())
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Pubkey, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        Pubkey::from_str(&s).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Position {
    #[serde(with = "serde_pubkey")]
    pub mint: Pubkey,
    pub amount: u64,
    pub value_sol: f64,
}

#[derive(Clone, Serialize, Deserialize)]
struct RiskStateSnapshot {
    positions: Vec<Position>,
    daily_loss_sol: f64,
}

#[derive(Debug)]
pub struct RiskManager {
    config: Arc<AppConfig>,
    // Track current exposure per token - Hot Path Memory
    positions: RwLock<HashMap<Pubkey, Position>>,
    // Track daily loss - Hot Path Memory
    daily_loss_sol: RwLock<f64>,
    // Persist channel
    persistence_tx: mpsc::UnboundedSender<RiskStateSnapshot>,
    pre_trade: PreTradeChecks,
}

impl RiskManager {
    pub async fn new(
        config: Arc<AppConfig>,
        rpc_client: Arc<RpcClient>,
        wallet_manager: Arc<WalletManager>
    ) -> Self {
        let (positions, daily_loss) = Self::load_state().await.unwrap_or_else(|e| {
            warn!("Failed to load risk state (starting fresh): {}", e);
            (HashMap::new(), 0.0)
        });

        let (tx, mut rx) = mpsc::unbounded_channel::<RiskStateSnapshot>();

        // Spawn Background Persistence Task
        tokio::spawn(async move {
            info!("Risk Persistence Service Started");
            while let Some(snapshot) = rx.recv().await {
                // Optimization: Maybe debounce here? For now, simple write.
                // We use a temp file + rename for substantial atomicity
                let temp_file = format!("{}.tmp", STATE_FILE);

                let json = match serde_json::to_string_pretty(&snapshot) {
                    Ok(j) => j,
                    Err(e) => {
                        error!("Failed to serialize risk state: {}", e);
                        continue;
                    }
                };

                if let Err(e) = fs::write(&temp_file, &json).await {
                     error!("Failed to write temp risk file: {}", e);
                     continue;
                }

                if let Err(e) = fs::rename(&temp_file, STATE_FILE).await {
                    error!("Failed to rename/commit risk file: {}", e);
                }
            }
        });

        Self {
            config: config.clone(),
            positions: RwLock::new(positions),
            daily_loss_sol: RwLock::new(daily_loss),
            persistence_tx: tx,
            pre_trade: PreTradeChecks::new(rpc_client, wallet_manager, config.risk.clone()),
        }
    }

    async fn load_state() -> Result<(HashMap<Pubkey, Position>, f64)> {
        match fs::try_exists(STATE_FILE).await {
            Ok(true) => {},
            _ => return Ok((HashMap::new(), 0.0)),
        }

        let data = fs::read_to_string(STATE_FILE).await?;
        let snapshot: RiskStateSnapshot = serde_json::from_str(&data)?;

        let positions_map: HashMap<Pubkey, Position> = snapshot.positions
            .into_iter()
            .map(|p| (p.mint, p))
            .collect();

        info!("Risk State Loaded: {} positions, {:.4} SOL daily loss", positions_map.len(), snapshot.daily_loss_sol);
        Ok((positions_map, snapshot.daily_loss_sol))
    }

    async fn dispatch_persistence(&self) {
        // Capture snapshot from memory
        // NOTE: We need to acquire read locks. This is fast (ns) but we must do it carefully.
        let positions_guard = self.positions.read().await;
        let loss_guard = self.daily_loss_sol.read().await;

        let snapshot = RiskStateSnapshot {
            positions: positions_guard.values().cloned().collect(),
            daily_loss_sol: *loss_guard,
        };

        // Send to background
        if let Err(e) = self.persistence_tx.send(snapshot) {
            error!("CRITICAL: Risk Persistence Channel Closed! State not saved: {}", e);
        }
    }

    /// Check if a trade is allowed based on risk limits
    pub async fn check_trade_risk(&self, mint: Pubkey, amount_sol: f64) -> Result<()> {
        let positions = self.positions.read().await;
        if let Some(pos) = positions.get(&mint) {
             if pos.value_sol + amount_sol > self.config.risk.max_position_size_sol {
                bail!("Risk Rejection: Position size limit exceeded for {}", mint);
            }
        } else if amount_sol > self.config.risk.max_position_size_sol {
             bail!("Risk Rejection: Initial position size limit exceeded for {}", mint);
        }

        let loss = *self.daily_loss_sol.read().await;
        if loss > self.config.risk.max_daily_loss_sol {
            bail!("Risk Rejection: Daily loss limit exceeded ({:.2} SOL)", loss);
        }

        Ok(())
    }

    /// Atomically checks risk limits and reserves capacity.
    /// Non-Blocking I/O now!
    pub async fn check_and_reserve(&self, mint: Pubkey, amount_sol: f64, amount_tokens: u64) -> Result<()> {
        let mut positions = self.positions.write().await;

        // 1. Check Daily Loss
        let loss = *self.daily_loss_sol.read().await;
        if loss > self.config.risk.max_daily_loss_sol {
            bail!("Risk Rejection: Daily loss limit exceeded ({:.2} SOL)", loss);
        }

        // 2. Check & Update Position
        let current_exposure = positions.get(&mint).map(|p| p.value_sol).unwrap_or(0.0);
        if current_exposure + amount_sol > self.config.risk.max_position_size_sol {
             bail!("Risk Rejection: Position size limit exceeded for {}", mint);
        }

        positions
            .entry(mint)
            .and_modify(|pos| {
                pos.amount = pos.amount.saturating_add(amount_tokens);
                pos.value_sol += amount_sol;
            })
            .or_insert(Position { mint, amount: amount_tokens, value_sol: amount_sol });

        // Release lock ASAP
        drop(positions);

        // Async Persist
        self.dispatch_persistence().await;

        Ok(())
    }

    pub async fn update_position(&self, mint: Pubkey, amount: u64, value_sol: f64) {
        let mut positions = self.positions.write().await;
        positions
            .entry(mint)
            .and_modify(|pos| {
                pos.amount = pos.amount.saturating_add(amount);
                pos.value_sol += value_sol;
            })
            .or_insert(Position { mint, amount, value_sol });

        drop(positions);
        self.dispatch_persistence().await;
    }

    pub async fn record_loss(&self, loss_sol: f64) {
        let mut daily = self.daily_loss_sol.write().await;
        *daily += loss_sol;
        drop(daily);
        self.dispatch_persistence().await;
    }


    pub async fn rollback(&self, mint: Pubkey, amount_sol: f64, amount_tokens: u64) {
        let mut positions = self.positions.write().await;

        positions
            .entry(mint)
            .and_modify(|pos| {
                pos.amount = pos.amount.saturating_sub(amount_tokens);
                pos.value_sol = (pos.value_sol - amount_sol).max(0.0);
            });

        drop(positions);
        self.dispatch_persistence().await;
    }

    /// Checks if a trade is safe relative to Oracle prices
    pub async fn check_oracle(&self, quote_price: f64, oracle_feed: &Pubkey) -> Result<()> {
        self.pre_trade.check_oracle_divergence(quote_price, oracle_feed).await
    }

    /// Checks if a trade violates inventory limits
    pub async fn check_inventory(&self, mint: &Pubkey, amount_usd: f64) -> Result<()> {
        self.pre_trade.check_inventory_exposure(mint, amount_usd).await
    }
}
