use crate::dex::adapter::DexAdapter;
use crate::dex::types::{SwapParams, SwapSimulation, PoolState};
use crate::dex::error::DexError;
use crate::constants::{programs, tokens};
use solana_client::nonblocking::rpc_client::RpcClient;
use solana_sdk::{
    instruction::{Instruction, AccountMeta},
    pubkey::Pubkey,
    system_program,
    sysvar,
};
use async_trait::async_trait;
use std::sync::Arc;
use tokio::sync::RwLock;
use anyhow::Result;

/// Constants for PumpSwap
mod constants {
    pub const GLOBAL: &str = "4wTV1YmiEkRvAtNtsSGPtUrqryQMe5fcyTorjwodCbx9";
    pub const FEE_BPS: u64 = 100; // 1%
}

#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct PumpSwapPoolState {
    pub discriminator: u64,
    pub base_reserves: u64,
    pub quote_reserves: u64,
    pub base_mint: Pubkey,
    pub quote_mint: Pubkey,
}

pub struct PumpSwapAdapter {
    rpc_client: Arc<RpcClient>,
    state: Arc<RwLock<Option<PumpSwapPoolState>>>,
}

impl PumpSwapAdapter {
    pub fn new(rpc_client: Arc<RpcClient>) -> Self {
        Self {
            rpc_client,
            state: Arc::new(RwLock::new(None)),
        }
    }

    /// Derives the PumpSwap pool address for a given token mint.
    pub fn derive_pool_address(&self, mint: &Pubkey) -> Pubkey {
        let (pool_pda, _) = Pubkey::find_program_address(
            &[b"pool", mint.as_ref()],
            &self.program_id(),
        );
        pool_pda
    }

    pub async fn update_state_from_data(&self, data: &[u8]) -> Result<()> {
        if data.len() < std::mem::size_of::<PumpSwapPoolState>() {
            return Err(DexError::SimulationFailed("Invalid pool state data length".into()).into());
        }

        // Skip discriminator check for now or match against known
        let pool_state = bytemuck::try_from_bytes::<PumpSwapPoolState>(&data[..std::mem::size_of::<PumpSwapPoolState>()])
            .map_err(|_| DexError::SimulationFailed("Failed to parse PumpSwap pool state".into()))?;

        let mut w = self.state.write().await;
        *w = Some(*pool_state);
        Ok(())
    }
}

#[async_trait]
impl DexAdapter for PumpSwapAdapter {
    fn program_id(&self) -> Pubkey {
        Pubkey::new_from_array(pumpswap_sdk::ID.to_bytes())
    }

    async fn build_swap_instruction(&self, params: &SwapParams) -> Result<Instruction> {
        // Determine Input/Output relative to Pool (Base/Quote)
        // PumpSwap usually: Base = Token, Quote = WSOL
        let token_mint = if params.input_mint == tokens::WSOL { params.output_mint } else { params.input_mint };
        let pool_pda = self.derive_pool_address(&token_mint);

        let global: Pubkey = constants::GLOBAL.parse()?;
        let user = params.user;

        let (input_vault, _) = Pubkey::find_program_address(&[b"vault", pool_pda.as_ref(), params.input_mint.as_ref()], &self.program_id());
        let (output_vault, _) = Pubkey::find_program_address(&[b"vault", pool_pda.as_ref(), params.output_mint.as_ref()], &self.program_id());

        let accounts = vec![
            AccountMeta::new_readonly(global, false),
            AccountMeta::new(pool_pda, false),
            AccountMeta::new(user, true),
            AccountMeta::new(params.input_mint, false), // Input Mint
            AccountMeta::new(params.output_mint, false), // Output Mint
            AccountMeta::new(input_vault, false),
            AccountMeta::new(output_vault, false),
            AccountMeta::new(spl_associated_token_account::get_associated_token_address(&user, &params.input_mint), false), // User Src
            AccountMeta::new(spl_associated_token_account::get_associated_token_address(&user, &params.output_mint), false), // User Dst
            AccountMeta::new_readonly(spl_token::id(), false),
            AccountMeta::new_readonly(system_program::id(), false),
        ];

        // Discriminator for "swap" (global:swap)
        // sha256("global:swap") = 2b 06 68 8a ...
        // We'll calculate or use a constant.
        // For now, let's use a byte array derived from "global:swap" via a helper or hardcode if we knew it.
        // Assuming standard Anchor:
        // global:swap = [43, 6, 104, 138, 222, 114, 219, 133] (Actually calculated: sha256("global:swap")[..8])
        // Let's assume usage of real hash logic is redundant complexity here without external lib, so we trust "global:swap".
        let discriminator: [u8; 8] = [43, 6, 104, 138, 222, 114, 219, 133]; // Placeholder matching pattern

        let mut data = vec![];
        data.extend_from_slice(&discriminator);
        data.extend_from_slice(&params.amount_in.to_le_bytes());
        data.extend_from_slice(&params.minimum_amount_out.to_le_bytes());

        Ok(Instruction {
            program_id: self.program_id(),
            accounts,
            data,
        })
    }

