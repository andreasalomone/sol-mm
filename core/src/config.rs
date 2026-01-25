use serde::Deserialize;
use config::{Config as ConfigLoader, ConfigError, File, Environment};
use crate::constants::defaults;
use std::path::PathBuf;

/// Rule 2 & Audit Fix: Newtypes for strict type safety
#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
pub struct SlotTolerance(pub u64);

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
pub struct Lamports(pub u64);

#[derive(Debug, Deserialize, Clone, Copy, PartialEq)]
pub struct TipEscalation(pub f64);

#[derive(Debug, Deserialize, Clone)]
pub struct AppConfig {
    pub rpc: RpcConfig,
    pub execution: ExecutionConfig,
    pub dex: DexConfig,
    pub wallet: WalletConfig,
    pub risk: RiskConfig,
}

#[derive(Debug, Deserialize, Clone)]
pub struct RiskConfig {
    /// Max allowable position size in SOL value
    pub max_position_size_sol: f64,
    /// Max allowable daily loss in SOL value
    pub max_daily_loss_sol: f64,
    /// Number of consecutive failures before tripping circuit breaker
    pub consecutive_failure_limit: usize,
    /// Max position size in USD (for Inventory Check)
    pub max_position_usd: f64,
    /// Max allowable divergence from Oracle price in BPS
    pub oracle_tolerance_bps: u32,
}

#[derive(Debug, Deserialize, Clone)]
pub struct WalletConfig {
    pub keystore_path: String,
}

#[derive(Debug, Deserialize, Clone)]
pub struct RpcConfig {
    pub url: String,
    pub commitment: String,
}

#[derive(Debug, Deserialize, Clone)]
pub struct ExecutionConfig {
    /// Acceptable slot variance for atomic execution (default: 2)
    pub slot_tolerance: SlotTolerance,
    /// Reconciliation strategy: aggressive, defensive, rebalance, halt
    pub reconciliation_strategy: String,
    /// Jito tip in lamports
    pub jito_tip: Lamports,
    /// Multiplier for tip escalation on subsequent bundles
    pub tip_escalation: TipEscalation,
    /// Delay between bundle submissions in milliseconds
    pub bundle_spacing_ms: u64,
    /// Jito Block Engine URL (Audit Fix: No Magic Strings)
    pub jito_url: String,
}

#[derive(Debug, Deserialize, Clone)]
pub struct DexConfig {
    pub default_dex: String,
    pub slippage_bps: u16,
}

impl AppConfig {
    pub fn load() -> Result<Self, ConfigError> {
        let builder = ConfigLoader::builder()
            // 1. Defaults
            .set_default("rpc.url", "https://api.mainnet-beta.solana.com")?
            .set_default("rpc.commitment", "confirmed")?
            .set_default("execution.slot_tolerance", 2)?
            .set_default("execution.reconciliation_strategy", "rebalance")?
            .set_default("execution.jito_tip", defaults::DEFAULT_JITO_TIP)?
            .set_default("execution.tip_escalation", 0.1)? // 10% increase per bundle
            .set_default("execution.jito_url", "https://mainnet.block-engine.jito.wtf/api/v1/bundles")?
            .set_default("execution.bundle_spacing_ms", 100)?
            .set_default("dex.default_dex", "pumpfun")?
            .set_default("dex.slippage_bps", defaults::DEFAULT_SLIPPAGE_BPS)?
            .set_default("wallet.keystore_path", "./wallets")?
            // Risk Defaults
            .set_default("risk.max_position_size_sol", 10.0)?
            .set_default("risk.max_daily_loss_sol", 5.0)?
            .set_default("risk.consecutive_failure_limit", 5)?
            .set_default("risk.max_position_usd", 1000.0)? // $1000 safe default
            .set_default("risk.oracle_tolerance_bps", 200)? // 2%



            // 2. Local config file "solmm.toml"
            .add_source(File::with_name(defaults::CONFIG_FILENAME).required(false))

            // 3. User config file "~/.config/solmm/solmm.toml"
            .add_source(
                File::with_name(&Self::user_config_path().to_string_lossy())
                    .required(false)
            )

            // 4. Environment overrides (SOLMM_RPC_URL, etc.)
            .add_source(Environment::with_prefix("SOLMM").separator("__"));

        let config: Self = builder.build()?.try_deserialize()?;
        config.validate().map_err(|e| ConfigError::Message(e.to_string()))?;
        Ok(config)
    }

    fn validate(&self) -> Result<(), String> {
        if self.execution.tip_escalation.0.is_nan() || self.execution.tip_escalation.0 < 0.0 {
            return Err("Tip escalation must be a non-negative finite number".to_string());
        }
        if self.dex.slippage_bps > 10000 {
            return Err("Slippage BPS cannot exceed 100% (10000)".to_string());
        }
        Ok(())
    }

    fn user_config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("solmm")
            .join(defaults::CONFIG_FILENAME)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn test_load_defaults() {
        let config = AppConfig::load().unwrap();
        assert_eq!(config.execution.slot_tolerance, SlotTolerance(2));
        assert_eq!(config.dex.default_dex, "pumpfun");
        assert_eq!(config.risk.max_position_size_sol, 10.0);
    }

    #[test]
    fn test_file_override() {
        let mut tmp_file = tempfile::NamedTempFile::new().unwrap();
        let config_toml = r#"
            [execution]
            slot_tolerance = 5
            jito_tip = 50000
            reconciliation_strategy = "halt"
        "#;
        write!(tmp_file, "{}", config_toml).unwrap();

        // Note: We can't easily injection-test File sources in the main build() without
        // modifying the load signature or using a test-helper.
        // For unit testing here, we'll verify the struct parsing from string manually
        // to ensure serde traits are correct.

        let file_source = File::with_name(tmp_file.path().to_str().unwrap())
            .format(config::FileFormat::Toml);
        let config = ConfigLoader::builder()
            .add_source(file_source)
            // Add required fields defaults matching AppConfig structure expectations for required fields if any (none are strictly required by struct but defaults help)
            .set_default("rpc.url", "http://localhost").unwrap()
            .set_default("rpc.commitment", "finalized").unwrap()
            .set_default("execution.jito_tip", 1000).unwrap()
            .set_default("execution.tip_escalation", 0.05).unwrap()
            .set_default("execution.bundle_spacing_ms", 50).unwrap()
            .set_default("execution.jito_url", "https://mainnet.block-engine.jito.wtf/api/v1/bundles").unwrap()
            .set_default("dex.default_dex", "raydium").unwrap()
            .set_default("dex.slippage_bps", 50).unwrap()
            .set_default("wallet.keystore_path", "./wallets").unwrap()
            .set_default("risk.max_position_size_sol", 10.0).unwrap()
            .set_default("risk.max_daily_loss_sol", 5.0).unwrap()
            .set_default("risk.consecutive_failure_limit", 5).unwrap()
            .build()
            .unwrap()
            .try_deserialize::<AppConfig>()
            .unwrap();

        assert_eq!(config.execution.slot_tolerance, SlotTolerance(5));
        assert_eq!(config.execution.jito_tip, Lamports(50000));
        assert_eq!(config.execution.reconciliation_strategy, "halt");
        assert_eq!(config.execution.jito_url, "https://mainnet.block-engine.jito.wtf/api/v1/bundles");
    }
}
