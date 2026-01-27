//! Constants for the Solana Market Maker
//! Rule 2: No Magic Values

use solana_sdk::pubkey;
use solana_sdk::pubkey::Pubkey;

pub mod programs {
    use super::*;
    /// Pump.fun Program ID
    pub const PUMPFUN: Pubkey = pubkey!("6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P");
    /// Raydium V4 Program ID
    pub const RAYDIUM_V4: Pubkey = pubkey!("675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8");
}

pub mod defaults {
    pub const CONFIG_FILENAME: &str = "solmm.toml";
    // Default Jito Tip (Lamports) - can be overridden in config
    pub const DEFAULT_JITO_TIP: u64 = 100_000;
    // Default Slippage BPS
    pub const DEFAULT_SLIPPAGE_BPS: u16 = 100; // 1%
}

pub mod tokens {
    use super::*;
    /// Wrapped SOL Mint Address
    pub const WSOL: Pubkey = pubkey!("So11111111111111111111111111111111111111112");

    /// Default decimals for non-SOL tokens (User preference: 6)
    pub const DEFAULT_TOKEN_DECIMALS: u32 = 6;
    /// SOL/WSOL Decimals
    pub const SOL_DECIMALS: u32 = 9;
}

pub mod jito {
    pub const TIP_ACCOUNTS: [&str; 8] = [
        "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5",
        "HFqU5x63VTqvQss8hp11i4wVV8bD44PvwucfZ2bU7gRe",
        "Cw8CFyM9FkoMi7K7ZvS1FeZLfl2ZQB48nZfF3eaWQjo",
        "ADaUMid9yfUytqMBgopDjb6u78Q98nUdY8tkskPKWB5S",
        "DfXygSm4jCyNCybVYYK6DwvWqjKkf8tX74eb50T9g8d",
        "ADuUkR4ykGytmZ5xYa96EOGwG4hJoWn7a2Fq5r9tWvK",
        "DttWaMuVvTiduZRnguLF7jNxTgiMBZ1hyAumKUiL2KRL",
        "3AVi9Tg9Uo68tJfuvoKvqKNWKkC5wPdSSdeBnIzEGordon",
    ];
}
