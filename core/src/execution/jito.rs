use reqwest::Client;
use crate::execution::types::{JitoBundle, JitoSendBundleRequest};
use anyhow::{Result, anyhow};
use log::{info, warn, error, debug};
use serde::Deserialize;
use thiserror::Error;
use futures::future::join_all;
use std::sync::Arc;

#[derive(Error, Debug)]
pub enum SendBundleError {
    #[error("Jito JSON-RPC Error {code}: {message}")]
    RpcError { code: i64, message: String },

    #[error("Network Error: {0}")]
    NetworkError(#[from] reqwest::Error),

    #[error("All endpoints failed")]
    AllEndpointsFailed,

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
    endpoints: Vec<String>,
}

// Known Jito Block Engine Endpoints
const ENDPOINTS: &[&str] = &[
    "https://mainnet.block-engine.jito.wtf/api/v1/bundles",
    "https://amsterdam.mainnet.block-engine.jito.wtf/api/v1/bundles",
    "https://frankfurt.mainnet.block-engine.jito.wtf/api/v1/bundles",
    "https://ny.mainnet.block-engine.jito.wtf/api/v1/bundles",
    "https://tokyo.mainnet.block-engine.jito.wtf/api/v1/bundles",
];

impl JitoClient {
    pub fn new(base_url: String) -> Self {
        // Reuse client for Keep-Alive
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(5))
            .pool_idle_timeout(std::time::Duration::from_secs(90))
            .build()
            .unwrap_or_default();

        let mut endpoints = vec![base_url];
        // Add other regions for fan-out (deduplicate logic omitted for brevity, but order matters)
        for &ep in ENDPOINTS {
            if !endpoints.contains(&ep.to_string()) {
                endpoints.push(ep.to_string());
            }
        }

        info!("Jito Client Initialized with {} fan-out endpoints", endpoints.len());

        Self {
            client,
            endpoints,
        }
    }

    /// Sends a bundle to ALL endpoints in parallel.
    /// Returns the first successful bundle ID.
    pub async fn send_bundle(&self, bundle: &JitoBundle) -> Result<String, SendBundleError> {
        let request = Arc::new(JitoSendBundleRequest::new(bundle, None));
        let mut handlers = Vec::new();

        for url in &self.endpoints {
            let client = self.client.clone();
            let req = request.clone();
            let url = url.clone();

            handlers.push(tokio::spawn(async move {
                Self::send_request(&client, &url, &req).await
            }));
        }

        // Wait for all to complete?
        // Optimization: "First Success" wins?
        // But we want to ensure it lands everywhere?
        // Jito accepts the bundle if valid. If we get one success, we are good.
        // We log errors but don't fail unless ALL fail.

        let results = join_all(handlers).await;

        let mut success_id = None;
        let mut failures = 0;

        for res in results {
            match res {
                Ok(Ok(id)) => {
                    if success_id.is_none() {
                        success_id = Some(id);
                    }
                }
                Ok(Err(e)) => {
                    debug!("Endpoint failed: {}", e);
                    failures += 1;
                }
                Err(e) => {
                    error!("Join Error: {}", e);
                    failures += 1;
                }
            }
        }

        if let Some(id) = success_id {
            info!("Bundle {} accepted (Failures: {})", id, failures);
            Ok(id)
        } else {
            error!("All {} endpoints failed to accept bundle", self.endpoints.len());
            Err(SendBundleError::AllEndpointsFailed)
        }
    }

    async fn send_request(client: &Client, url: &str, request: &JitoSendBundleRequest) -> Result<String, SendBundleError> {
        let response = client.post(url)
            .json(request)
            .send()
            .await?;

        if !response.status().is_success() {
             // 429 Too Many Requests etc.
             // We return error so it counts as failure
             return Err(SendBundleError::Other(anyhow!("HTTP Error: {}", response.status())));
        }

        let response_body = response.json::<JitoGenericResponse>().await
            .map_err(|e| SendBundleError::NetworkError(e))?;

        if let Some(err) = response_body.error {
            return Err(SendBundleError::RpcError { code: err.code, message: err.message });
        }

        match response_body.result {
            Some(bundle_id) => Ok(bundle_id),
            None => Err(SendBundleError::Other(anyhow!("Missing result")))
        }
    }

    /// Sends a bundle with a specific target slot
    pub async fn send_bundle_with_slot_target(&self, bundle: &JitoBundle, _target_slot: u64) -> Result<String, SendBundleError> {
        self.send_bundle(bundle).await
    }
}
