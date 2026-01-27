use solana_sdk::pubkey::Pubkey;
use anyhow::{Result, anyhow};

/// Rule 2: Newtype Pattern
#[derive(Debug, Clone, Copy)]
pub struct SlippageBps(pub u16);

#[derive(Debug, Clone, Copy)]
pub struct TokenAmount(pub u64);

#[derive(Debug, Clone)]
pub struct SwapSimulation {
    pub expected_output: u64,
    pub price_impact_bps: u16,
    pub fee: u64,
}

#[derive(Debug, Clone)]
pub struct PoolState {
    pub base_reserve: u64,
    pub quote_reserve: u64,
    pub fee_bps: u16,
}

#[derive(Debug, Clone)]
pub struct SwapParams {
    pub input_mint: Pubkey,
    pub output_mint: Pubkey,
    pub amount_in: u64,
    pub minimum_amount_out: u64,
    pub slippage_bps: u16,
    pub user: Pubkey,
    // Optional pool address if known (optimization)
    pub pool: Option<Pubkey>,
    pub oracle: Option<Pubkey>,
}

impl SlippageBps {
    pub fn new(bps: u16) -> Result<Self> {
        if bps > 10000 {
            return Err(anyhow!("Slippage cannot exceed 100% (10000 bps)"));
        }
        Ok(Self(bps))
    }
}
