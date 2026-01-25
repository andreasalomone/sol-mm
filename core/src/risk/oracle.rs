use solana_sdk::pubkey::Pubkey;
use pyth_sdk_solana::load_price_feed_from_account;
use std::sync::Arc;
use solana_client::nonblocking::rpc_client::RpcClient;
use anyhow::{Result, anyhow};
use log::{info, warn};

use std::fmt;

pub struct OracleClient {
    rpc_client: Arc<RpcClient>,
}

impl fmt::Debug for OracleClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OracleClient").finish()
    }
}

impl OracleClient {
    pub fn new(rpc_client: Arc<RpcClient>) -> Self {
        Self { rpc_client }
    }

    /// Fetches the current price and confidence interval for a given Pyth Price Feed Account
    pub async fn get_price(&self, price_feed_account: &Pubkey) -> Result<(f64, f64)> {
        let mut account = self.rpc_client.get_account(price_feed_account).await
            .map_err(|e| anyhow!("Failed to fetch oracle account {}: {}", price_feed_account, e))?;

        let feed = load_price_feed_from_account(price_feed_account, &mut account)
            .map_err(|e| anyhow!("Failed to parse Pyth feed: {}", e))?;

        // valid_slot_period is how old the price can be. 50 slots ~ 20-25s.
        // HFT wants fresher, but for risk check 20s is acceptable "sanity check".
        let price = feed.get_price_no_older_than(50000, 50)
            .ok_or_else(|| anyhow!("Price too stale"))?;

        // Pyth price is price * 10^expo.
        // E.g. 150000000 with expo -8 = 1.50
        let val = price.price as f64 * 10f64.powi(price.expo);
        let conf = price.conf as f64 * 10f64.powi(price.expo);

        Ok((val, conf))
    }
}
