use crate::dex::adapter::DexAdapter;
use crate::dex::types::{SwapParams, SwapSimulation, PoolState};
use crate::dex::error::DexError;
use crate::constants::{programs, tokens};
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
use solana_sdk::pubkey;

mod constants {
    use super::*;
    pub const GLOBAL: Pubkey = pubkey!("4wTV1YmiEkRvAtNtsSGPtUrqryQMe5fcyTorjwodCbx9");
    pub const FEE_RECIPIENT: Pubkey = pubkey!("CebN5WGQ4jvEPvsVU4EoHEPGzquyBiy4uTuGQKUDEWR");
    pub const EVENT_AUTHORITY: Pubkey = pubkey!("Ce6TQqeHC9p8KetsN6JsjHK7UTZk7nasjjnr7XxXp9F1");
    pub const FEE_BPS: u64 = 100; // 1%
}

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

#[derive(Clone)]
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
    pub fn get_swap_accounts(&self, params: &SwapParams) -> Result<tinyvec::TinyVec<[AccountMeta; 8]>> {
        use spl_associated_token_account::get_associated_token_address;

        let program_id = self.program_id();
        let mint = if params.input_mint == tokens::WSOL {
            params.output_mint
        } else {
            params.input_mint
        };

        // 1. Derive Bonding Curve PDA
        let (bonding_curve, _) = Pubkey::find_program_address(&[b"bonding-curve", mint.as_ref()], &program_id);

        // 2. Derive Associated Bonding Curve (ATA of BC for the Mint)
        let associated_bonding_curve = get_associated_token_address(&bonding_curve, &mint);

        // 3. Constants
        let global = constants::GLOBAL;
        let fee_recipient = constants::FEE_RECIPIENT;
        let event_authority = constants::EVENT_AUTHORITY;
        let rent = solana_sdk::sysvar::rent::id();
        let token_program = spl_token::id();

        // 4. Resolve ATA for User
        let user_token_account = get_associated_token_address(&params.user, &mint);

        let mut accounts = tinyvec::TinyVec::new();

        // PumpFun Buy Expects:
        // [Global, FeeRecipient, Mint, BondingCurve, AssociatedBondingCurve, AssociatedUser, User, System, Token, Rent, EventAuth, Program]

        accounts.push(AccountMeta::new_readonly(global, false));
        accounts.push(AccountMeta::new(fee_recipient, false));
        accounts.push(AccountMeta::new_readonly(mint, false));
        accounts.push(AccountMeta::new(bonding_curve, false));
        accounts.push(AccountMeta::new(associated_bonding_curve, false));
        accounts.push(AccountMeta::new(user_token_account, false));
        accounts.push(AccountMeta::new(params.user, true));
        accounts.push(AccountMeta::new_readonly(system_program::id(), false));
        accounts.push(AccountMeta::new_readonly(token_program, false));
        accounts.push(AccountMeta::new_readonly(rent, false));
        accounts.push(AccountMeta::new_readonly(event_authority, false));
        accounts.push(AccountMeta::new_readonly(program_id, false));

        Ok(accounts)
    }
}

#[async_trait]
impl DexAdapter for PumpFunAdapter {
    fn program_id(&self) -> Pubkey {
        programs::PUMPFUN
    }

    async fn build_swap_instruction(&self, params: &SwapParams) -> Result<Instruction> {
         let program_id = self.program_id();
         let accounts_tv = self.get_swap_accounts(params)?;
         let accounts = accounts_tv.to_vec();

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
            None => return Err(DexError::SimulationFailed("PumpFun Pool state not available. Call update_state() first.".into()).into()),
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
            fee: params.amount_in * constants::FEE_BPS / 10000,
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
    fn get_swap_accounts(&self, params: &SwapParams) -> Result<tinyvec::TinyVec<[AccountMeta; 8]>> {
        self.get_swap_accounts(params)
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
            oracle: None,
        };

        let sim = adapter.simulate_swap(&params).await.unwrap();

        assert!(sim.expected_output > 0);
        assert!(sim.price_impact_bps > 0);
    }
}
