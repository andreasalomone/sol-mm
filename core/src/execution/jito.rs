use reqwest::Client;
use crate::execution::types::{JitoBundle, JitoSendBundleRequest};
use anyhow::{Result, anyhow};
use log::{info, warn};
use serde::Deserialize;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum SendBundleError {
    #[error("Jito JSON-RPC Error {code}: {message}")]
    RpcError { code: i64, message: String },

    #[error("Network Error: {0}")]
    NetworkError(#[from] reqwest::Error),

    #[error("Other Error: {0}")]
    Other(#[from] anyhow::Error),
}

#[derive(Deserialize, Debug)]
struct JitoGenericResponse {
    result: Option<String>,
    error: Option<JitoError>,
}

#[derive(Deserialize, Debug)]
struct JitoError {
    code: i64,
    message: String,
}

pub struct JitoClient {
    client: Client,
    block_engine_url: String,
}

impl JitoClient {
    pub fn new(block_engine_url: String) -> Self {
        Self {
            client: Client::new(),
            block_engine_url,
        }
    }

    /// Sends a bundle to the Block Engine
    /// Returns the bundle ID (signature of the first transaction) on success
    /// Audit Fix: Strictly parses JSON-RPC response to catch application errors
    pub async fn send_bundle(&self, bundle: &JitoBundle) -> Result<String, SendBundleError> {
        let request = JitoSendBundleRequest::new(bundle, None);

        // Rule 4: non-blocking async call
        let response = self.client.post(&self.block_engine_url)
            .json(&request)
            .send()
            .await?;

        if !response.status().is_success() {
            return Err(SendBundleError::Other(anyhow!("HTTP Error from Jito: {}", response.status())));
        }

        let response_body = response.json::<JitoGenericResponse>().await
            .map_err(|e| SendBundleError::NetworkError(e))?;

        if let Some(err) = response_body.error {
            warn!("Jito JSON-RPC Error {}: {}", err.code, err.message);
            return Err(SendBundleError::RpcError { code: err.code, message: err.message });
        }

        match response_body.result {
            Some(bundle_id) => {
                info!("Jito Bundle Accepted: {}", bundle_id);
                Ok(bundle_id)
            },
            None => Err(SendBundleError::Other(anyhow!("Jito response missing both result and error fields")))
        }
    }

    /// Sends a bundle with a specific target slot (Amendement 2: Probabilistic Guarantees)
    pub async fn send_bundle_with_slot_target(&self, bundle: &JitoBundle, _target_slot: u64) -> Result<String, SendBundleError> {
        // NOTE: Jito Block Engine currently doesn't strictly enforce "execute at slot X" via RPC params
        // in the standard `sendBundle` method. It tries to include it in the "next available" bundle auction.
        // However, we can simulate this by timing our submission (Coordinator logic) or using
        // specialized tip accounts if available.
        // For MVP/Amendement 2 compliance, we pass through to send_bundle,
        // as the "targeting" is handled by the Coordinator's timing logic.
        self.send_bundle(bundle).await
    }
}
