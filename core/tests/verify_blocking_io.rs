use solmm_core::risk::manager::RiskManager;
use solmm_core::config::AppConfig;
use solana_sdk::pubkey::Pubkey;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::time::sleep;

#[tokio::test]
async fn test_risk_manager_blocks_runtime() {
    // 1. Setup
    // Ensure we can load config, or mock it if possible.
    // Since AppConfig::load() reads from disk/env, we might check if it works in test env.
    // If not, we might need a way to construct AppConfig manually or use a default.
    // For now assuming AppConfig::load() works or we can mock it.
    // Actually, looking at the code, RiskManager takes Arc<AppConfig>.

    // Attempt to load config, or use a dummy config if that fails (to avoid test setup issues irrelevant to the bug)
    // We'll try to rely on the default/load.
    let config = Arc::new(AppConfig::load().expect("Failed to load config"));
    // Note: AppConfig::default() might not exist, need to check.
    // If it doesn't, we'll need to construct it. But let's try assuming it works or the test environment has config.

    let rpc_client = Arc::new(solana_client::nonblocking::rpc_client::RpcClient::new("http://localhost:8899".to_string()));
    let wallet_manager = Arc::new(solmm_core::wallet::manager::WalletManager::new());
    let manager = Arc::new(RiskManager::new(config, rpc_client, wallet_manager).await);
    let mint = Pubkey::new_unique();

    // 2. Spawn a Heartbeat Monitor
    let heartbeat_handle = tokio::spawn(async move {
        let mut last_tick = Instant::now();
        let mut max_gap = Duration::from_micros(0);

        for _ in 0..10 {
            sleep(Duration::from_millis(10)).await;
            let now = Instant::now();
            let gap = now.duration_since(last_tick);
            // Expected gap is ~10ms. If it's much larger, we were blocked.
            // We subtract the sleep duration to see the *excess* delay.
            if gap > max_gap { max_gap = gap; }
            last_tick = now;
        }
        max_gap
    });

    // 3. Trigger the Blocking I/O
    // The bug report says std::fs::write is called.
    // We need to make sure the write actually happens (and is somewhat heavy? even a small write blocks).
    // check_and_reserve calls save_state.
    for _ in 0..50 {
         let _ = manager.check_and_reserve(mint, 1.0, 1_000).await;
    }

    // 4. Assert
    let max_gap = heartbeat_handle.await.unwrap();
    println!("Max Heartbeat Gap: {:?}", max_gap);

    // If blocking, gap will be > 10ms significantly.
    // 20ms provides a safe buffer for normal scheduling jitter.
    // If std::fs::write blocks, even on SSD, 50 writes might surely exceed 20ms gap at least once
    // or cumulatively affect the loop?
    // Actually the gap is per iteration. If one write takes 5ms, 10ms sleep + 5ms = 15ms.
    // If we do 50 writes in the main task, and they compete for the thread?
    // Wait, tokio::spawn spawns on the thread pool.
    // If we use #[tokio::test], it might be single threaded or multi-threaded runtime.
    // By default #[tokio::test] creates a single truncated runtime? Or multi?
    // Usually multi-threaded unless specified flavor="current_thread".
    // If multi-threaded, blocking one thread might not block the heartbeat thread
    // unless we have few threads or they contend for the same resource (GIL-like? No).
    // BUT, std::fs functions are blocking. If the runtime has 1 worker, it freezes.
    // If it has N workers, it freezes 1. The heartbeat might get lucky and run on another.
    // To ensure reproduction we might want `flavor = "current_thread"` or
    // assume the contention is high enough.
    // The report says: "blocking the worker thread halts all other tasks on that thread".

    // We will assert failure first. If it passes (false negative), we might need to tune it.

    assert!(
        max_gap < Duration::from_millis(20),
        "CRITICAL: Async runtime blocked for {:?}. std::fs::write is halting the system.",
        max_gap
    );
}
