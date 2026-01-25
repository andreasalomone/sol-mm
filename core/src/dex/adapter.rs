use async_trait::async_trait;
use solana_sdk::{
    instruction::{Instruction, AccountMeta},
    pubkey::Pubkey,
};
use anyhow::Result;
use crate::dex::types::{SwapParams, SwapSimulation, PoolState};

/// Unified interface for DEX interactions (Amendment 3)
#[async_trait]
pub trait DexAdapter: Send + Sync {
    /// Returns the program ID for this DEX
    fn program_id(&self) -> Pubkey;

    /// Builds a swap instruction
    async fn build_swap_instruction(
        &self,
        params: &SwapParams,
    ) -> Result<Instruction>;

    /// Simulates a swap to get expected output
    async fn simulate_swap(
        &self,
        params: &SwapParams,
    ) -> Result<SwapSimulation>;

    /// Parses pool state from account data
    fn parse_pool_state(&self, data: &[u8]) -> Result<PoolState>;

    /// Returns minimum accounts needed for swap (Optimized: Stack-based)
    fn get_swap_accounts(&self, params: &SwapParams) -> Result<tinyvec::TinyVec<[AccountMeta; 8]>>;
}
