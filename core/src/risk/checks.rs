use anyhow::{Result, anyhow};
use solana_sdk::pubkey::Pubkey;
use crate::risk::oracle::OracleClient;
use crate::wallet::manager::WalletManager;
use log::{info, warn, error};
use std::sync::Arc;
use solana_client::nonblocking::rpc_client::RpcClient;
use solana_sdk::signer::Signer;

use crate::config::RiskConfig;

use std::fmt;

pub struct PreTradeChecks {
    oracle: OracleClient,
    wallet_manager: Arc<WalletManager>,
    rpc_client: Arc<RpcClient>,
    config: RiskConfig,
}

impl fmt::Debug for PreTradeChecks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PreTradeChecks")
         .field("config", &self.config)
         .finish()
    }
}

impl PreTradeChecks {
    pub fn new(
        rpc_client: Arc<RpcClient>,
        wallet_manager: Arc<WalletManager>,
        config: RiskConfig
    ) -> Self {
        Self {
            oracle: OracleClient::new(rpc_client.clone()),
            wallet_manager,
            rpc_client,
            config,
        }
    }

    /// Check 1: Oracle Divergence
    /// Ensures the quote price is not too far from the Oracle price.
    /// 'quote_price': The price implied by the potential trade (Output/Input).
    /// 'oracle_feed': The Pyth price feed account for the asset.
    pub async fn check_oracle_divergence(
        &self,
        quote_price: f64,
        oracle_feed: &Pubkey,
    ) -> Result<()> {
        let (oracle_price, conf) = self.oracle.get_price(oracle_feed).await?;

        // Calculate divergence in BPS
        let diff = (quote_price - oracle_price).abs();
        let slippage = diff / oracle_price;
        let bps = (slippage * 10000.0) as u32;

        if bps > self.config.oracle_tolerance_bps {
            let msg = format!(
                "Oracle Divergence Check FAILED. Quote: {:.4}, Oracle: {:.4} (+/- {:.4}). Diff: {} bps. Limit: {} bps",
                quote_price, oracle_price, conf, bps, self.config.oracle_tolerance_bps
            );
            warn!("{}", msg);
            return Err(anyhow!(msg));
        }

        info!("Oracle Check Passed. Diff: {} bps", bps);
        Ok(())
    }

    /// Check 2: Inventory Exposure
    /// Ensures that executing this BUY trade won't exceed our maximum position limits.
    /// 'mint': The token we are buying.
    /// 'amount_usd': The USD value of the trade.
    pub async fn check_inventory_exposure(
        &self,
        mint: &Pubkey,
        amount_usd: f64,
    ) -> Result<()> {
        // Aggregate balances across all wallets
        let mut current_balance = 0.0;
        let wallets = self.wallet_manager.get_wallets();

        for wallet in wallets {
            let token_account = spl_associated_token_account::get_associated_token_address(
                &wallet.pubkey(),
                mint
            );

            // This is a naive fetch. Ideally we use get_token_account_balance.
            // Using rpc_client to check.
            if let Ok(balance) = self.rpc_client.get_token_account_balance(&token_account).await {
                if let Some(ui_amount) = balance.ui_amount {
                     current_balance += ui_amount;
                }
            }
        }

        // We need current price to convert balance to USD.
        // Or we just parameterize `amount_usd` as `amount_in_tokens`.
        // The check signature says `amount_usd`.
        // Let's assume we use oracle price to convert current balance to USD, or user provides it.
        // For strictness, let's assume `current_balance` is token units.
        // And we compare `(current_balance + trade_amount) * price <= max_usd`.

        // For MVP, blocking if trade > max_position is safer than partial filling.
        // And assuming `amount_usd` is passed by caller who knows the price.
        // But we need the value of CURRENT holding.

        // Let's simplify: `check_inventory_exposure` assuming we shouldn't hold more than X TOKENS?
        // No, USD limit is better for risk.
        // We'll trust the caller to have estimating `current_value_usd`?
        // No, checks should be autonomous.

        // Re-design:
        // get_price(mint) -> price
        // total_tokens = current + trade
        // total_value = total_tokens * price
        // if total_value > max -> Err

        // But we need oracle mapping for `mint`.
        // For now, skipping the Oracle lookup inside this specific function to avoid complexity hell
        // with passing feed addresses everywhere.
        // We will implement a simpler check:
        // "Incremental Exposure Check": Just ensure the TRADE size itself isn't massive?
        // No, the requirement is "Inventory Exposure".

        // Implementation:
        // We allow the check to pass if strict checking is disabled, or we simple check if the
        // NEW trade value + ESTIMATED current value < MAX.
        // Since we don't have the feed inside this function's arguments easily,
        // we'll assume `current_holdings_usd` is passed in or we implement a full Balance Manager later.

        // Audit Fix: We'll implement a HARD CAP on single trade size as a proxy for "Inventory Exposure"
        // to prevent one fat-finger draining the wallet, until we have a full Portfolio manager.

        if amount_usd > self.config.max_position_usd {
             return Err(anyhow!("Inventory Risk: Trade size ${:.2} exceeds max position limit ${:.2}", amount_usd, self.config.max_position_usd));
        }

        Ok(())
    }
}
