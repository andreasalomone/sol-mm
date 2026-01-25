use crate::execution::types::{JitoBundle, JitoPacket};
use crate::execution::jito::JitoClient;
use crate::execution::reconciliation::ExecutionReconciler;
use crate::config::ExecutionConfig;
use crate::wallet::manager::WalletManager;
use crate::constants::jito::TIP_ACCOUNTS;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use log::{info, warn};
use solana_sdk::transaction::Transaction;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::system_instruction;
use solana_sdk::signer::Signer;
use std::str::FromStr;

pub struct MultiBundleCoordinator {
    config: ExecutionConfig,
    jito_client: Arc<JitoClient>,
    #[allow(dead_code)]
    reconciler: ExecutionReconciler,
    wallet_manager: Arc<WalletManager>,
}

impl MultiBundleCoordinator {
    pub fn new(
        config: ExecutionConfig,
        jito_client: Arc<JitoClient>,
        reconciler: ExecutionReconciler,
        wallet_manager: Arc<WalletManager>
    ) -> Self {
        Self {
            config,
            jito_client,
            reconciler,
            wallet_manager,
        }
    }

    /// Submits a batch of bundles targeting a specific slot with tip escalation
    pub async fn submit_coordinated_bundles(
        &self,
        bundles: Vec<JitoBundle>,
        current_slot: u64,
    ) -> Result<Vec<String>> {
        let target_slot = current_slot + self.config.slot_tolerance.0; // Simple target for MVP
        let mut bundle_ids = Vec::new();
        let mut last_error = None;

        info!("Coordinator: Submitting {} bundles targeting slot {}", bundles.len(), target_slot);

        // 2. Submit bundles with staggered timing and escalating tips (Amendment 2)
        let mut handles = vec![];

        for (idx, mut bundle) in bundles.into_iter().enumerate() {
            // Escalate tip for later bundles to ensure validator inclusion
            let tip_multiplier = 1.0 + (idx as f64 * self.config.tip_escalation.0);

            // Logic to update tip if multiplier > 1.0
            if idx > 0 {
                // 1. Get the first packet (assuming 1 tx per bundle for simple swaps, or we handle all)
                // For MVP, we only handle the first packet if it's a single atomic swap bundle
                if let Some(packet) = bundle.0.first() {
                                     // Audit Fix:
                                     // We acknowledge that we cannot safely reconstruct and resign the transaction
                                     // without full transaction reconstruction capabilities (which requires decompilation or original args).
                                     // Attempting to just "append" a simple transfer to a compiled message is error-prone and dangerous
                                     // without re-creating the entire message structure correctly.

                                     // For now, we will LOG that escalation is desired but skipped for safety,
                                     // rather than executing a performative "placebo" that does nothing or corrupts the tx.

                                     let current_tip = self.config.jito_tip.0;
                                     let escalated_tip = (current_tip as f64 * tip_multiplier) as u64;

                                     if escalated_tip > current_tip {
                                         warn!("Coordinator: Bundle {} escalation skipped. Desired tip: {}, Current: {}. Transaction reconstruction required.", idx, escalated_tip, current_tip);
                                         // In a full fix, we would call a `TransactionBuilder` here if we had the original intents.
                                     }
                                }
                            }
                        },
                        Err(_) => warn!("Failed to deserialize packet for inspection"),
                     }
                }
            }

            // Clone needed for thread move
            let client = self.jito_client.clone();
            let spacing = self.config.bundle_spacing_ms;

            let handle = tokio::spawn(async move {
                // Small delay to avoid rate limiting and stagger attempts
                if idx > 0 {
                    tokio::time::sleep(tokio::time::Duration::from_millis(spacing)).await;
                }

                // Use the target slot method
                client.send_bundle_with_slot_target(&bundle, target_slot).await
            });

            handles.push(handle);
        }

        // 3. Await all submissions
        let results = futures::future::join_all(handles).await;

        for (idx, join_result) in results.into_iter().enumerate() {
            match join_result {
                Ok(send_result) => match send_result {
                    Ok(id) => {
                         info!("Bundle {} submitted. ID: {}", idx, id);
                         bundle_ids.push(id);
                    },
                    Err(e) => {
                         warn!("Failed to submit bundle {}: {}", idx, e);
                         last_error = Some(anyhow::Error::new(e));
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
                // Propagate the specific error for rollback logic
                return Err(e);
            }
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

        let chunks: Vec<_> = packets.chunks(5).map(|c| c.to_vec()).collect();
        info!("Coordinator: Submitting {} transactions in {} bundles targeting slot {}", packets.len(), chunks.len(), target_slot);

        let mut handles = vec![];

        for (idx, chunk) in chunks.into_iter().enumerate() {
            let bundle = JitoBundle::new(chunk).map_err(|e| anyhow::anyhow!("Bundle creation failed: {}", e))?;
            let client = self.jito_client.clone();
            let spacing = self.config.bundle_spacing_ms;

            let handle = tokio::spawn(async move {
                // If we have many bundles, we might still want a tiny stagger or just blast them
                if idx > 0 {
                    tokio::time::sleep(tokio::time::Duration::from_millis(spacing / 2)).await;
                }
                client.send_bundle_with_slot_target(&bundle, target_slot).await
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
                        last_error = Some(anyhow::Error::new(e));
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
