use solana_client::nonblocking::rpc_client::RpcClient;
use solana_sdk::commitment_config::CommitmentConfig;
use crate::config::RpcConfig;
use std::sync::Arc;
use std::str::FromStr;

pub struct SolmmRpcClient;

impl SolmmRpcClient {
    pub fn create(config: &RpcConfig) -> Arc<RpcClient> {
        let commitment = CommitmentConfig::from_str(&config.commitment)
            .unwrap_or(CommitmentConfig::confirmed());

        Arc::new(RpcClient::new_with_commitment(
            config.url.clone(),
            commitment
        ))
    }
}
