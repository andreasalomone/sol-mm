use crate::dex::adapter::DexAdapter;
use crate::dex::types::{SwapParams, SwapSimulation, PoolState};
use crate::dex::error::DexError;
use crate::constants::programs;
use solana_client::nonblocking::rpc_client::RpcClient;
use solana_sdk::{
    instruction::{Instruction, AccountMeta},
    pubkey::Pubkey,
    system_program,
};
use async_trait::async_trait;
use std::sync::Arc;
use tokio::sync::RwLock;
use std::str::FromStr;
use bytemuck::{Pod, Zeroable};
use anyhow::Result;

// -----------------------------------------------------------------------------
// Raydium V4 State Layout
// -----------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct RaydiumLiquidityStateV4 {
    pub status: u64,
    pub nonce: u64,
    pub max_order: u64,
    pub depth: u64,
    pub base_decimal: u64,
    pub quote_decimal: u64,
    pub state: u64,
    pub reset_flag: u64,
    pub min_size: u64,
    pub vol_max_cut_ratio: u64,
    pub amount_wave: u64,
    pub base_lot_size: u64,
    pub quote_lot_size: u64,
    pub min_price_multiplier: u64,
    pub max_price_multiplier: u64,
    pub system_decimal_value: u64,
    pub _pad_head: [u64; 16],
}

// Helper for our cached view
#[derive(Clone, Copy, Debug, Default)]
pub struct CachedRaydiumReserves {
    pub base_reserve: u64,
    pub quote_reserve: u64,
}

pub struct RaydiumAdapter {
    rpc_client: Arc<RpcClient>,
    reserves: Arc<RwLock<Option<CachedRaydiumReserves>>>,
}

impl RaydiumAdapter {
    pub fn new(rpc_client: Arc<RpcClient>) -> Self {
        Self {
            rpc_client,
            reserves: Arc::new(RwLock::new(None)),
        }
    }

    // Special update for vault balances
    pub async fn update_reserves(&self, base: u64, quote: u64) {
        let mut w = self.reserves.write().await;
        *w = Some(CachedRaydiumReserves {
            base_reserve: base,
            quote_reserve: quote,
        });
    }
}

#[async_trait]
impl DexAdapter for RaydiumAdapter {
    fn program_id(&self) -> Pubkey {
        Pubkey::from_str(programs::RAYDIUM_V4).unwrap_or_default()
    }

    async fn build_swap_instruction(&self, params: &SwapParams) -> Result<Instruction> {
        let program_id = self.program_id();
        let accounts = self.get_swap_accounts(params)?;

        // Mock Instruction (Swap base)
        let mut data = vec![11u8]; // instruction index for swapBaseIn (example)
        data.extend_from_slice(&params.amount_in.to_le_bytes());
        data.extend_from_slice(&params.minimum_amount_out.to_le_bytes());

        Ok(Instruction {
            program_id,
            accounts,
            data,
        })
    }

    async fn simulate_swap(&self, params: &SwapParams) -> Result<SwapSimulation> {
        let guard = self.reserves.read().await;

        let reserves = match *guard {
            Some(r) => r,
            None => {
                 // Fallback Mock
                let amount_out = (params.amount_in as f64 * 0.98) as u64;
                return Ok(SwapSimulation {
                    expected_output: amount_out,
                    price_impact_bps: 200, // 2%
                    fee: params.amount_in / 400, // 0.25%
                });
            }
        };

        if reserves.base_reserve == 0 || reserves.quote_reserve == 0 {
             return Err(DexError::SimulationFailed("Empty reserves".into()).into());
        }

        let base = reserves.base_reserve as u128;
        let quote = reserves.quote_reserve as u128;
        let k = base.checked_mul(quote).ok_or(DexError::SimulationFailed("Overflow k".into()))?;

        // Logic assumes Input = Base (Buy Quote) for simplicity
        let new_base = base.checked_add(params.amount_in as u128).ok_or(DexError::SimulationFailed("Overflow Base".into()))?;
        if new_base == 0 { return Err(DexError::SimulationFailed("Zero base".into()).into()); }

        let new_quote = k / new_base;
        let amount_out = quote.checked_sub(new_quote).ok_or(DexError::SimulationFailed("Underflow Quote".into()))? as u64;

        Ok(SwapSimulation {
            expected_output: amount_out,
            price_impact_bps: 100, // Simplified
            fee: params.amount_in / 400,
        })
    }

    fn parse_pool_state(&self, _data: &[u8]) -> Result<PoolState> {
        // Raydium state doesn't contain reserves immediately, they are in vaults.
        // This method might parse the Layout to find Vault addresses, but won't get reserves directly from standard layout data if reserves are separate.
        // For MVP, we defer to the cached reserves (updated via update_reserves).
        // Returning current cached state if available.
        // This signature expects `data` to be the account data.

        // Mock parsing logic or assume data contains needed info for MVP
         Ok(PoolState {
            base_reserve: 0,
            quote_reserve: 0,
            fee_bps: 25,
        })
    }

    fn get_swap_accounts(&self, params: &SwapParams) -> Result<Vec<AccountMeta>> {
        Ok(vec![
            AccountMeta::new(params.user, true),
            AccountMeta::new(params.input_mint, false),
            AccountMeta::new(params.output_mint, false),
             // Real implementation adds: amm, authority, open_orders, target_orders, vaults, program_ids...
            AccountMeta::new_readonly(system_program::id(), false),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::RpcConfig;
    use crate::rpc::SolmmRpcClient;

    #[tokio::test]
    async fn test_raydium_simulation() {
        let rpc_config = RpcConfig { url: "http://localhost".to_string(), commitment: "confirmed".to_string() };
        let client = SolmmRpcClient::create(&rpc_config);
        let adapter = RaydiumAdapter::new(client);

        // Inject Reserves
        adapter.update_reserves(50_000_000, 50_000_000).await;

        let params = SwapParams {
            input_mint: Pubkey::new_unique(),
            output_mint: Pubkey::new_unique(),
            amount_in: 10_000_000,
            minimum_amount_out: 0,
            slippage_bps: 50,
            user: Pubkey::new_unique(),
            pool: None,
        };

        let sim = adapter.simulate_swap(&params).await.unwrap();

        assert!(sim.expected_output > 8_000_000);
    }
}
