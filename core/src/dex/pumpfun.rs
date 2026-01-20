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
// Pump.fun State Layout
// -----------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct PumpFunState {
    pub discriminator: u64,
    pub virtual_token_reserves: u64,
    pub virtual_sol_reserves: u64,
    pub real_token_reserves: u64,
    pub real_sol_reserves: u64,
    pub token_total_supply: u64,
    pub complete: u8,
    pub _padding: [u8; 7],
}

pub struct PumpFunAdapter {
    rpc_client: Arc<RpcClient>,
    state: Arc<RwLock<Option<PumpFunState>>>,
}

impl PumpFunAdapter {
    pub fn new(rpc_client: Arc<RpcClient>) -> Self {
        Self {
            rpc_client,
            state: Arc::new(RwLock::new(None)),
        }
    }

    pub async fn update_state(&self, data: &[u8]) {
        if let Ok(state) = self.parse_pool_state(data) {
             let mut w = self.state.write().await;
             // We need to convert Dex generic PoolState back to PumpFunState or just store PumpFunState
             // For now, let's just parse locally as before if we want to keep specific state
             // Or better, let's keep the specific state parsing logic here but structured.
             if data.len() >= std::mem::size_of::<PumpFunState>() {
                 if let Ok(pf_state) = bytemuck::try_from_bytes::<PumpFunState>(&data[..std::mem::size_of::<PumpFunState>()]) {
                     *w = Some(*pf_state);
                 }
             }
        }
    }
}

#[async_trait]
impl DexAdapter for PumpFunAdapter {
    fn program_id(&self) -> Pubkey {
        Pubkey::from_str(programs::PUMPFUN).unwrap_or_default()
    }

    async fn build_swap_instruction(&self, params: &SwapParams) -> Result<Instruction> {
         let program_id = self.program_id();
         let accounts = self.get_swap_accounts(params)?;

         // Mock Instruction Data (Buy/Sell discriminator + amount)
         // In prod, use borsh or specific layout
         let mut data = vec![0u8; 8]; // Discriminator placeholder
         data.extend_from_slice(&params.amount_in.to_le_bytes()); // Amount In
         data.extend_from_slice(&params.minimum_amount_out.to_le_bytes()); // Min Amount Out

         Ok(Instruction {
             program_id,
             accounts,
             data,
         })
    }

    async fn simulate_swap(&self, params: &SwapParams) -> Result<SwapSimulation> {
        let state_guard = self.state.read().await;

        let state = match *state_guard {
            Some(s) => s,
            None => {
                // Fallback / Mock logic
                let amount_out = (params.amount_in as f64 * 0.9) as u64;
                return Ok(SwapSimulation {
                    expected_output: amount_out,
                    price_impact_bps: 1000,
                    fee: 5000, // Dummy fee
                });
            }
        };

        // Bonding constant product logic
        let v_token = state.virtual_token_reserves as u128;
        let v_sol = state.virtual_sol_reserves as u128;

        if v_token == 0 || v_sol == 0 {
             return Err(DexError::SimulationFailed("Pool reserves empty".into()).into());
        }

        let k = v_token.checked_mul(v_sol).ok_or(DexError::SimulationFailed("Overflow k".into()))?;
        let amount_in = params.amount_in as u128;

        // Assuming Buy (Input SOL -> Output Token)
        let new_v_sol = v_sol.checked_add(amount_in).ok_or(DexError::SimulationFailed("Overflow SOL".into()))?;
        if new_v_sol == 0 { return Err(DexError::SimulationFailed("Zero SOL reserve".into()).into()); }

        let new_v_token = k / new_v_sol;
        let amount_out = v_token.checked_sub(new_v_token).ok_or(DexError::SimulationFailed("Underflow Token".into()))? as u64;

        // Price Impact
        let spot = v_sol as f64 / v_token as f64;
        let effective = amount_in as f64 / amount_out as f64;
        let impact_pct = ((effective - spot) / spot) * 100.0;
        let impact_bps = (impact_pct * 100.0) as u16;

        Ok(SwapSimulation {
            expected_output: amount_out,
            price_impact_bps: impact_bps,
            fee: params.amount_in / 100, // 1% fee mock
        })
    }

    fn parse_pool_state(&self, data: &[u8]) -> Result<PoolState> {
        if data.len() < std::mem::size_of::<PumpFunState>() {
            return Err(DexError::SimulationFailed("Data too short".into()).into());
        }
        let pf_state = bytemuck::try_from_bytes::<PumpFunState>(&data[..std::mem::size_of::<PumpFunState>()])
            .map_err(|_| DexError::SimulationFailed("Cast failed".into()))?;

        Ok(PoolState {
            base_reserve: pf_state.virtual_token_reserves,
            quote_reserve: pf_state.virtual_sol_reserves,
            fee_bps: 100, // Pumpfun usually 1%
        })
    }

    fn get_swap_accounts(&self, params: &SwapParams) -> Result<Vec<AccountMeta>> {
        Ok(vec![
            AccountMeta::new(params.user, true),
            AccountMeta::new(params.input_mint, false), // or bonding curve account
            AccountMeta::new(params.output_mint, false), // or bonding curve account
             // Real implementation needs specific bonding curve addresses derived from mint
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
    async fn test_pumpfun_simulation() {
        let rpc_config = RpcConfig { url: "http://localhost".to_string(), commitment: "confirmed".to_string() };
        let client = SolmmRpcClient::create(&rpc_config);
        let adapter = PumpFunAdapter::new(client);

        // Inject simulated state
        let mut state = PumpFunState::default();
        state.virtual_sol_reserves = 30_000_000_000;
        state.virtual_token_reserves = 1_000_000_000_000_000;

        let bytes = bytemuck::bytes_of(&state);
        adapter.update_state(bytes).await;

        let params = SwapParams {
            input_mint: Pubkey::new_unique(),
            output_mint: Pubkey::new_unique(),
            amount_in: 1_000_000_000,
            minimum_amount_out: 0,
            slippage_bps: 50,
            user: Pubkey::new_unique(),
            pool: None,
        };

        let sim = adapter.simulate_swap(&params).await.unwrap();

        assert!(sim.expected_output > 0);
        assert!(sim.price_impact_bps > 0);
    }
}
