//! Constants for the Solana Market Maker
//! Rule 2: No Magic Values

pub mod programs {
    /// Pump.fun Program ID
    pub const PUMPFUN: &str = "6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P";
    /// Raydium V4 Program ID
    pub const RAYDIUM_V4: &str = "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8";
}

pub mod defaults {
    pub const CONFIG_FILENAME: &str = "solmm.toml";
    // Default Jito Tip (Lamports) - can be overridden in config
    pub const DEFAULT_JITO_TIP: u64 = 100_000;
    // Default Slippage BPS
    pub const DEFAULT_SLIPPAGE_BPS: u16 = 100; // 1%
}

pub mod tokens {
    /// Wrapped SOL Mint Address
    pub const WSOL: &str = "So11111111111111111111111111111111111111112";

    /// Default decimals for non-SOL tokens (User preference: 6)
    pub const DEFAULT_TOKEN_DECIMALS: u32 = 6;
    /// SOL/WSOL Decimals
    pub const SOL_DECIMALS: u32 = 9;
}
