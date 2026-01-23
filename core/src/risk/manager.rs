use solana_sdk::pubkey::Pubkey;
use crate::config::AppConfig;
use std::collections::HashMap;
use tokio::sync::RwLock;
use std::sync::Arc;
use anyhow::{Result, bail};
use serde::{Serialize, Deserialize};
use tokio::fs;

use log::{info, warn};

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

#[derive(Serialize, Deserialize)]
struct RiskStateSnapshot {
    positions: Vec<Position>,
    daily_loss_sol: f64,
}

#[derive(Debug)]
pub struct RiskManager {
    config: Arc<AppConfig>,
    // Track current exposure per token
    positions: RwLock<HashMap<Pubkey, Position>>,
    // Track daily loss
    daily_loss_sol: RwLock<f64>,
}

impl RiskManager {
    pub async fn new(config: Arc<AppConfig>) -> Self {
        let (positions, daily_loss) = Self::load_state().await.unwrap_or_else(|e| {
            warn!("Failed to load risk state (starting fresh): {}", e);
            (HashMap::new(), 0.0)
        });

        Self {
            config,
            positions: RwLock::new(positions),
            daily_loss_sol: RwLock::new(daily_loss),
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

    async fn save_state(&self) {
        // Snapshot logic
        let positions_guard = self.positions.read().await;
        let loss_guard = self.daily_loss_sol.read().await;

        let snapshot = RiskStateSnapshot {
            positions: positions_guard.values().cloned().collect(),
            daily_loss_sol: *loss_guard,
        };

        // Release locks before IO to minimize contention
        drop(positions_guard);
        drop(loss_guard);

        if let Ok(json) = serde_json::to_string_pretty(&snapshot) {
            // Atomic write ideally, but simple write is okay for MVP
            if let Err(e) = fs::write(STATE_FILE, json).await {
                warn!("Failed to persist risk state: {}", e);
            }
        }
    }

    /// Check if a trade is allowed based on risk limits
    pub async fn check_trade_risk(&self, mint: Pubkey, amount_sol: f64) -> Result<()> {
        // 1. Check Max Position Size
        let positions = self.positions.read().await;
        if let Some(pos) = positions.get(&mint) {
             if pos.value_sol + amount_sol > self.config.risk.max_position_size_sol {
                bail!("Risk Rejection: Position size limit exceeded for {}", mint);
            }
        } else if amount_sol > self.config.risk.max_position_size_sol {
             bail!("Risk Rejection: Initial position size limit exceeded for {}", mint);
        }

        // 2. Check Daily Loss Limit
        let loss = *self.daily_loss_sol.read().await;
        if loss > self.config.risk.max_daily_loss_sol {
            bail!("Risk Rejection: Daily loss limit exceeded ({:.2} SOL)", loss);
        }

        Ok(())
    }

    /// Atomically checks risk limits and reserves capacity if valid.
    /// This prevents TOCTOU (Time-of-Check-To-Time-of-Use) race conditions.
    pub async fn check_and_reserve(&self, mint: Pubkey, amount_sol: f64, amount_tokens: u64) -> Result<()> {
        let mut positions = self.positions.write().await;

        // 1. Check Daily Loss (Read-only check on separate lock, but acceptable for MVP as loss is monotonic)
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

        // Drop write lock before saving to avoid holding it during IO?
        // Actually save_state takes read locks. We have write lock here.
        // We CANNOT call save_state() while holding write lock if save_state takes read lock -> DEADLOCK.
        // We must serialize data we HAVE here or duplicate logic?
        // Or better: manual save using the data we have?
        // Or implement a save_internal that takes the data.

        // Simpler: Just spawn a separate task to save? No, race conditions on file.
        // Safe approach: Downgrade lock or just allow save_state to re-acquire read lock?
        // Rust RwLock doesn't allow re-entrancy usually.
        // WE MUST RELEASE LOCK before saving.
        drop(positions);

        // This introduces a tiny window where state is in memory but not on disk.
        // Acceptable for MVP.
        self.save_state().await;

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
        self.save_state().await;
    }

    pub async fn record_loss(&self, loss_sol: f64) {
        let mut daily = self.daily_loss_sol.write().await;
        *daily += loss_sol;
        drop(daily);
        self.save_state().await;
    }

    /// Reverses a check_and_reserve operation.
    /// Used when a transaction fails to submit (e.g. RPC/Jito error).
    pub async fn rollback(&self, mint: Pubkey, amount_sol: f64, amount_tokens: u64) {
        let mut positions = self.positions.write().await;

        positions
            .entry(mint)
            .and_modify(|pos| {
                // Defensive saturating sub to prevent panics, though logic should guarantee valid state
                pos.amount = pos.amount.saturating_sub(amount_tokens);
                pos.value_sol = (pos.value_sol - amount_sol).max(0.0);
            });

        drop(positions);
        self.save_state().await;

        // Note: daily_loss is NOT rolled back because reservation doesn't increase it.
        // Only realized losses (from record_loss) affect it.
    }
}