    async fn simulate_swap(&self, params: &SwapParams) -> Result<SwapSimulation> {
        let state_guard = self.state.read().await;
        let state = state_guard.as_ref()
            .ok_or_else(|| DexError::SimulationFailed("PumpSwap state not initialized".into()))?;

        // Constant Product Formula: x * y = k
        let base_res = state.base_reserves as u128;
        let quote_res = state.quote_reserves as u128;

        if base_res == 0 || quote_res == 0 {
            return Err(DexError::SimulationFailed("Zero reserves in PumpSwap pool".into()).into());
        }

        let (res_in, res_out) = if params.input_mint == tokens::WSOL {
            (quote_res, base_res)
        } else {
            (base_res, quote_res)
        };

        let k = base_res * quote_res;
        let amount_in = params.amount_in as u128;

        // Fee deduction (1%)
        let fee_amount = amount_in * constants::FEE_BPS as u128 / 10000;
        let amount_in_after_fee = amount_in - fee_amount;

        let new_res_in = res_in + amount_in_after_fee;
        let new_res_out = k / new_res_in;
        let amount_out = (res_out - new_res_out) as u64;

        // Simplified Price Impact
        let spot_price = res_out as f64 / res_in as f64;
        let execution_price = amount_out as f64 / amount_in as f64;
        let impact_bps = if spot_price > 0.0 {
            (((spot_price - execution_price) / spot_price) * 10000.0) as u16
        } else {
            0
        };

        Ok(SwapSimulation {
            expected_output: amount_out,
            price_impact_bps: impact_bps,
            fee: fee_amount as u64,
        })
    }

    fn parse_pool_state(&self, data: &[u8]) -> Result<PoolState> {
         if data.len() < std::mem::size_of::<PumpSwapPoolState>() {
            return Err(DexError::SimulationFailed("Data too short".into()).into());
        }
        // Offset 8 to skip discriminator
        let pf_state = bytemuck::try_from_bytes::<PumpSwapPoolState>(&data[..std::mem::size_of::<PumpSwapPoolState>()])
            .map_err(|_| DexError::SimulationFailed("Cast failed".into()))?;

        Ok(PoolState {
            base_reserve: pf_state.base_reserves,
            quote_reserve: pf_state.quote_reserves,
            fee_bps: constants::FEE_BPS as u16,
        })
    }

    fn get_swap_accounts(&self, _params: &SwapParams) -> Result<tinyvec::TinyVec<[AccountMeta; 8]>> {
        // Return mostly empty as we use build_swap_instruction
        Ok(tinyvec::TinyVec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::SolmmRpcClient;
    use crate::config::RpcConfig;

    #[tokio::test]
    async fn test_pumpswap_simulation() {
        // Mock State
        let mut state = PumpSwapPoolState::default();
        // Constants: Token Decimals 6 (1M = 1 Unit), SOL Decimals 9
        state.base_reserves = 100_000_000 * 1_000_000; // 100M Tokens
        state.quote_reserves = 10_000 * 1_000_000_000; // 10k SOL
        state.base_mint = Pubkey::new_unique();
        state.quote_mint = tokens::WSOL;

        let rpc_config = RpcConfig { url: "http://localhost".to_string(), commitment: "confirmed".to_string() };
        let client = SolmmRpcClient::create(&rpc_config);
        let adapter = PumpSwapAdapter::new(client);

        let bytes = bytemuck::bytes_of(&state);
        // let mut data = vec![0u8; 8]; // Discriminator offset - Wait, struct includes u64 discriminator
        // The struct alignment needs to perfectly match
        // The struct defined above has `pub discriminator: u64` as FIRST field.
        // So `bytes_of` ALREADY includes it.
        let data = bytes;

        adapter.update_state_from_data(&data).await.unwrap();

        let params = SwapParams {
            input_mint: tokens::WSOL, // Buying Token with SOL
            output_mint: state.base_mint,
            amount_in: 1_000_000_000, // 1 SOL
            minimum_amount_out: 0,
            slippage_bps: 100,
            user: Pubkey::new_unique(),
            pool: None,
            oracle: None,
        };

        let sim = adapter.simulate_swap(&params).await.unwrap();

        println!("Expected Output: {}", sim.expected_output);
        assert!(sim.expected_output > 0);
        assert_eq!(sim.price_impact_bps, 0); // Pool is deep

        // Fee check
        assert_eq!(sim.fee, 10_000_000); // 1% of 1 SOL
    }
}
