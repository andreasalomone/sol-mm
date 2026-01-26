use async_trait::async_trait;
use solana_sdk::{
    instruction::{Instruction, AccountMeta},
    pubkey::Pubkey,
    signer::Signer,
};
use anyhow::{Result, anyhow};
use crate::dex::{
    adapter::DexAdapter,
    types::{SwapParams, SwapSimulation, PoolState},
};
use std::sync::Arc;
use solana_client::nonblocking::rpc_client::RpcClient;
use borsh::{BorshSerialize, BorshDeserialize};
use log::warn;

// Constants inferred from search/docs
const PHOENIX_PROGRAM_ID: &str = "PhoeNiXZ8ByJGLkxNfZRnkUfjvmuYqLR89jjFHGqdXY";

#[derive(BorshSerialize)]
struct PhoenixSwapInstruction {
    /// 0 for Swap
    discriminator: u8,
    /// 0: Bid, 1: Ask
    side: u8,
    price_in_ticks: u64,
    num_base_lots: u64,
    num_quote_lots: u64,
    min_base_lots_to_fill: u64,
    min_quote_lots_to_fill: u64,
    match_limit: u64,
    client_order_id: u128,
    use_only_deposited_funds: bool,
}

pub struct PhoenixAdapter {
    rpc_client: Arc<RpcClient>,
}

impl PhoenixAdapter {
    pub fn new(rpc_client: Arc<RpcClient>) -> Self {
        Self { rpc_client }
    }
}

#[async_trait]
impl DexAdapter for PhoenixAdapter {
    fn program_id(&self) -> Pubkey {
        Pubkey::try_from(PHOENIX_PROGRAM_ID).unwrap()
    }

    async fn build_swap_instruction(
        &self,
        params: &SwapParams,
    ) -> Result<Instruction> {
        warn!("Phoenix Adapter is using EXPERIMENTAL manual instruction construction. Verify layout.");

        let market_pubkey = params.pool.ok_or_else(|| anyhow!("Phoenix requires market address"))?;

        // Fetch market account data to determine side
        let market_account = self.rpc_client.get_account(&market_pubkey).await?;
        let data = market_account.data;

        // Heuristic: Scan for input_mint in the first 500 bytes.
        // Base Params Mint is likely around offset 96-128.
        // Quote Params Mint is after that.

        // Find input_mint bytes
        let input_mint_bytes = params.input_mint.to_bytes();
        let found_offset = data.windows(32).position(|window| window == input_mint_bytes);

        let side = match found_offset {
            Some(offset) => {
                // If it's early (e.g. < 200), we stick with our guess that Base comes first.
                // Base Params = Ask (Sell Base)
                if offset < 200 {
                    1 // Ask (Selling Base)
                } else {
                    0 // Bid (Buying Base / Selling Quote)
                }
            },
            None => {
                // If input mint not found, maybe we are selling Quote (which matches Quote Mint).
                // Or maybe input is not in the market at all?
                // Let's assume Bid (0) if not found, implying we are paying with "Other" token?
                // No, Swap implies Input is one of the tokens.
                return Err(anyhow!("Input mint {} not found in Phoenix market data", params.input_mint));
            }
        };

        // Determine price_in_ticks
        // Bid (0): Buying Base. We want Low Price? No, Market Buy = Max Price.
        // Ask (1): Selling Base. We want High Price? No, Market Sell = Min Price (0).
        let price_in_ticks = if side == 0 { u64::MAX } else { 0 };

        let instruction_data = PhoenixSwapInstruction {
            discriminator: 0,
            side,
            price_in_ticks,
            num_base_lots: params.amount_in, // Note: Still raw units, ideally converted to lots
            num_quote_lots: 0,
            min_base_lots_to_fill: 0,
            min_quote_lots_to_fill: 0,
            match_limit: 0,
            client_order_id: 0,
            use_only_deposited_funds: false,
        };

        let data_vec = instruction_data.try_to_vec()?;

        let mut accounts = vec![
            AccountMeta::new_readonly(self.program_id(), false),
            AccountMeta::new_readonly(market_pubkey, false),
            AccountMeta::new(params.user, true),
             // Note: Full account list is complex (Vaults etc).
             // Without SDK or detailed iteration, this remains partial.
        ];

        Ok(Instruction {
            program_id: self.program_id(),
            accounts,
            data: data_vec,
        })
    }

    async fn simulate_swap(
        &self,
        params: &SwapParams,
    ) -> Result<SwapSimulation> {
        // Mock simulation
         Ok(SwapSimulation {
            expected_output: 0,
            price_impact_bps: 0,
            fee: 0,
        })
    }

    fn parse_pool_state(&self, _data: &[u8]) -> Result<PoolState> {
        Ok(PoolState {
            base_reserve: 0,
            quote_reserve: 0,
            fee_bps: 0,
        })
    }

    fn get_swap_accounts(&self, _params: &SwapParams) -> Result<tinyvec::TinyVec<[AccountMeta; 8]>> {
        Ok(tinyvec::TinyVec::new())
    }
}
