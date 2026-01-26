use borsh::{BorshDeserialize, BorshSerialize};

#[derive(BorshSerialize, BorshDeserialize, Debug, Clone)]
pub enum RouterInstruction {
    /// Buys tokens on a DEX and immediately sells a percentage of the acquired amount.
    ///
    /// Accounts expected:
    /// 0. `[signer]` User wallet
    /// 1. `[writable]` User Source SOL Identifier (or System Program if paying from wallet) - usually wallet is payer
    /// 2. `[writable]` User Token Account (must exist)
    /// -- DEX ACCOUNTS --
    /// ... Remaining accounts required for the specific DEX Swap instructions (passed through)
    BuyAndSellPercent {
        amount_in: u64,        // SOL amount to buy with
        min_sol_out_buy: u64,  // Min Tokens expected (slippage for buy)
        percent_sell_bps: u16, // Basis points to sell (e.g. 5000 = 50%)
        min_sol_out_sell: u64, // Min SOL expected back (slippage for sell)
        dex_discriminator: u8, // 0 = PumpFun, 1 = Raydium (Simpler dispatch)
    },
}
