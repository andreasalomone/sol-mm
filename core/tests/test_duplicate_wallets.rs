use solmm_core::wallet::manager::WalletManager;
use solana_sdk::signer::keypair::{Keypair, write_keypair_file};
use solana_sdk::signer::Signer;
use tempfile::tempdir;

#[tokio::test]
async fn test_duplicate_wallets_are_deduplicated() {
    let dir = tempdir().unwrap();
    let kp = Keypair::new();
    let pubkey = kp.pubkey();

    // 1. Write the SAME keypair to two different files
    write_keypair_file(&kp, dir.path().join("wallet_1.json")).unwrap();
    write_keypair_file(&kp, dir.path().join("wallet_1_copy.json")).unwrap();

    // 2. Load wallets
    let mut manager = WalletManager::new();
    manager.load_from_directory(dir.path()).await.unwrap();

    // 3. Assertions
    let wallets = manager.get_wallets();
    assert_eq!(wallets.len(), 1, "Should verify only 1 unique wallet loaded");
    assert_eq!(wallets[0].pubkey(), pubkey);
}
