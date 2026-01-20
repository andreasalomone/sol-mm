use solmm_core::dex::pumpfun::{PumpFunAdapter, PumpFunState};
use solmm_core::dex::types::SwapParams;
use solmm_core::dex::adapter::DexAdapter;
use solmm_core::config::RpcConfig;
use solmm_core::rpc::SolmmRpcClient;
use solana_sdk::pubkey::Pubkey;

/// This test demonstrates that the fix for division-by-zero works correctly.
///
/// Expected behavior: Returns DexError::SimulationFailed (test passes)
#[tokio::test]
async fn test_pumpfun_quote_returns_error_on_zero_reserves() {
    let rpc_config = RpcConfig {
        url: "http://localhost".to_string(),
        commitment: "confirmed".to_string(),
    };
    let client = SolmmRpcClient::create(&rpc_config);
    let adapter = PumpFunAdapter::new(client);

    // Inject EMPTY pool state (zero reserves)
    let mut state = PumpFunState::default();
    state.virtual_sol_reserves = 0;  // ZERO
    state.virtual_token_reserves = 0;

    let bytes = bytemuck::bytes_of(&state);
    adapter.update_state(bytes).await;

    let params = SwapParams {
        input_mint: Pubkey::new_unique(),
        output_mint: Pubkey::new_unique(),
        amount_in: 1_000_000_000, // 1 SOL
        minimum_amount_out: 0,
        slippage_bps: 100,
        user: Pubkey::new_unique(),
        pool: None,
    };

    // With the fix: this returns Err(DexError::SimulationFailed(...))
    let result = adapter.simulate_swap(&params).await;

    assert!(
        result.is_err(),
        "Quote should fail gracefully on empty pool, not panic"
    );

    // Verify it's the expected error type
    let err_msg = result.unwrap_err().to_string();
    // "Pool reserves empty" is the message in current pumpfun.rs
    assert!(
        err_msg.contains("reserves empty") || err_msg.contains("depleted"),
        "Error should mention empty/depleted reserves, got: {}", err_msg
    );
}

/// Test with only one reserve at zero
#[tokio::test]
async fn test_pumpfun_quote_returns_error_on_partial_zero_reserves() {
    let rpc_config = RpcConfig {
        url: "http://localhost".to_string(),
        commitment: "confirmed".to_string(),
    };
    let client = SolmmRpcClient::create(&rpc_config);
    let adapter = PumpFunAdapter::new(client);

    // Only token reserves are zero
    let mut state = PumpFunState::default();
    state.virtual_sol_reserves = 30_000_000_000; // 30 SOL
    state.virtual_token_reserves = 0;  // ZERO

    let bytes = bytemuck::bytes_of(&state);
    adapter.update_state(bytes).await;

    let params = SwapParams {
        input_mint: Pubkey::new_unique(),
        output_mint: Pubkey::new_unique(),
        amount_in: 1_000_000_000,
        minimum_amount_out: 0,
        slippage_bps: 100,
        user: Pubkey::new_unique(),
        pool: None,
    };

    let result = adapter.simulate_swap(&params).await;

    assert!(
        result.is_err(),
        "Quote should fail when token reserves are zero"
    );
}
