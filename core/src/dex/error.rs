use thiserror::Error;
use solana_sdk::pubkey::Pubkey;

#[derive(Error, Debug)]
pub enum DexError {
    #[error("RPC Error: {0}")]
    RpcError(#[from] solana_client::client_error::ClientError),

    #[error("Invalid Mint: {0}")]
    InvalidMint(Pubkey),

    #[error("Slippage Exceeded: {0} bps")]
    SlippageExceeded(u16),

    #[error("Program Error: {0}")]
    ProgramError(#[from] solana_sdk::program_error::ProgramError),

    #[error("Simulation Failed: {0}")]
    SimulationFailed(String),

    #[error("Anyhow Error: {0}")]
    Other(#[from] anyhow::Error),
}
