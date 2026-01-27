use solmm_core::config::AppConfig;
use solmm_core::risk::manager::RiskManager;
use solana_sdk::pubkey::Pubkey;
use std::sync::Arc;

#[tokio::test]
async fn test_risk_reservation_leaks_on_failure() {
    // 0. Cleanup previous state to ensure clean environment
    let _ = tokio::fs::remove_file(".solmm_risk_state.json").await;

    // 1. Setup Risk Manager with tight limits
    // We load defaults which give us a base valid config
    let mut config = AppConfig::load().expect("Failed to load default config");

    // Set limit to exactly 1.0 SOL for this test
    config.risk.max_position_size_sol = 1.0;
    // Ensure daily loss limit is high enough to not interfere
    // Ensure daily loss limit is high enough to not interfere
    config.risk.max_daily_loss_sol = 100.0;

    let rpc_client = Arc::new(solana_client::nonblocking::rpc_client::RpcClient::new("http://localhost:8899".to_string()));
    let wallet_manager = Arc::new(solmm_core::wallet::manager::WalletManager::new());
    let risk_manager = RiskManager::new(Arc::new(config), rpc_client, wallet_manager).await;
    let mint = Pubkey::new_unique();

    // 2. Attempt Trade #1 (Reserves 1.0 SOL)
    // In the real app, this happens in handle_swap
    let result = risk_manager.check_and_reserve(mint, 1.0, 1_000_000).await;
    assert!(result.is_ok(), "First reservation should succeed");

    // 3. Simulate Transaction Failure & Rollback (The Fix)
    // The application (main.rs) now calls rollback on failure.
    // We simulate that here to verify the Risk Manager correctly restores state.
    risk_manager.rollback(mint, 1.0, 1_000_000).await;

    // 4. Attempt Trade #2 (Retry)
    // Since we rolled back, the risk budget should be free again.
    let retry_result = risk_manager.check_and_reserve(mint, 1.0, 1_000_000).await;

    assert!(
        retry_result.is_ok(),
        "Risk capacity should be available after rollback! (If this fails, rollback logic is broken)"
    );
}
