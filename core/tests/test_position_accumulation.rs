//! Integration test that proves BUG #1: Position Overwrite Instead of Accumulation
//!
//! This test FAILS on the current code and will PASS after applying the fix.
//!
//! Run with: cargo test -p solmm-core --test test_position_accumulation -- --nocapture

use solmm_core::config::AppConfig;
use solmm_core::risk::manager::RiskManager;
use solana_sdk::pubkey::Pubkey;
use std::sync::Arc;

/// Demonstrates that position updates should accumulate, not overwrite.
///
/// Scenario:
/// - Max position limit: 15 SOL
/// - Trade 1: Buy 5 SOL worth of Token A
/// - Trade 2: Buy 8 SOL worth of Token A
/// - Expected total exposure: 13 SOL
/// - Trade 3: Attempt to buy 5 SOL more (should fail: 13 + 5 = 18 > 15)
///
/// BUG: Current code overwrites to 8 SOL instead of accumulating to 13 SOL,
/// so Trade 3 incorrectly passes (8 + 5 = 13 < 15).
#[tokio::test]
async fn test_position_should_accumulate_not_overwrite() {
    // Note: This test requires a way to inspect internal state.
    // For now, we test indirectly via the risk check behavior.

    let config = AppConfig::load().expect("Failed to load config");

    // Override max position to 15 SOL for this test
    // In production test, we'd use a test config builder
    let rpc_client = Arc::new(solana_client::nonblocking::rpc_client::RpcClient::new("http://localhost:8899".to_string()));
    let wallet_manager = Arc::new(solmm_core::wallet::manager::WalletManager::new());
    let risk_manager = RiskManager::new(Arc::new(config), rpc_client, wallet_manager).await;

    let token_a = Pubkey::new_unique();

    // Trade 1: 5 SOL
    risk_manager.update_position(token_a, 5_000_000_000, 5.0).await;

    // Trade 2: 8 SOL
    risk_manager.update_position(token_a, 8_000_000_000, 8.0).await;

    // At this point:
    // - EXPECTED (correct): position.value_sol = 13.0
    // - ACTUAL (bug): position.value_sol = 8.0

    // Trade 3: Attempt 5 SOL more
    // With max_position_size_sol = 10.0 (default), this should:
    // - FAIL if position correctly shows 13 SOL (13 + 5 = 18 > 10)
    // - PASS (incorrectly) if position shows 8 SOL (8 + 5 = 13 > 10, still fails)

    // Let's use a more precise test: after two 6 SOL trades, a 1 SOL trade should fail
    let token_b = Pubkey::new_unique();

    // Trade 1: 6 SOL (within 10 SOL default limit)
    risk_manager.check_trade_risk(token_b, 6.0).await.expect("First trade should pass");
    risk_manager.update_position(token_b, 6_000_000_000, 6.0).await;

    // Trade 2: 6 SOL (6 + 6 = 12 > 10 limit, but BUG will allow if check runs before update)
    // With the bug, position shows 6 SOL, so 6 + 6 = 12 > 10 should fail
    // Actually this should fail even with the bug, let's adjust...

    // Better test: Trade 1 = 4 SOL, Trade 2 = 4 SOL
    let token_c = Pubkey::new_unique();

    // Trade 1: 4 SOL
    risk_manager.check_trade_risk(token_c, 4.0).await.expect("4 SOL trade should pass");
    risk_manager.update_position(token_c, 4_000_000_000, 4.0).await;

    // Trade 2: 4 SOL - with correct accumulation, total = 8 SOL (passes 10 limit)
    // Bug: position = 4 (overwritten), so check passes
    risk_manager.check_trade_risk(token_c, 4.0).await.expect("Second 4 SOL trade should pass");
    risk_manager.update_position(token_c, 4_000_000_000, 4.0).await;

    // Trade 3: 4 SOL
    // CORRECT behavior: 8 + 4 = 12 > 10, should FAIL
    // BUG behavior: 4 (overwritten) + 4 = 8 < 10, PASSES incorrectly
    let third_trade_result = risk_manager.check_trade_risk(token_c, 4.0).await;

    assert!(
        third_trade_result.is_err(),
        "BUG CONFIRMED: Third 4 SOL trade should fail (total 12 > 10 limit), \
         but passed because position was overwritten to 4 instead of accumulated to 8"
    );
}

/// Verifies the fix works correctly
#[tokio::test]
async fn test_position_accumulation_after_fix() {
    let config = AppConfig::load().expect("Failed to load config");
    let rpc_client = Arc::new(solana_client::nonblocking::rpc_client::RpcClient::new("http://localhost:8899".to_string()));
    let wallet_manager = Arc::new(solmm_core::wallet::manager::WalletManager::new());
    let risk_manager = RiskManager::new(Arc::new(config), rpc_client, wallet_manager).await;

    let token = Pubkey::new_unique();

    // After fix: Two 4 SOL updates should result in 8 SOL total position
    risk_manager.update_position(token, 4_000_000_000, 4.0).await;
    risk_manager.update_position(token, 4_000_000_000, 4.0).await;

    // A subsequent 4 SOL trade should fail (8 + 4 = 12 > 10 default limit)
    // This test documents the EXPECTED behavior after the fix is applied
    let result = risk_manager.check_trade_risk(token, 4.0).await;

    // This assertion is what we WANT to pass after the fix
    // Currently it will fail (demonstrating the bug)
    assert!(
        result.is_err(),
        "After fix: 4 SOL trade should fail when position is already at 8 SOL"
    );
}
