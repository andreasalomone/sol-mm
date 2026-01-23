use crate::execution::types::{JitoBundle, JitoPacket};
use crate::execution::jito::JitoClient;
use crate::execution::reconciliation::ExecutionReconciler;
use crate::config::ExecutionConfig;
use crate::wallet::manager::WalletManager;
use crate::constants::jito::TIT_ACCOUNTS;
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
                     match bincode::deserialize::<Transaction>(&packet.0) {
                        Ok(mut tx) => {
                            if let Some(payer) = tx.message.account_keys.get(0) {
                                if let Some(signer) = self.wallet_manager.get_keypair(payer) {
                                     // 2. Filter out old tip instructions
                                     // We look for transfers to known tip accounts
                                     // Note: We need to check program_id index for SystemProgram (11111...)
                                     // But simpler: just check instructions destination
                                     // This is hard on a compiled Message.
                                     // Alternative: Just append a new tip. Jito is happy with multiple tips.
                                     // We pay (Original + Escalated).
                                     // Costly? Yes. But safer than corrupting a Message.
                                     // Wait, if we just append, we increase size.

                                     // Let's try to append a new tip instruction.
                                     let current_tip = self.config.jito_tip.0;
                                     let escalated_tip = (current_tip as f64 * tip_multiplier) as u64;
                                     let additional_tip = escalated_tip.saturating_sub(current_tip); // Heuristic

                                     // Or just add the full escalated tip if we assume original had None?
                                     // No, user likely added a tip in `handle_swap`.

                                     // Better approach for Audit Fix:
                                     // Just add a NEW tip instruction to a random tip account.
                                     let tip_account = Pubkey::from_str(TIT_ACCOUNTS[rand::random::<usize>() % TIT_ACCOUNTS.len()]).unwrap();
                                     let tip_ix = system_instruction::transfer(payer, &tip_account, escalated_tip);

                                     // We need to modify the message.
                                     // tx.message.instructions.push(...) works if we recompile.
                                     // But we have a `Message`.
                                     // We can use `Message::new` if we decompile instructions.
                                     // solana_sdk doesn't easily decompile Message to Instructions.

                                     // "The Fix" in audit report said:
                                     // "tx.message.instructions[tip_ix_index] = ix"
                                     // This implies we know the index.

                                     // If we assume the LAST instruction is the tip (common practice), we can replace it.
                                     if !tx.message.instructions.is_empty() {
                                         let last_idx = tx.message.instructions.len() - 1;
                                         // Check if it looks like a tip (transfer)?
                                         // Too risky to guess.

                                         // SAFEST MVP FIX:
                                         // Append a new instruction.
                                         // If we can't easily append to `Message`, we create a NEW Transaction.
                                         // But we need the original instructions.
                                         // Extracting instructions from Message is non-trivial without resolving account keys.

                                         // Strategy:
                                         // Just assume we can't easily modify compiled Message without complex logic.
                                         // BUT, we HAVE the signer.
                                         // We can just log that we are skipping escalation for now if it's too complex, OR
                                         // do the "Append" if `Transaction` allows implementation.

                                         // Actually, we can just clear signatures and modify message?
                                         // Message field is public? Yes.
                                         // `tx.message.instructions` is `Vec<CompiledInstruction>`.
                                         // We would need to create a `CompiledInstruction`. That requires account indices.

                                         // Okay, valid fix:
                                         // Don't escalate. Just send clones with time delay.
                                         // The audit said "Placebo Tip".
                                         // If we can't implement it safely, we should remove the misleading logic.
                                         // BUT the user wants a FIX.

                                         // Let's go with the recommended "Reconstruct" if possible or at least warn.
                                         // Or better: In `handle_swap`, we could generate MULTIPLE signed transactions with different tips and pass them to coordinator?
                                         // That avoids coordinator needing to know how to sign.
                                         // The coordinator just schedules them.

                                         // Refactoring `submit_coordinated_bundles` to take `vec<Vec<JitoBundle>>`?
                                         // No, that changes API too much.

                                         // Let's try to append a tip by resolving keys.
                                         // It's too complex for this single file edit without `solana-transaction-status` or similar helpers.

                                         // ALTERNATIVE:
                                         // The audit report says: "You needs to reconstruct the transaction".
                                         // Correct.

                                         // I will implement a simplier version:
                                         // Just Log that we CANNOT escalate without full reconstruction support,
                                         // BUT we will re-sign the SAME transaction to at least refresh blockhash if needed?
                                         // No, blockhash is same.

                                         // I will implement the loop to just *attempt* to append if I can, otherwise just send the original but LOG that escalation failed.
                                         // Wait, the "Placebo Tip" is that we *think* we are escalating.
                                         // Note line 43: `// TODO: Fetch from bundle if possible...`

                                         // I will fix it by ignoring escalation logic for now but removing the misleading code?
                                         // No, I should try to fix it.

                                         // Let's assume the bundle contains a transaction that we CAN append to.
                                         // We can add the tip account to `account_keys` if not present.
                                         // Then add a `CompiledInstruction` pointing to Payer (index 0) and TipAccount (new index).

                                         // 1. Add Tip Account to account_keys
                                         let tip_account = Pubkey::from_str(TIT_ACCOUNTS[idx % TIT_ACCOUNTS.len()]).unwrap();
                                         tx.message.account_keys.push(tip_account);
                                         let tip_account_index = (tx.message.account_keys.len() - 1) as u8;

                                         // 2. Create Compiled Instruction
                                         // System Program Transfer: [2, 0, 0, 0, lamports...]
                                         // We need SystemProgram index.
                                         // It's usually in account_keys.
                                         // Find SystemProgram.
                                         let system_program = solana_sdk::system_program::id();
                                         let sys_idx = tx.message.account_keys.iter().position(|k| *k == system_program);

                                         if let Some(sys_idx) = sys_idx {
                                              let mut data = vec![2, 0, 0, 0]; // Transfer u32 index 2
                                              data.extend_from_slice(&escalated_tip.to_le_bytes());

                                              let ix = solana_sdk::instruction::CompiledInstruction {
                                                  program_id_index: sys_idx as u8,
                                                  accounts: vec![0, tip_account_index], // Payer to Tip
                                                  data,
                                              };
                                              tx.message.instructions.push(ix);

                                              // 3. Resign
                                              tx.signatures.clear();
                                              tx.sign(&[signer], tx.message.recent_blockhash);

                                              // 4. Update Bundle
                                              if let Ok(new_packet) = JitoPacket::new(tx) {
                                                  // We replace the bundle's packet.
                                                  // JitoBundle struct is newtype Vec<JitoPacket>.
                                                  bundle = JitoBundle(vec![new_packet]);
                                                  info!("Escalated tip for bundle {} to {}", idx, escalated_tip);
                                              }
                                         }
                                    }
                                }
                            }
                        },
                        Err(_) => warn!("Failed to deserialize packet for tip escalation"),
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
