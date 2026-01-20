use clap::{Parser, Subcommand};

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,

    /// Path to configuration file
    #[arg(short, long, default_value = "solmm.toml")]
    pub config: String,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Check wallet balances
    Balance {
        /// Optional: Directory to scan for wallets (overrides config)
        #[arg(short, long)]
        dir: Option<String>,
    },

    /// Get a swap quote
    Quote {
        /// Input token mint
        #[arg(short = 'i', long)]
        input_mint: String,

        /// Output token mint
        #[arg(short = 'o', long)]
        output_mint: String,

        /// Amount (in lamports/atomic units)
        #[arg(short = 'a', long)]
        amount: u64,

        /// DEX to use (pumpfun, raydium)
        #[arg(short = 'd', long, default_value = "pumpfun")]
        dex: String,

        /// Slippage in basis points
        #[arg(short = 's', long, default_value = "100")]
        slippage: u16,
    },

    /// Execute a swap (via Jito Bundle)
    Swap {
        /// Input token mint
        #[arg(short = 'i', long)]
        input_mint: String,

        /// Output token mint
        #[arg(short = 'o', long)]
        output_mint: String,

        /// Amount (in lamports/atomic units)
        #[arg(short = 'a', long)]
        amount: u64,

        /// Decimals for input token
        #[arg(long)]
        decimals: Option<u8>,

        /// DEX to use (pumpfun, raydium)
        #[arg(short = 'd', long, default_value = "pumpfun")]
        dex: String,

        /// Tip for Jito in lamports
        #[arg(long, default_value = "100000")]
        jito_tip: u64,
    },

    /// Monitor a DEX pool/curve for updates
    Monitor {
        /// DEX to monitor
        #[arg(long)]
        dex: String,

        /// Account Pubkey (Mint or AMM ID)
        #[arg(long)]
        target: String,
    },

    /// Multi-wallet bundle buy
    BundleBuy {
        /// Token mint to buy
        #[arg(short = 't', long)]
        mint: String,

        /// Total SOL amount to spend (distributed across wallets)
        #[arg(long)]
        amount_sol: f64,
    },

    /// Coordinated buyback across all wallets
    Buyback {
        /// Token mint to buy
        #[arg(short = 't', long)]
        mint: String,

        /// Total SOL amount to spend
        #[arg(long)]
        amount_sol: f64,
    },

    /// Start auto-sell/buyback automation engine
    Automate {
        /// DEX to monitor
        #[arg(long, default_value = "pumpfun")]
        dex: String,

        /// Token mint to monitor
        #[arg(short = 't', long)]
        mint: String,

        /// Buy threshold in SOL to trigger sell
        #[arg(long, default_value = "1.0")]
        threshold: f64,

        /// Percentage of balance to sell on trigger
        #[arg(long, default_value = "10.0")]
        sell_percent: f64,
    },
}
