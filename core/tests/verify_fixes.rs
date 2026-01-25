use solmm_core::risk::manager::RiskManager;
use solmm_core::config::AppConfig;
use solana_sdk::pubkey::Pubkey;
use std::sync::Arc;
use std::fs;
use std::path::Path;

#[tokio::test]
async fn test_risk_persistence() {
    let state_file = ".solmm_risk_state.json";
    // Cleanup before test
    if Path::new(state_file).exists() {
        let _ = fs::remove_file(state_file);
    }

    // Load default config (ensure default values are used)
    let config = Arc::new(AppConfig::load().unwrap_or_else(|_| {
        // Fallback if config file invalid, but load() has defaults
        // We can just construct a config manually if needed for test stability
        // But let's trust load() works or panic
        panic!("Config load failed");
    }));

    // 1. Create Manager A
    let manager_a = RiskManager::new(config.clone()).await;
    let mint = Pubkey::new_unique();

    // 2. Reserve exposure (5.0 SOL)
    // Default max is 10.0 SOL.
    manager_a.check_and_reserve(mint, 5.0, 5_000_000).await.expect("First reservation failed");

    // 3. Drop A (simulating app exit/restart)
    drop(manager_a);
    // Wait for async persistence to flush to disk
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;

    // 4. Create Manager B
    let manager_b = RiskManager::new(config.clone()).await;

    // 5. Verify exposure persists
    // Try to add 6.0 SOL -> Total 11.0 > 10.0 -> Should fail
    let result = manager_b.check_and_reserve(mint, 6.0, 6_000_000).await;

    assert!(result.is_err(), "Persistence failed: Manager B allowed over-exposure!");

    if let Err(e) = result {
        assert!(e.to_string().contains("Position size limit exceeded"), "Unexpected error: {}", e);
    }

    // Cleanup
    let _ = fs::remove_file(state_file);
}
