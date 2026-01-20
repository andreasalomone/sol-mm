# SolMM: High-Performance Solana Market Maker

**SolMM** is a production-grade, risk-aware market maker and trading bot for the Solana blockchain. Built in Rust, it emphasizes **safety**, **reliability**, and **atomic execution** using Jito Bundles to protect against MEV and failed transaction landings.

## 🚀 Why SolMM?

Trading on Solana is fast, but risky. SolMM mitigates common pitfalls with enterprise-grade safeguards:

*   **🛡️ Atomic Risk Management**: The `RiskManager` reserves capital *before* a trade and automatically rolls it back if the trade fails network-side. No more "Phantom Positions" where your bot thinks it holds a position it doesn't.
*   **⚡ Jito Bundle Execution**: Trades are submitted via Jito Bundles, ensuring they either land successfully on-chain or not at all used (no partial fills, no consumed gas on failures).
*   **🧠 Intelligent Rollback**: Distinguishes between "clean failures" (safe to retry) and "network timeouts" (unsafe to retry), preventing double-spending and insolvency.
*   **🔢 Dynamic Decimals**: Automatically fetches token decimals from-chain, preventing "Million Dollar Benny" bugs where incorrect decimal assumptions lead to massive over-valuation.
*   **🔌 Multi-DEX Support**: Native adapters for **Raydium** and **Pump.fun**.

## ✨ Features

*   **Core Library (`core`)**: Reusable business logic, risk engine, and DEX adapters.
*   **CLI (`cli`)**: Powerful command-line interface for manual trading, monitoring, and bot management.
*   **Circuit Breakers**: Automatically halts trading after `N` consecutive failures or if daily loss limits are exceeded.
*   **Real-time Monitoring**: Stream DEX updates via WebSocket.
*   **🤖 Automation Engine**: Detect on-chain buy thresholds and trigger automatic mass-selling from all wallets.
*   **📦 Multi-Wallet Bundler**: Execute coordinated trades across 20+ wallets simultaneously using Jito.
*   **Wallets**: Secure local keystore management.

## 🛠️ Getting Started

### Prerequisites

*   [Rust](https://www.rust-lang.org/tools/install) (latest stable)
*   [Solana CLI](https://docs.solana.com/cli/install-solana-cli-tools) (optional, for wallet generation)

### Installation

Clone the repository and build the project:

```bash
git clone https://github.com/your-username/solana-market-maker.git
cd solana-market-maker
cargo build --release
```

The binary will be available at `./target/release/solmm-cli`.

## ⚙️ Configuration

SolMM uses a hierarchical configuration system. It loads settings in the following order (later overrides earlier):

1.  **Defaults** (Hardcoded safety defaults)
2.  **Local Config**: `solmm.toml` in the current directory.
3.  **User Config**: `~/.config/solmm/solmm.toml`
4.  **Environment Variables**: `SOLMM_...` (e.g., `SOLMM_RPC__URL`)

### Configuration Reference (`solmm.toml`)

```toml
[rpc]
url = "https://api.mainnet-beta.solana.com"
commitment = "confirmed"

[execution]
jito_url = "https://mainnet.block-engine.jito.wtf/api/v1/bundles"
jito_tip = 100000          # Tip in Lamports
tip_escalation = 0.1       # 10% tip increase per retry
slot_tolerance = 2         # Max slot difference for valid bundles
reconciliation_strategy = "rebalance" # aggressive | defensive | halt | rebalance

[dex]
default_dex = "pumpfun"    # pumpfun | raydium
slippage_bps = 50          # 0.5%

[wallet]
keystore_path = "./wallets"

[risk]
max_position_size_sol = 10.0
max_daily_loss_sol = 5.0
consecutive_failure_limit = 5
```

### Environment Variables

You can override any config using double-underscores for nesting:

*   `SOLMM_RPC__URL`: Override RPC URL.
*   `SOLMM_EXECUTION__JITO_TIP`: Override Jito tip.
*   `RUST_LOG`: Control logging level (e.g., `info`, `debug`, `error`).

## 🖥️ Usage

Run the CLI tool from the release build:

```bash
./target/release/solmm-cli [COMMAND]
```

### 1. Check Balances
View SOL balances for all wallets in your keystore.
```bash
./target/release/solmm-cli balance
```

### 2. Get a Quote
Check the estimated output for a trade.
```bash
./target/release/solmm-cli quote \
  --input-mint So11111111111111111111111111111111111111112 \
  --output-mint <TOKEN_MINT> \
  --amount 1000000000 \
  --dex raydium
```

### 3. Swap (Execute Trade)
Execute a trade using Jito bundles with full risk checks.
```bash
./target/release/solmm-cli swap \
  --input-mint So11111111111111111111111111111111111111112 \
  --output-mint <TOKEN_MINT> \
  --amount 100000000 \
  --dex pumpfun \
  --jito-tip 50000
```

### 4. Monitor DEX
Stream real-time updates from a DEX for a specific target (pool/token).
```bash
./target/release/solmm-cli monitor --dex pumpfun --target <TOKEN_MINT>
```

### 5. Multi-Wallet Bundle Buy
Buy a token from all wallets in your keystore simultaneously.
```bash
./target/release/solmm-cli bundle-buy --mint <TOKEN_MINT> --amount-sol 5.0
```

### 6. Automation Engine (Auto-Sell)
Monitor for large on-chain buys and automatically sell a portion of all wallets.
```bash
./target/release/solmm-cli automate --mint <TOKEN_MINT> --threshold 1.0 --sell-percent 10
```

### 7. Coordinated Buyback
Recover positions across all wallets with a single signal.
```bash
./target/release/solmm-cli buyback --mint <TOKEN_MINT> --amount-sol 10.0
```

## 🧪 Testing

The codebase performs strict integration testing to verify risk controls.

Run the verification suite:
```bash
cargo test --test verify_fixes
```

This runs simulations for:
*   **Risk Leaks**: Ensuring failed trades rollback risk state.
*   **Decimal Handling**: Verifying correct value calculations for distinct tokens.

## ⚠️ Disclaimer

This software handles real cryptocurrency assets. **Use at your own risk.** verify all code before deploying with significant capital. The authors are not responsible for any financial losses.
