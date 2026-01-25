use thiserror::Error;

#[derive(Error, Debug)]
pub enum WalletError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Keypair loading error for file {0}: {1}")]
    LoadError(String, String),

    #[error("Decryption failed")]
    DecryptionFailed,

    #[error("No wallets found in directory: {0}")]
    NoWalletsFound(String),

    #[error("Keypair not found for public key: {0}")]
    KeypairNotFound(String),
}
