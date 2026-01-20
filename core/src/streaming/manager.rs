use crate::streaming::stream_client::{StreamClient, AccountUpdate};
use solana_sdk::pubkey::Pubkey;
use std::sync::Arc;
use std::collections::HashMap;
use tokio::sync::RwLock;
use log::{info, warn};
use anyhow::Result;

type UpdateCallback = Box<dyn Fn(AccountUpdate) + Send + Sync>;

pub struct StreamManager {
    client: Arc<dyn StreamClient>,
    subscriptions: RwLock<HashMap<Pubkey, tokio::task::JoinHandle<()>>>,
}

impl StreamManager {
    pub fn new(client: Arc<dyn StreamClient>) -> Self {
        Self {
            client,
            subscriptions: RwLock::new(HashMap::new()),
        }
    }

    pub async fn monitor(&self, pubkey: Pubkey, callback: UpdateCallback) -> Result<()> {
        let mut subs = self.subscriptions.write().await;

        if subs.contains_key(&pubkey) {
            warn!("Already monitoring {}", pubkey);
            return Ok(());
        }

        info!("Starting monitor for {}", pubkey);
        let mut rx = self.client.subscribe_account(pubkey).await?;

        let handle = tokio::spawn(async move {
            while let Some(update) = rx.recv().await {
                callback(update);
            }
            warn!("Monitor stopped for {}", pubkey);
        });

        subs.insert(pubkey, handle);
        Ok(())
    }

    pub async fn stop_monitor(&self, pubkey: &Pubkey) {
        let mut subs = self.subscriptions.write().await;
        if let Some(handle) = subs.remove(pubkey) {
            handle.abort();
            info!("Stopped monitor for {}", pubkey);
        }
    }
}
