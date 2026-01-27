use std::collections::HashMap;
use solana_sdk::{
    instruction::Instruction,
    pubkey::Pubkey,
};
use anyhow::{Result, anyhow};
use crate::dex::{
    adapter::DexAdapter,
    types::SwapParams,
};
// use crate::rpc::CreateRpcClient;
// We might need RPC client here for detection if not passed in context.
// Amendment 3 says "detect_dex_type" uses "rpc_client".
// We'll assume DexManager holds the adapters and maybe reference to RPC or just logic.
// The user snippet suggests "detect_dex_type" calls "rpc_client.get_account".
// We'll need to pass RPC client to methods or struct.

#[derive(Debug, Clone, Copy, Hash, Eq, PartialEq)]
pub enum DexType {
    Raydium,
    Pumpfun,
    Phoenix,
    Orca,
    PumpSwap,
    Router,
}

pub struct DexManager {
    adapters: HashMap<DexType, Box<dyn DexAdapter>>,
}

impl DexManager {
    pub fn new() -> Self {
        Self { adapters: HashMap::new() }
    }

    pub fn register_adapter(&mut self, dex_type: DexType, adapter: Box<dyn DexAdapter>) {
        self.adapters.insert(dex_type, adapter);
    }

    /// Builds swap instruction using appropriate adapter
    pub async fn build_swap(
        &self,
        dex_type: DexType,
        params: &SwapParams,
    ) -> Result<Instruction> {
        let adapter = self.adapters.get(&dex_type)
            .ok_or_else(|| anyhow!("DEX adapter not found for {:?}", dex_type))?;

        adapter.build_swap_instruction(params).await
    }

    /// Simulates a swap to get expected output
    pub async fn simulate_swap(
        &self,
        dex_type: DexType,
        params: &SwapParams,
    ) -> Result<crate::dex::types::SwapSimulation> {
        let adapter = self.adapters.get(&dex_type)
            .ok_or_else(|| anyhow!("DEX adapter not found for {:?}", dex_type))?;

        adapter.simulate_swap(params).await
    }
}
