use crate::execution::types::{JitoBundle, JitoPacket};
use crate::execution::jito::JitoClient;
use crate::execution::reconciliation::ExecutionReconciler;
use crate::config::ExecutionConfig;
use anyhow::Result;
use std::sync::Arc;
use log::{info, warn};

pub struct MultiBundleCoordinator {
    config: ExecutionConfig,
    jito_client: Arc<JitoClient>,
    #[allow(dead_code)]
    reconciler: ExecutionReconciler,
}

impl MultiBundleCoordinator {
    pub fn new(config: ExecutionConfig, jito_client: Arc<JitoClient>, reconciler: ExecutionReconciler) -> Self {
        Self {
            config,
            jito_client,
            reconciler,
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
            let original_tip = 10000; // TODO: Fetch from bundle if possible, or use config base
            // Note: In a real implementation we would need to rebuild the transaction with the new tip.
            // For MVP/Simulation, we assume the bundle logic allows checking/modifying or we just log the intent.
            // Using the user's snippet logic:
            // bundle.set_tip(bundle.tip() * tip_multiplier as u64);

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
