use std::path::Path;
use std::collections::HashSet;
use std::fs;
use solana_sdk::signer::keypair::{Keypair, read_keypair_file};
use solana_sdk::signer::Signer;
use solana_sdk::pubkey::Pubkey;
use log::{info, warn};
use crate::wallet::error::WalletError;
use solana_sdk::transaction::Transaction;
use solana_sdk::system_instruction;
use solana_sdk::hash::Hash;

pub struct WalletManager {
    wallets: Vec<Keypair>,
}

impl Default for WalletManager {
    fn default() -> Self {
        Self::new()
    }
}

impl WalletManager {
    pub fn new() -> Self {
        Self { wallets: Vec::new() }
    }

    /// Loads all keypairs from a directory (non-recursive)
    /// Expects standard Solana JSON keypair files
    /// Audit Fix: Offloads blocking I/O to tokio thread pool (Rule 4)
    pub async fn load_from_directory<P: AsRef<Path>>(&mut self, dir: P) -> Result<usize, WalletError> {
        let dir_path = dir.as_ref().to_path_buf();

        if !dir_path.exists() {
            return Err(WalletError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("Directory not found: {}", dir_path.display())
            )));
        }

        let dir_path_clone = dir_path.clone();
        let new_wallets = tokio::task::spawn_blocking(move || {
            let mut loaded = Vec::new();
            let mut seen_pubkeys = HashSet::new();
            let entries = fs::read_dir(&dir_path_clone)?;

            for entry in entries {
                let entry = entry?;
                let path = entry.path();

                if path.is_file() {
                    if let Some(extension) = path.extension() {
                        if extension == "json" {
                            match read_keypair_file(&path) {
                                Ok(kp) => {
                                    if seen_pubkeys.insert(kp.pubkey()) {
                                        info!("Loaded wallet: {} from {}", kp.pubkey(), path.display());
                                        loaded.push(kp);
                                    } else {
                                        warn!("Skipping duplicate wallet: {} from {}", kp.pubkey(), path.display());
                                    }
                                },
                                Err(e) => {
                                    warn!("Failed to load keypair from {}: {}", path.display(), e);
                                    // We don't fail the whole batch, just warn
                                }
                            }
                        }
                    }
                }
            }
            Ok::<Vec<Keypair>, std::io::Error>(loaded)
        }).await.map_err(|e| WalletError::Io(std::io::Error::new(std::io::ErrorKind::Other, e)))??;

        let count = new_wallets.len();
        if count == 0 {
            return Err(WalletError::NoWalletsFound(dir_path.display().to_string()));
        }

        self.wallets.extend(new_wallets);
        Ok(count)
    }

    pub fn get_wallets(&self) -> &[Keypair] {
        &self.wallets
    }

    pub fn signers(&self) -> Vec<&dyn Signer> {
        self.wallets.iter().map(|k| k as &dyn Signer).collect()
    }

    pub fn get_keypair(&self, pubkey: &Pubkey) -> Option<&Keypair> {
        self.wallets.iter().find(|k| k.pubkey() == *pubkey)
    }

    /// Creates a signed transfer transaction for Jito tips
    pub fn create_tip_transaction(
        &self,
        payer: &Pubkey,
        tip_account: &Pubkey,
        lamports: u64,
        recent_blockhash: Hash
    ) -> Result<Transaction, WalletError> {
        let keypair = self.get_keypair(payer)
            .ok_or_else(|| WalletError::KeypairNotFound(payer.to_string()))?;

        let instruction = system_instruction::transfer(payer, tip_account, lamports);
        let tx = Transaction::new_signed_with_payer(
            &[instruction],
            Some(payer),
            &[keypair],
            recent_blockhash,
        );

        Ok(tx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;
    use solana_sdk::signer::keypair::write_keypair_file;

    #[tokio::test]
    async fn test_load_wallets() {
        let dir = tempdir().unwrap();

        // Create 3 dummy keypairs
        for i in 0..3 {
            let kp = Keypair::new();
            let file_path = dir.path().join(format!("wallet_{}.json", i));
            write_keypair_file(&kp, file_path).unwrap();
        }

        // Create a dummy non-json file
        fs::write(dir.path().join("readme.txt"), "ignore me").unwrap();

        let mut manager = WalletManager::new();
        let count = manager.load_from_directory(dir.path()).await.unwrap();

        assert_eq!(count, 3);
        assert_eq!(manager.get_wallets().len(), 3);
    }

    #[tokio::test]
    async fn test_empty_directory() {
        let dir = tempdir().unwrap();
        let mut manager = WalletManager::new();
        let result = manager.load_from_directory(dir.path()).await;

        assert!(matches!(result, Err(WalletError::NoWalletsFound(_))));
    }
}
