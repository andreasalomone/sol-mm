use log::{info, warn, error};
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::Signature;

#[derive(Debug, Clone)]
pub enum ReconciliationStrategy {
    Aggressive,  // Retry failed bundles
    Defensive,   // Unwind successful trades
    Rebalance,   // Redistribute across successful wallets
    Halt,        // Stop and alert operator
}

#[derive(Debug)]
pub struct BundleExecutionResult {
    pub bundle_id: String,
    pub landed: bool,
    pub slot: Option<u64>,
    pub signatures: Vec<Signature>,
    pub wallets: Vec<Pubkey>,
}

#[derive(Debug, PartialEq)]
pub enum ReconciliationAction {
    None,
    Retry {
        wallets: Vec<Pubkey>,
        attempt: u8,
    },
    Unwind {
        wallets: Vec<Pubkey>,
    },
    Rebalance {
        successful_wallets: Vec<Pubkey>,
        failed_count: usize,
    },
    Halt {
        reason: String,
    },
}

pub struct ExecutionReconciler {
    strategy: ReconciliationStrategy,
    slot_tolerance: u64,
}

impl ExecutionReconciler {
    pub fn new(strategy: ReconciliationStrategy, slot_tolerance: u64) -> Self {
        Self {
            strategy,
            slot_tolerance,
        }
    }

    /// Analyzes bundle execution results and determines reconciliation action
    /// Pure function: (Results, TargetSlot) -> Action
    pub fn reconcile(
        &self,
        results: &[BundleExecutionResult],
        target_slot: u64,
    ) -> ReconciliationAction {

        let successful: Vec<_> = results.iter()
            .filter(|r| r.landed && self.is_within_tolerance(r.slot, target_slot))
            .collect();

        let failed: Vec<_> = results.iter()
            .filter(|r| !r.landed)
            .collect();

        // Check for late bundles (technically landed but outside tolerance)
        // Treated as success for now but flagged
        let late_successful: Vec<_> = results.iter()
            .filter(|r| r.landed && !self.is_within_tolerance(r.slot, target_slot))
            .collect();

        let total_count = results.len();
        let success_count = successful.len() + late_successful.len();

        if total_count == 0 {
            return ReconciliationAction::None;
        }

        let success_rate = success_count as f64 / total_count as f64;

        info!(
            "Execution Summary: {}/{} bundles landed ({:.1}% success rate)",
            success_count,
            total_count,
            success_rate * 100.0
        );

        match (&self.strategy, success_rate) {
            // Perfect execution - no action needed
            (_, rate) if (rate - 1.0).abs() < f64::EPSILON => {
                ReconciliationAction::None
            }

            // Aggressive: Retry failed bundles
            (ReconciliationStrategy::Aggressive, _) if !failed.is_empty() => {
                let wallets_to_retry: Vec<Pubkey> = failed.iter()
                    .flat_map(|r| r.wallets.clone())
                    .collect();

                ReconciliationAction::Retry {
                    wallets: wallets_to_retry,
                    attempt: 1,
                }
            }

            // Defensive: Unwind successful trades if not 100% success
            (ReconciliationStrategy::Defensive, rate) if rate < 1.0 => {
                let wallets_to_unwind: Vec<Pubkey> = successful.iter()
                    .chain(late_successful.iter())
                    .flat_map(|r| r.wallets.clone())
                    .collect();

                warn!(
                    "Defensive mode: Unwinding {} successful positions due to partial fill",
                    wallets_to_unwind.len()
                );

                ReconciliationAction::Unwind {
                    wallets: wallets_to_unwind,
                }
            }

            // Rebalance: Adjust targets for successful wallets
            (ReconciliationStrategy::Rebalance, rate) if (0.5..1.0).contains(&rate) => {
                let successful_wallets: Vec<Pubkey> = successful.iter()
                    .chain(late_successful.iter())
                    .flat_map(|r| r.wallets.clone())
                    .collect();

                ReconciliationAction::Rebalance {
                    successful_wallets,
                    failed_count: failed.len(),
                }
            }

            // Halt: Too many failures or default fallback
            (_, rate) if rate < 0.5 => {
                error!(
                    "CRITICAL: Only {:.1}% execution success. Halting operations.",
                    rate * 100.0
                );

                ReconciliationAction::Halt {
                    reason: format!(
                        "Execution success rate ({:.1}%) below threshold (50%)",
                        rate * 100.0
                    ),
                }
            }

            _ => ReconciliationAction::None,
        }
    }

    fn is_within_tolerance(&self, actual_slot: Option<u64>, target: u64) -> bool {
        actual_slot.is_some_and(|s| s.abs_diff(target) <= self.slot_tolerance)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_perfect_execution_returns_none() {
        let reconciler = ExecutionReconciler::new(ReconciliationStrategy::Rebalance, 2);
        let results = vec![
            BundleExecutionResult {
                bundle_id: "1".to_string(),
                landed: true,
                slot: Some(100),
                signatures: vec![],
                wallets: vec![Pubkey::new_unique()],
            }
        ];

        assert_eq!(reconciler.reconcile(&results, 100), ReconciliationAction::None);
    }

    #[test]
    fn test_halt_on_execution_failure() {
        let reconciler = ExecutionReconciler::new(ReconciliationStrategy::Rebalance, 2);
        // 1 success, 4 failures = 20% success rate (< 50%)
        let mut results = vec![
             BundleExecutionResult {
                bundle_id: "1".to_string(),
                landed: true,
                slot: Some(100),
                signatures: vec![],
                wallets: vec![Pubkey::new_unique()],
            }
        ];
        for i in 0..4 {
             results.push(BundleExecutionResult {
                bundle_id: i.to_string(),
                landed: false,
                slot: None,
                signatures: vec![],
                wallets: vec![Pubkey::new_unique()],
            });
        }

        match reconciler.reconcile(&results, 100) {
            ReconciliationAction::Halt { reason } => {
                assert!(reason.contains("20.0%"));
            },
            _ => panic!("Should have halted"),
        }
    }
}
