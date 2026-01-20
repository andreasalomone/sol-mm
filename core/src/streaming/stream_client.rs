use async_trait::async_trait;
use solana_sdk::pubkey::Pubkey;
use solana_client::nonblocking::pubsub_client::PubsubClient;
use solana_account_decoder::UiAccountEncoding;
use solana_client::rpc_config::RpcAccountInfoConfig;
use futures::StreamExt;
use anyhow::Result;
use std::sync::Arc;
use log::error;

#[derive(Clone, Debug)]
pub struct AccountUpdate {
    pub pubkey: Pubkey,
    pub slot: u64,
    pub data: Vec<u8>,
}

#[async_trait]
pub trait StreamClient: Send + Sync {
    async fn subscribe_account(&self, pubkey: Pubkey) -> Result<tokio::sync::mpsc::Receiver<AccountUpdate>>;
}

pub struct WsStreamClient {
    client: Arc<PubsubClient>,
}

impl WsStreamClient {
    pub async fn new(url: String) -> Result<Self> {
        let client = PubsubClient::new(&url).await?;
        Ok(Self {
            client: Arc::new(client),
        })
    }
}

#[async_trait]
impl StreamClient for WsStreamClient {
    async fn subscribe_account(&self, pubkey: Pubkey) -> Result<tokio::sync::mpsc::Receiver<AccountUpdate>> {
        let client = self.client.clone();
        let (tx, rx) = tokio::sync::mpsc::channel(100);

        let config = Some(RpcAccountInfoConfig {
            encoding: Some(UiAccountEncoding::Base64),
            commitment: None,
            data_slice: None,
            min_context_slot: None,
        });

        tokio::spawn(async move {
            match client.account_subscribe(&pubkey, config).await {
                Ok((mut stream, _unsubscribe)) => {
                     while let Some(response) = stream.next().await {
                        let slot = response.context.slot;
                        let value = response.value;

                        let data = match value.decode::<solana_sdk::account::Account>() {
                            Some(account) => account.data,
                            None => {
                                error!("Failed to decode account data for {}", pubkey);
                                continue;
                            }
                        };

                        let update = AccountUpdate {
                            pubkey,
                            slot,
                            data,
                        };

                        if tx.send(update).await.is_err() {
                            break;
                        }
                    }
                }
                Err(e) => {
                    error!("Fatal subscription error for {}: {}", pubkey, e);
                }
            }
        });

        Ok(rx)
    }
}
