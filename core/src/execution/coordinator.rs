use crate::execution::types::{JitoBundle, JitoPacket, JITO_DONT_FRONT};
use crate::execution::jito::JitoClient;
use crate::execution::reconciliation::ExecutionReconciler;
use crate::config::ExecutionConfig;
use crate::wallet::manager::WalletManager;
use crate::constants::jito::TIP_ACCOUNTS;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use log::{info, warn, error};
use solana_sdk::transaction::Transaction;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::system_instruction;
use solana_sdk::signer::Signer;
use std::str::FromStr;
use solana_client::nonblocking::rpc_client::RpcClient;
use solana_sdk::instruction::AccountMeta;

pub struct MultiBundleCoordinator {
    config: ExecutionConfig,
    jito_client: Arc<JitoClient>,
    #[allow(dead_code)]
    reconciler: ExecutionReconciler,
    wallet_manager: Arc<WalletManager>,
    rpc_client: Arc<RpcClient>,
}

impl MultiBundleCoordinator {
    pub fn new(
        config: ExecutionConfig,
        jito_client: Arc<JitoClient>,
        reconciler: ExecutionReconciler,
        wallet_manager: Arc<WalletManager>,
        rpc_client: Arc<RpcClient>,
    ) -> Self {
        Self {
            config,
            jito_client,
            reconciler,
            wallet_manager,
            rpc_client,
        }
    }

    /// Submits a batch of bundles targeting a specific slot with separate tip transactions
    pub async fn submit_coordinated_bundles(
        &self,
        bundles: Vec<JitoBundle>,
        current_slot: u64,
    ) -> Result<Vec<String>> {
        let target_slot = current_slot + self.config.slot_tolerance.0;
        let mut bundle_ids = Vec::new();

        info!("Coordinator: Submitting {} bundles targeting slot {}", bundles.len(), target_slot);

        let mut handles = vec![];

        // Pre-fetch blockhash if possible, but for multiple bundles spaced out,
        // fetching inside might be safer for freshness, though reduced perf.
        // For now, fetch once for the batch to ensure atomicity/same block target if close enough.
        // Rule 1: KISS.
        let blockhash = self.rpc_client.get_latest_blockhash().await
            .map_err(|e| anyhow!("Failed to get blockhash for tip tx: {}", e))?;

        for (idx, bundle) in bundles.into_iter().enumerate() {
            let jito_client = self.jito_client.clone();
            let wallet_manager = self.wallet_manager.clone();
            let config = self.config.clone();

            // Jito Tip Account Selection (Random or Round Robin)
            // Implementation: Simple Random from constants
            // We need to access constants, but they are in another module.
            // Using a hardcoded one or parsing from constant array string for MVP.
            // TIP_ACCOUNTS is [&str].
            let tip_account_str = TIP_ACCOUNTS[rand::random::<usize>() % TIP_ACCOUNTS.len()];
            let tip_account = Pubkey::from_str(tip_account_str).unwrap();

            // Default Payer = First Wallet (Rule: KISS)
            // In a real system, we might want specific payers.
            let payer_key = wallet_manager.get_wallets().first()
                .ok_or_else(|| anyhow!("No wallets available for tip payment"))?
                .pubkey();

            let spacing = self.config.bundle_spacing_ms;

            let handle = tokio::spawn(async move {
                if idx > 0 {
                    tokio::time::sleep(tokio::time::Duration::from_millis(spacing)).await;
                }

                // Calculate Tip
                let tip_multiplier = 1.0 + (idx as f64 * config.tip_escalation.0);
                let tip_lamports = (config.jito_tip.0 as f64 * tip_multiplier) as u64;

                // Create Tip Transaction
                // We use the PRE-FETCHED blockhash. If the spacing is large (e.g. > 1 min), this is bad.
                // But for HFT bundle spreads (< 1s), it's fine.
                let tip_tx = match wallet_manager.create_tip_transaction(
                    &payer_key,
                    &tip_account,
                    tip_lamports,
                    blockhash
                ) {
                    Ok(tx) => tx,
                    Err(e) => return Err(anyhow!("Failed to create tip tx: {}", e)),
                };

                let tip_packet = JitoPacket::new(tip_tx)?;

                // Reconstruct Bundle
                let mut new_packets = bundle.0.clone();
                new_packets.push(tip_packet);

                let final_bundle = JitoBundle::new(new_packets)
                    .map_err(|e| anyhow!("Bundle construction failed: {}", e))?;

                jito_client.send_bundle_with_slot_target(&final_bundle, target_slot).await
                    .map_err(|e| anyhow::anyhow!(e))
            });

            handles.push(handle);
        }

        let results = futures::future::join_all(handles).await;

        let mut last_error = None;

        for (idx, join_result) in results.into_iter().enumerate() {
            match join_result {
                Ok(send_result) => match send_result {
                    Ok(id) => {
                         info!("Bundle {} submitted. ID: {}", idx, id);
                         bundle_ids.push(id);
                    },
                    Err(e) => {
                         warn!("Failed to submit bundle {}: {}", idx, e);
                         last_error = Some(e);
                    }
                },
                Err(e) => {
                     warn!("Task join error for bundle {}: {}", idx, e);
                     last_error = Some(anyhow::Error::new(e));
                }
            }
        }

        if bundle_ids.is_empty() {
             if let Some(e) = last_error {
                 return Err(e);
             }
             return Err(anyhow!("All bundles failed"));
        }

        Ok(bundle_ids)
    }

