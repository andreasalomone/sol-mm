use async_trait::async_trait;
use solana_sdk::pubkey::Pubkey;
use solana_client::nonblocking::pubsub_client::PubsubClient;
use solana_account_decoder::UiAccountEncoding;
use solana_client::rpc_config::RpcAccountInfoConfig;
use futures::{StreamExt, SinkExt};
use anyhow::{Result, anyhow};
use std::sync::Arc;
use log::{error, info, warn};
use std::collections::HashMap;

// Re-export correct types from yellowstone
use yellowstone_grpc_proto::geyser::geyser_client::GeyserClient;
use yellowstone_grpc_proto::geyser::{SubscribeRequest, SubscribeRequestFilterAccounts};
use yellowstone_grpc_proto::tonic as ytonic;

// Alias Channel for cleaner code
type Channel = ytonic::transport::Channel;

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
        // Audit Fix: Increased buffer to 10,000 to handle high-volatility events
        let (tx, rx) = tokio::sync::mpsc::channel(10000);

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

pub struct GeyserStreamClient {
    endpoint: String,
    x_token: Option<String>,
}

impl GeyserStreamClient {
    pub fn new(endpoint: String, x_token: Option<String>) -> Self {
        Self { endpoint, x_token }
    }

    async fn connect(&self) -> Result<GeyserClient<Channel>> {
        // Simplified connection logic relying on default TLS handling
        // If specific TLS config is needed, we would need to check which tonic version is re-exported
        let mut endpoint = ytonic::transport::Endpoint::from_shared(self.endpoint.clone())?;

        // If https, tonic usually handles it if tls feature is on
        // Removing explicit tls_config call to match API surface

        let channel = endpoint.connect().await?;
        let client = GeyserClient::new(channel);
        Ok(client)
    }
}

#[async_trait]
impl StreamClient for GeyserStreamClient {
    async fn subscribe_account(&self, pubkey: Pubkey) -> Result<tokio::sync::mpsc::Receiver<AccountUpdate>> {
        // Audit Fix: Increased Geyser buffer to 10,000
        let (tx, rx) = tokio::sync::mpsc::channel(10000);
        let endpoint = self.endpoint.clone();
        let x_token = self.x_token.clone();

        tokio::spawn(async move {
            loop {
                info!("Connecting to Geyser at {}...", endpoint);
                let client_res = GeyserStreamClient::new(endpoint.clone(), x_token.clone()).connect().await;

                let mut client = match client_res {
                    Ok(c) => c,
                    Err(e) => {
                        error!("Geyser connection failed: {}. Retrying in 5s...", e);
                        tokio::time::sleep(tokio::time::Duration::from_secs(5)).await;
                        continue;
                    }
                };

                let mut accounts = HashMap::new();
                accounts.insert("client".to_string(), SubscribeRequestFilterAccounts {
                    account: vec![pubkey.to_string()],
                    owner: vec![],
                    filters: vec![],
                    // nonexistent_filter: removed, doesn't exist in this version
                });

                let request = SubscribeRequest {
                    accounts,
                    slots: HashMap::new(),
                    transactions: HashMap::new(),
                    transactions_status: HashMap::new(), // Added based on error E0063
                    blocks: HashMap::new(),
                    blocks_meta: HashMap::new(),
                    entry: HashMap::new(),
                    commitment: None,
                    accounts_data_slice: vec![],
                    ping: None,
                };

                // Create streaming request
                let request_stream = futures::stream::iter(vec![request]);

                let response = client.subscribe(request_stream).await;

                match response {
                    Ok(resp) => {
                        let mut stream = resp.into_inner();
                        info!("Geyser stream established for {}", pubkey);

                        while let Some(msg) = stream.next().await {
                            match msg {
                                Ok(update) => {
                                    // Robust check for UpdateOneof
                                    if let Some(yellowstone_grpc_proto::geyser::subscribe_update::UpdateOneof::Account(account_update)) = update.update_oneof {
                                        if let Some(account_info) = account_update.account {
                                            // Handle update
                                            let update = AccountUpdate {
                                                pubkey,
                                                slot: account_update.slot,
                                                data: account_info.data,
                                            };

                                            if tx.send(update).await.is_err() {
                                                warn!("Geyser receiver dropped. Closing stream.");
                                                return;
                                            }
                                        }
                                    }
                                },
                                Err(e) => {
                                    error!("Geyser stream error: {}", e);
                                    break;
                                }
                            }
                        }
                    }
                    Err(e) => {
                         error!("Geyser subscribe handshake failed: {}", e);
                    }
                }

                warn!("Geyser disconnected. Reconnecting in 2s...");
                tokio::time::sleep(tokio::time::Duration::from_secs(2)).await;
            }
        });

        Ok(rx)
    }
}
