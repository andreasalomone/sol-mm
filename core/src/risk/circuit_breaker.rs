use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::RwLock;
use anyhow::{Result, bail};
use log::error;

#[derive(Debug)]
pub struct CircuitBreaker {
    // Config
    failure_threshold: usize,
    // State
    consecutive_failures: AtomicUsize,
    is_tripped: RwLock<bool>,
}

impl CircuitBreaker {
    pub fn new(failure_threshold: usize) -> Self {
        Self {
            failure_threshold,
            consecutive_failures: AtomicUsize::new(0),
            is_tripped: RwLock::new(false),
        }
    }

    /// Check if the breaker is open (tripped)
    pub async fn check(&self) -> Result<()> {
        if *self.is_tripped.read().await {
            bail!("Circuit Breaker TRIPPED: System halted due to failures.");
        }
        Ok(())
    }

    /// Report a successful operation, resetting the failure counter
    pub async fn record_success(&self) {
        self.consecutive_failures.store(0, Ordering::Relaxed);
        // We could auto-reset here, but usually manual reset is safer for big trips
    }

    /// Report a failure. Trips if threshold exceeded.
    pub async fn record_failure(&self) {
        let count = self.consecutive_failures.fetch_add(1, Ordering::Relaxed) + 1;
        if count >= self.failure_threshold {
            let mut tripped = self.is_tripped.write().await;
            if !*tripped {
                *tripped = true;
                error!("CRITICAL: Circuit Breaker TRIPPED after {} consecutive failures.", count);
            }
        }
    }

    pub async fn manual_reset(&self) {
        let mut tripped = self.is_tripped.write().await;
        *tripped = false;
        self.consecutive_failures.store(0, Ordering::Relaxed);
    }
}