    /// Submits a batch of transactions by splitting them into multiple Jito bundles.
    /// This is used for multi-wallet bundling where we want many transactions to land concurrently.
    pub async fn submit_transaction_batch(
        &self,
        packets: Vec<JitoPacket>,
        current_slot: u64,
    ) -> Result<Vec<String>> {
        let target_slot = current_slot + self.config.slot_tolerance.0;
        let mut bundle_ids = Vec::new();
        let mut last_error = None;

        // Rule: Jito bundles max 5 packets.
        // With Frontrunning Protection: [ProtectionTx, Trade1, Trade2, Trade3, TipTx]
        // Max 3 trades per bundle.
        let chunks: Vec<_> = packets.chunks(3).map(|c| c.to_vec()).collect();
        info!("Coordinator: Submitting {} transactions in {} bundles with Jito Protection", packets.len(), chunks.len());

        let mut handles = vec![];

        let blockhash = self.rpc_client.get_latest_blockhash().await
            .map_err(|e| anyhow!("Failed to get blockhash for tip tx: {}", e))?;

        for (idx, chunk) in chunks.into_iter().enumerate() {
            let mut packets_in_bundle = chunk;
            let jito_client = self.jito_client.clone();
            let wallet_manager = self.wallet_manager.clone();
            let config = self.config.clone();

            // Tip Account selection
            let tip_account_str = TIP_ACCOUNTS[rand::random::<usize>() % TIP_ACCOUNTS.len()];
            let tip_account = Pubkey::from_str(tip_account_str).unwrap();

             // Default Payer
            let payer_key = wallet_manager.get_wallets().first()
                .ok_or_else(|| anyhow!("No wallets available for tip payment"))?
                .pubkey();

            let spacing = self.config.bundle_spacing_ms;

            let handle = tokio::spawn(async move {
                if idx > 0 {
                    tokio::time::sleep(tokio::time::Duration::from_millis(spacing / 2)).await;
                }

                // Tip Calculation
                let tip_multiplier = 1.0 + (idx as f64 * config.tip_escalation.0);
                let tip_lamports = (config.jito_tip.0 as f64 * tip_multiplier) as u64;

                let tip_tx = match wallet_manager.create_tip_transaction(
                    &payer_key,
                    &tip_account,
                    tip_lamports,
                    blockhash
                ) {
                    Ok(tx) => tx,
                    Err(e) => return Err(anyhow!("Failed to create tip tx: {}", e)),
                };

                // Create Protection Transaction (JitoDontFront)
                let protection_ix = system_instruction::transfer(&payer_key, &payer_key, 0);
                let mut instruction = protection_ix;
                instruction.accounts.push(AccountMeta::new_readonly(Pubkey::from_str(JITO_DONT_FRONT).unwrap(), false));

                let payer_kp = wallet_manager.get_keypair(&payer_key)
                    .ok_or_else(|| anyhow!("Payer keypair not found"))?;

                let protection_tx = Transaction::new_signed_with_payer(
                    &[instruction],
                    Some(&payer_key),
                    &[payer_kp],
                    blockhash
                );
                let protection_packet = JitoPacket::new(protection_tx)?;

                let mut bundle_packets = Vec::with_capacity(5);
                bundle_packets.push(protection_packet);
                bundle_packets.extend(packets_in_bundle);

                let tip_packet = JitoPacket::new(tip_tx)?;
                bundle_packets.push(tip_packet);

                let bundle = JitoBundle::new(bundle_packets).map_err(|e| anyhow::anyhow!("Bundle creation failed: {}", e))?;

                // Retry Logic
                let mut attempts = 0;
                loop {
                    attempts += 1;
                    match jito_client.send_bundle_with_slot_target(&bundle, target_slot).await {
                        Ok(id) => return Ok(id),
                        Err(e) => {
                             if attempts >= 3 {
                                 return Err(anyhow::anyhow!("Failed after 3 attempts: {}", e));
                             }
                             // Exponential backoff: 50ms, 100ms, ...
                             tokio::time::sleep(tokio::time::Duration::from_millis(50 * 2u64.pow(attempts - 1))).await;
                        }
                    }
                }
            });

            handles.push(handle);
        }

        let results = futures::future::join_all(handles).await;

        for (idx, join_result) in results.into_iter().enumerate() {
            match join_result {
                Ok(send_result) => match send_result {
                    Ok(id) => {
                        info!("Batch Bundle {} submitted. ID: {}", idx, id);
                        bundle_ids.push(id);
                    },
                    Err(e) => {
                        warn!("Failed to submit batch bundle {}: {}", idx, e);
                        last_error = Some(e);
                    }
                },
                Err(e) => {
                    warn!("Task join error for batch bundle {}: {}", idx, e);
                    last_error = Some(anyhow::Error::new(e));
                }
            }
        }

        if bundle_ids.is_empty() && !packets.is_empty() {
            if let Some(e) = last_error {
                return Err(e);
            }
            return Err(anyhow::anyhow!("All bundles in batch failed to submit"));
        }

        Ok(bundle_ids)
    }
}
