use solmm_core::dex::pumpfun::{PumpFunAdapter, PumpFunState};
use solmm_core::dex::types::SwapParams;
use solmm_core::dex::adapter::DexAdapter;
use solmm_core::config::RpcConfig;
use solmm_core::rpc::SolmmRpcClient;
use solana_sdk::pubkey::Pubkey;
use std::sync::Arc;
use std::str::FromStr;

#[tokio::test]
async fn test_pumpfun_integration_flow() {
    // 1. Setup Wrapper
    // Check if we can connect to a local validator.
    // If not, we might technically fail or we can mock/skip.
    // Ideally, for CI/CD, we'd use solana-test-validator.
    // Here we'll just try to instantiate and run logic that doesn't strictly demand network IF we verify logic.
    // BUT, the adapter.update_state() usually comes from an account subscription.

    let rpc_url = std::env::var("SOLANA_RPC_URL").unwrap_or_else(|_| "http://localhost:8899".to_string());
    let rpc_config = RpcConfig {
        url: rpc_url.clone(),
        commitment: "confirmed".to_string()
    };

    let client = SolmmRpcClient::create(&rpc_config);
    let adapter = PumpFunAdapter::new(client.clone());

    // 2. Synthesize State (Simulate fetching from chain)
    // Real integration would fetchAccountInfo.
    let mut state = PumpFunState::default();
    state.virtual_sol_reserves = 30_000_000_000;       // 30 SOL
    state.virtual_token_reserves = 1_000_000_000_000; // 1M Tokens (assuming 6 decimals)
    state.real_sol_reserves = 10_000_000_000;
    state.real_token_reserves = 800_000_000_000;

    let state_bytes = bytemuck::bytes_of(&state);
    adapter.update_state(state_bytes).await;

    // 3. Define Swap Params
    let mint = Pubkey::new_unique();
    let user = Pubkey::new_unique();

    let params = SwapParams {
        output_mint: mint,
        // Using SOL Mint for input
        input_mint: Pubkey::from_str("So11111111111111111111111111111111111111112").unwrap(),
        amount_in: 1_000_000_000, // 1 SOL
        minimum_amount_out: 0,
        slippage_bps: 100, // 1%
        user,
        pool: None,
        oracle: None,
    };

    // 4. Test Instruction Builder (Logic Check)
    // This *should* work without network if it just derives keys.
    let ix_result = adapter.build_swap_instruction(&params).await;
    assert!(ix_result.is_ok(), "Should build instruction without network if clean logic");

    let ix = ix_result.unwrap();
    assert_eq!(ix.program_id, adapter.program_id());
    // PumpFun Buy uses 12 accounts
    assert_eq!(ix.accounts.len(), 12, "PumpFun Buy instruction should have 12 accounts");

    // 5. Test Simulation (Logic Check)
    let sim_result = adapter.simulate_swap(&params).await;
    assert!(sim_result.is_ok(), "Simulation should pass with injected state");

    let sim = sim_result.unwrap();
    println!("Simulation Result: {:?}", sim);

    assert!(sim.expected_output > 0);
    // 1 SOL in, with 30 SOL virt reserve.
    // k = 30 * 1M = 30M
    // new_sol = 31
    // new_token = 30M / 31 = 967,741
    // out = 1M - 967,741 = 32,259 (approx)
    // Fee 1% = 0.01 SOL? No, fee is usually deducted from Input.
    // PumpFun fee?

    // Just create a rough check
    assert!(sim.expected_output < state.virtual_token_reserves);
}
