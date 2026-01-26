use serde::Serialize;
use solana_sdk::transaction::Transaction;
use bs58;
use solana_sdk::pubkey::Pubkey;
use std::str::FromStr;

pub const JITO_DONT_FRONT: &str = "jitodontfront11111111111111111111111111111";

/// Rule 2: Newtype Pattern for Jito Types
#[derive(Debug, Clone)]
pub struct JitoPacket(pub Vec<u8>);

#[derive(Debug, Clone)]
pub struct JitoBundle(pub Vec<JitoPacket>);

impl JitoPacket {
    pub fn new(tx: Transaction) -> Result<Self, bincode::Error> {
        Ok(Self(bincode::serialize(&tx)?))
    }

    pub fn as_base58(&self) -> String {
        bs58::encode(&self.0).into_string()
    }
}

impl JitoBundle {
    pub fn new(packets: Vec<JitoPacket>) -> Result<Self, String> {
        if packets.len() > 5 {
            return Err("Jito bundle cannot exceed 5 packets".to_string());
        }
        Ok(Self(packets))
    }
}

/// JSON-RPC Request structure for Jito Block Engine
#[derive(Serialize)]
pub struct JitoSendBundleRequest {
    pub jsonrpc: String,
    pub id: u64,
    pub method: String,
    pub params: Vec<serde_json::Value>,
}

impl JitoSendBundleRequest {
    pub fn new(bundle: &JitoBundle, uuid: Option<String>) -> Self {
        let encoded_txs: Vec<String> = bundle.0.iter().map(|p| p.as_base58()).collect();

        let mut params_obj = serde_json::Map::new();
        if let Some(uuid_val) = uuid {
            params_obj.insert("uuid".to_string(), serde_json::Value::String(uuid_val));
        }

        Self {
            jsonrpc: "2.0".to_string(),
            id: 1,
            method: "sendBundle".to_string(),
            params: vec![
                serde_json::Value::Array(encoded_txs.into_iter().map(serde_json::Value::String).collect()),
                serde_json::Value::Object(params_obj)
            ],
        }
    }
}
