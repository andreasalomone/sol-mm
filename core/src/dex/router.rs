use crate::dex::adapter::DexAdapter;
use crate::dex::types::{SwapParams, SwapSimulation, PoolState};
use crate::dex::error::DexError;
use async_trait::async_trait;
use solana_sdk::{
    instruction::{Instruction, AccountMeta},
    pubkey::Pubkey,
    system_program,
    sysvar,
};
use std::str::FromStr;
use anyhow::{Result, anyhow};
use borsh::BorshSerialize;
use crate::dex::pumpfun::PumpFunAdapter;
use std::sync::Arc;

// We assume we have shared types or we redefine the enum instruction data here
// For now, manual serialization to match the program
#[derive(BorshSerialize)]
enum RouterInstruction {
    BuyAndSellPercent {
        amount_in: u64,
        min_sol_out_buy: u64,
        percent_sell_bps: u16,
        min_sol_out_sell: u64,
        dex_discriminator: u8,
    },
}

pub struct RouterAdapter {
    program_id: Pubkey,
    dex_adapter: Arc<PumpFunAdapter>,
}

impl RouterAdapter {
    pub fn new(program_id_str: &str, dex_adapter: Arc<PumpFunAdapter>) -> Self {
        Self {
            program_id: Pubkey::from_str(program_id_str).unwrap_or_default(),
            dex_adapter,
        }
    }
}

#[async_trait]
impl DexAdapter for RouterAdapter {
    fn program_id(&self) -> Pubkey {
        self.program_id
    }

    async fn build_swap_instruction(&self, params: &SwapParams) -> Result<Instruction> {
         // This adapter is special. It constructs the Router Instruction which wraps the DEX instruction.

         // HARDCODED for demonstration: Buy X, Sell 50%.
         let percent_sell_bps = 5000;

         // Get base accounts for PumpFun using the shared adapter logic
         // Note: this call will succeed because we made get_swap_accounts public
         let pumpfun_accounts_tv = self.dex_adapter.get_swap_accounts(params)?;

         let pumpfun_accounts = pumpfun_accounts_tv.to_vec();

         // Router expects: [User, UserSource, UserToken] + [CPI Accounts...]
         let mut accounts = Vec::new();
         // 0. User (Signer)
         accounts.push(AccountMeta::new(params.user, true));
         // 1. User Source (User) (Writable)
         accounts.push(AccountMeta::new(params.user, true));
         // 2. User Token Account
         use spl_associated_token_account::get_associated_token_address;
         let ata = get_associated_token_address(&params.user, &params.output_mint); // Assuming Buy = Output is Token
         accounts.push(AccountMeta::new(ata, false));

         // Append PumpFun accounts for CPI
         // Note: Processor expects them In Order.
         // PumpFunAdapter's current implementation is: [User, Input, Output, System]
         // We append these.
         accounts.extend(pumpfun_accounts);

         // append program id of pumpfun at the end
         accounts.push(AccountMeta::new_readonly(self.dex_adapter.program_id(), false));

         let data = RouterInstruction::BuyAndSellPercent {
             amount_in: params.amount_in,
             min_sol_out_buy: 0, // Slippage logic needs enhancement
             percent_sell_bps,
             min_sol_out_sell: 0,
             dex_discriminator: 0, // PumpFun
         };

         // Serialize data
         let mut ix_data = Vec::new();
         data.serialize(&mut ix_data).map_err(|e| anyhow!("Borsh serialize failed: {}", e))?;

         Ok(Instruction {
             program_id: self.program_id,
             accounts,
             data: ix_data,
         })
    }

    async fn simulate_swap(&self, _params: &SwapParams) -> Result<SwapSimulation> {
        Err(anyhow!("Simulation not supported for Router Adapter"))
    }

    fn parse_pool_state(&self, _data: &[u8]) -> Result<PoolState> {
        Err(DexError::SimulationFailed("Router adapter does not parse pool state directly".into()).into())
    }

    fn get_swap_accounts(&self, params: &SwapParams) -> Result<tinyvec::TinyVec<[AccountMeta; 8]>> {
        // Return full list of accounts expected by Router
        let mut accounts = tinyvec::TinyVec::new();
        accounts.push(AccountMeta::new(params.user, true));
        accounts.push(AccountMeta::new(params.user, true)); // Source

        use spl_associated_token_account::get_associated_token_address;
        let ata = get_associated_token_address(&params.user, &params.output_mint);
        accounts.push(AccountMeta::new(ata, false));

        // PumpFun accounts
        let pumpfun_accounts = self.dex_adapter.get_swap_accounts(params)?;
        accounts.extend(pumpfun_accounts);

        // Program ID
        accounts.push(AccountMeta::new_readonly(self.dex_adapter.program_id(), false));

        Ok(accounts)
    }
}
