mod args;

use anyhow::{anyhow, Result};
use args::{Cli, Commands};
use clap::Parser;
use log::{error, info};
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signer::Signer;
use solmm_core::config::AppConfig;
use solmm_core::dex::pumpfun::PumpFunAdapter;
use solmm_core::dex::raydium::RaydiumAdapter;
use solmm_core::dex::phoenix::adapter::PhoenixAdapter;
use solmm_core::dex::orca::adapter::OrcaAdapter;
use solmm_core::dex::router::RouterAdapter;
use std::sync::Arc;
// use solmm_core::dex::traits::DexAsync; // Removed
// use solmm_core::dex::traits::DexAsync; // Removed
// use solmm_core::dex::types::{SlippageBps, SwapParams, TokenAmount}; // consolidated below
use solmm_core::execution::coordinator::MultiBundleCoordinator;
use solmm_core::execution::jito::JitoClient;
use solmm_core::execution::reconciliation::{ExecutionReconciler, ReconciliationStrategy};
use solmm_core::execution::types::{JitoBundle, JitoPacket};
use solmm_core::rpc::SolmmRpcClient;
use solmm_core::wallet::manager::WalletManager;
use solmm_core::risk::manager::RiskManager;
use solmm_core::risk::circuit_breaker::CircuitBreaker;
use std::str::FromStr;
use solmm_core::execution::jito::SendBundleError;
use solmm_core::constants::tokens;
use solana_client::nonblocking::rpc_client::RpcClient;
use solmm_core::dex::types::SwapParams;
use solmm_core::signals::engine::SignalEngine;
use solmm_core::trading::service::TradingService;
use solmm_core::dex::manager::{DexManager, DexType};
use solmm_core::state::account_cache::AccountCache;

#[tokio::main]
async fn main() -> Result<()> {
    dotenv::dotenv().ok();
    solmm_core::telemetry::setup::init_telemetry()?;

    let cli = Cli::parse();

    info!("Starting SolMM CLI...");

    let config = AppConfig::load()?;
    info!("Configuration loaded");

    match cli.command {
        Commands::Balance { dir } => {
            handle_balance(config, dir).await?;
        }
        Commands::Quote {
            input_mint,
            output_mint,
            amount,
            dex,
            slippage,
        } => {
            handle_quote(config, input_mint, output_mint, amount, dex, slippage).await?;
        }
        Commands::Swap {
            input_mint,
            output_mint,
            amount,
            dex,
            jito_tip,
            decimals,
        } => {
            handle_swap(config, input_mint, output_mint, amount, dex, jito_tip, decimals).await?;
        }
        Commands::Monitor { dex, target } => {
            handle_monitor(config, dex, target).await?;
        }
        Commands::BundleBuy { mint, amount_sol } => {
            handle_bundle_buy(config, mint, amount_sol).await?;
        }
        Commands::Buyback { mint, amount_sol } => {
            handle_buyback(config, mint, amount_sol).await?;
        }
        Commands::Automate { dex, mint, threshold, sell_percent } => {
            handle_automate(config, dex, mint, threshold, sell_percent).await?;
        }
    }

    Ok(())
}

// -----------------------------------------------------------------------------
// Command Handlers
// -----------------------------------------------------------------------------

async fn handle_monitor(config: AppConfig, dex: String, target: String) -> Result<()> {
    use solmm_core::streaming::{manager::StreamManager, stream_client::WsStreamClient};
    use solmm_core::dex::pumpfun::PumpFunState;
    use bytemuck::try_from_bytes;

    let target_pubkey = Pubkey::from_str(&target).map_err(|_| anyhow!("Invalid target pubkey"))?;

    // Config Jito URL implies RPC URL usually, but we need generic RPC WSS.
    // Assuming config.rpc.url starts with http/https, we convert to ws/wss.
    let ws_url = config.rpc.url.replace("http", "ws");

    info!("Connecting to WSS: {}", ws_url);
    let ws_client = WsStreamClient::new(ws_url).await?;
    let stream_manager = StreamManager::new(Arc::new(ws_client));

    println!("Monitoring {} queue for {}...", dex, target_pubkey);

    match dex.as_str() {
        "pumpfun" => {
            stream_manager.monitor(target_pubkey, Box::new(move |update| {
                if let Ok(state) = try_from_bytes::<PumpFunState>(&update.data) {
                    println!(
                        "[Slot {}] PumpFun Update | V.Sol: {} | V.Token: {} | Real Sol: {}",
                        update.slot,
                        state.virtual_sol_reserves,
                        state.virtual_token_reserves,
                        state.real_sol_reserves
                    );
                } else {
                    println!("[Slot {}] Received update ({} bytes) - Parse Failed", update.slot, update.data.len());
                }
            })).await?;
        },
        "raydium" => {
             stream_manager.monitor(target_pubkey, Box::new(move |update| {
                println!("[Slot {}] Raydium Update ({} bytes) - Parsing deferred (needs full layout)", update.slot, update.data.len());
            })).await?;
        },
        _ => return Err(anyhow!("Unsupported monitor DEX: {}", dex)),
    }

    // Keep alive
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {
            println!("Shutting down monitor...");
        }
    }

    Ok(())
}

async fn handle_balance(config: AppConfig, dir_override: Option<String>) -> Result<()> {
    use futures::StreamExt; // For parallel processing

    let mut wallet_manager = WalletManager::new();

    let dir = dir_override.unwrap_or_else(|| config.wallet.keystore_path.clone());

    info!("Loading wallets from: {}", dir);
    let count = wallet_manager.load_from_directory(&dir).await?;
    info!("Loaded {} wallets", count);

    if count == 0 {
        return Ok(());
    }

    let rpc_client = SolmmRpcClient::create(&config.rpc);

    println!("{:<44} | {:>15}", "Wallet Address", "Balance (SOL)");
    println!("{:-<44}-+-{:-<15}", "", "");

    // Audit Fix: Use Futures Stream for parallel execution (Rule #4)
    // Map the wallet iteration into a stream of futures
    let wallets = wallet_manager.get_wallets();
    let mut stream = futures::stream::iter(wallets)
        .map(|wallet| {
            let pubkey = wallet.pubkey();
            let client = rpc_client.clone();
            async move {
                let balance = client.get_balance(&pubkey).await;
                (pubkey, balance)
            }
        })
        .buffer_unordered(20); // Concurrent limit

    while let Some((pubkey, result)) = stream.next().await {
        match result {
             Ok(lamports) => {
                let sol = lamports as f64 / 1_000_000_000.0;
                println!("{:<44} | {:>15.4}", pubkey, sol);
            }
            Err(e) => {
                println!("{:<44} | {:>15}", pubkey, "Error");
                error!("Failed to fetch balance for {}: {}", pubkey, e);
            }
        }
    }

    Ok(())
}


// Helper to init manager
fn init_dex_manager(rpc_client: Arc<RpcClient>) -> DexManager {
    let mut manager = DexManager::new();

    let pumpfun_adapter = Arc::new(PumpFunAdapter::new(rpc_client.clone()));

    manager.register_adapter(DexType::Pumpfun, Box::new((*pumpfun_adapter).clone())); // Clone the struct
    manager.register_adapter(DexType::Raydium, Box::new(RaydiumAdapter::new(rpc_client.clone())));
    manager.register_adapter(DexType::Phoenix, Box::new(PhoenixAdapter::new(rpc_client.clone())));
    manager.register_adapter(DexType::Orca, Box::new(OrcaAdapter::new(rpc_client)));

    // Register Router Adapter (Placeholder Program ID)
    let router_program_id = "11111111111111111111111111111111"; // Replace after deployment
    manager.register_adapter(DexType::Router, Box::new(RouterAdapter::new(router_program_id, pumpfun_adapter)));

    manager
}

fn parse_dex_type(dex_name: &str) -> Result<DexType> {
    match dex_name.to_lowercase().as_str() {
        "pumpfun" | "pump.fun" => Ok(DexType::Pumpfun),
        "raydium" | "ray" => Ok(DexType::Raydium),
        "phoenix" => Ok(DexType::Phoenix),
        "orca" => Ok(DexType::Orca),
        "router" => Ok(DexType::Router),
        _ => Err(anyhow!("Unsupported DEX: {}", dex_name)),
    }
}

async fn handle_quote(
    config: AppConfig,
    input: String,
    output: String,
    amount: u64,
    dex: String,
    slippage: u16,
) -> Result<()> {
    let input_mint = Pubkey::from_str(&input).map_err(|_| anyhow!("Invalid input mint"))?;
    let output_mint = Pubkey::from_str(&output).map_err(|_| anyhow!("Invalid output mint"))?;

    let rpc_client = SolmmRpcClient::create(&config.rpc);
    let manager = init_dex_manager(rpc_client.clone());
    let dex_type = parse_dex_type(&dex)?;

    let params = SwapParams {
        input_mint,
        output_mint,
        amount_in: amount,
        minimum_amount_out: 0, // Quote doesn't need min out for input-based
        slippage_bps: slippage,
        user: Pubkey::new_unique(), // Mock user for quote
        pool: None,
    };

    info!("Fetching quote from {}...", dex);

    match manager.simulate_swap(dex_type, &params).await {
        Ok(sim) => {
            println!("--- Quote Received ---");
            println!("Expected Output: {}", sim.expected_output);
            println!("Price Impact: {:.2}%", sim.price_impact_bps as f64 / 100.0);
            println!("Estimated Fee: {}", sim.fee);
        }
        Err(e) => {
             error!("Failed to get quote: {}", e);
             return Err(anyhow!("Quote failed: {}", e));
        }
    }

    Ok(())
}

async fn handle_swap(
    config: AppConfig,
    input: String,
    output: String,
    amount: u64,
    dex: String,
    jito_tip: u64,
    decimals: Option<u8>,
) -> Result<()> {
    let input_mint = Pubkey::from_str(&input).map_err(|_| anyhow!("Invalid input mint"))?;
    let output_mint = Pubkey::from_str(&output).map_err(|_| anyhow!("Invalid output mint"))?;

    let rpc_client = SolmmRpcClient::create(&config.rpc);

    // 1. Load Wallets (Moved up for RiskManager)
    let mut wallet_manager_inst = WalletManager::new();
    wallet_manager_inst.load_from_directory(&config.wallet.keystore_path).await?;
    let wallet_manager = Arc::new(wallet_manager_inst);
    let wallets = wallet_manager.get_wallets();

    if wallets.is_empty() {
        return Err(anyhow!("No wallets available for swap"));
    }

    let primary_wallet = &wallets[0];

    // Audit Fix: Initialize Risk Subsystem
    let config_arc = Arc::new(config.clone());
    // Audit Fix: Pass RPC and Wallet components for Pre-Trade Checks
    let risk_manager = RiskManager::new(
        config_arc.clone(),
        rpc_client.clone(),
        wallet_manager.clone() // Now valid
    ).await;
    let circuit_breaker = CircuitBreaker::new(config.risk.consecutive_failure_limit);

    // Audit Fix: Pre-Trade Risk Checks (Atomic)
    circuit_breaker.check().await?;

    // Fix Bug #2: Naive Value Calculation -> Dynamic Decimals
    let amount_sol = calc_token_value_sol(&input_mint, amount, decimals, &rpc_client).await?;

    // Fix Bug #2: Use atomic check_and_reserve
    risk_manager.check_and_reserve(input_mint, amount_sol, amount).await?;
    info!("Risk checks passed and position reserved for {} SOL trade", amount_sol);



    // 2. Init DEX Manager
    let manager = init_dex_manager(rpc_client.clone());
    let dex_type = parse_dex_type(&dex)?;

    // 3. Prepare Parameters
    // We need to calculate minimum amount out based on slippage
    // First simulate/quote to get expected output
    let mut params = SwapParams {
        input_mint,
        output_mint,
        amount_in: amount,
        minimum_amount_out: 0,
        slippage_bps: config.dex.slippage_bps,
        user: primary_wallet.pubkey(),
        pool: None,
    };

    // Simulate to get baseline for min_out
    let sim = manager.simulate_swap(dex_type, &params).await
        .map_err(|e| anyhow!("Pre-swap simulation failed: {}", e))?;

    // Apply slippage
    let min_out = sim.expected_output as f64 * (1.0 - (config.dex.slippage_bps as f64 / 10000.0));
    params.minimum_amount_out = min_out as u64;

    info!("Building swap transaction for wallet {} with min out {}...", primary_wallet.pubkey(), params.minimum_amount_out);

    // Build Instruction
    let ix = manager.build_swap(dex_type, &params).await?;

    // Wrap in Transaction
    let recent_blockhash = rpc_client.get_latest_blockhash().await?;
    let message = solana_sdk::message::Message::new(&[ix], Some(&primary_wallet.pubkey()));
    let tx = solana_sdk::transaction::Transaction::new_unsigned(message);

    // Sign
    let mut tx_signed = tx.clone(); // Clone for signing
    tx_signed.sign(&[primary_wallet], recent_blockhash);

    // 4. Create Jito Bundle
    let packet = JitoPacket::new(tx_signed).map_err(|e| anyhow!("Failed to serialize packet: {}", e))?;
    let bundle = JitoBundle::new(vec![packet]).map_err(|e| anyhow!("Failed to create bundle: {}", e))?;

    // 5. Submit via Jito
    let jito_client = JitoClient::new(config.execution.jito_url.clone());

    // Map strategy string to enum
    let strategy = match config.execution.reconciliation_strategy.as_str() {
        "aggressive" => ReconciliationStrategy::Aggressive,
        "defensive" => ReconciliationStrategy::Defensive,
        "halt" => ReconciliationStrategy::Halt,
        _ => ReconciliationStrategy::Rebalance,
    };

    let reconciler = ExecutionReconciler::new(strategy, config.execution.slot_tolerance.0);
    let coordinator = MultiBundleCoordinator::new(
        config.execution.clone(),
        Arc::new(jito_client),
        reconciler,
        wallet_manager.clone(),
        rpc_client.clone()
    );

    let current_slot = rpc_client.get_slot().await?;
    info!("Relaying bundle to Jito (Current Slot: {}) to {}", current_slot, config.execution.jito_url);

    let result = coordinator.submit_coordinated_bundles(vec![bundle], current_slot).await;

    // Audit Fix: Post-Trade Recording & Rollback
    match result {
        Ok(ids) => {
            match ids.first() {
                Some(id) => {
                    circuit_breaker.record_success().await;
                    println!("Swap submitted successfully via Jito Bundle!");
                    println!("Bundle ID / Signature: {}", id);
                },
                None => {
                    circuit_breaker.record_failure().await;
                    error!("Jito submission returned no bundle IDs");
                    // Fix Bug #1: Rollback risk reservation
                    risk_manager.rollback(input_mint, amount_sol, amount).await;
                    return Err(anyhow!("Swap failed to submit to Jito"));
                }
            }
        },
        Err(e) => {
             // Jito Client network error or Coordinator error
             circuit_breaker.record_failure().await;

             // Fix Bug #1: Intelligent Rollback
             // Only rollback if we are SURE it failed (RPC error).
             // If Network error (timeout), we assume it MIGHT land, so we keep reservation to strictly enforce limits.
             let should_rollback = if let Some(jito_error) = e.downcast_ref::<SendBundleError>() {
                 match jito_error {
                     SendBundleError::NetworkError(_) => false, // Timeout/Unknown -> UNSAFE to rollback
                     _ => true, // RPC error or other -> Safe to rollback
                 }
             } else {
                 true
             };

             if should_rollback {
                 error!("Jito submission failed cleanly: {}. Rolling back risk reservation.", e);
                 risk_manager.rollback(input_mint, amount_sol, amount).await;
             } else {
                 error!("CRITICAL: Jito submission failed with NETWORK/UNKNOWN error: {}. NOT rolling back risk limits to prevent insolvency (Phantom Position Risk).", e);
             }

             return Err(e);
        }
    }

    Ok(())
}

async fn handle_bundle_buy(config: AppConfig, mint: String, amount_sol: f64) -> Result<()> {
    let mint_pubkey = Pubkey::from_str(&mint).map_err(|_| anyhow!("Invalid mint pubkey"))?;
    let rpc_client = SolmmRpcClient::create(&config.rpc);

    let mut wallet_manager_inst = WalletManager::new();
    wallet_manager_inst.load_from_directory(&config.wallet.keystore_path).await?;
    // Ensure wallets are loaded before wrapping
    if wallet_manager_inst.get_wallets().is_empty() {
         return Err(anyhow!("No wallets found in {}", config.wallet.keystore_path));
    }
    let wallets_count = wallet_manager_inst.get_wallets().len();
    let wallet_manager = Arc::new(wallet_manager_inst);

    let jito_client = JitoClient::new(config.execution.jito_url.clone());
    let reconciler = ExecutionReconciler::new(ReconciliationStrategy::Rebalance, config.execution.slot_tolerance.0);
    let coordinator = MultiBundleCoordinator::new(config.execution.clone(), Arc::new(jito_client), reconciler, wallet_manager.clone(), rpc_client.clone().into());
    let dex_manager = init_dex_manager(rpc_client.clone());
    let account_cache = Arc::new(AccountCache::new());

    let trading_service = TradingService::new(
        Arc::new(SignalEngine::new(1.0)),
        Arc::new(coordinator),
        wallet_manager.clone(),
        Arc::new(dex_manager),
        rpc_client.clone(),
        10.0,
        account_cache,
    );

    trading_service.execute_mass_buy(mint_pubkey, amount_sol).await?;
    println!("Multi-wallet bundle buy triggered for {} SOL across {} wallets.", amount_sol, wallets_count);

    Ok(())
}

async fn handle_buyback(config: AppConfig, mint: String, amount_sol: f64) -> Result<()> {
    handle_bundle_buy(config, mint, amount_sol).await
}

async fn handle_automate(config: AppConfig, _dex: String, mint: String, threshold: f64, sell_percent: f64) -> Result<()> {
    use solmm_core::streaming::{manager::StreamManager, stream_client::WsStreamClient};

    let mint_pubkey = Pubkey::from_str(&mint).map_err(|_| anyhow!("Invalid mint pubkey"))?;
    let rpc_client = SolmmRpcClient::create(&config.rpc);
    let ws_url = config.rpc.url.replace("http", "ws");

    let ws_client = WsStreamClient::new(ws_url).await?;
    let stream_manager = StreamManager::new(Arc::new(ws_client));
    let signal_engine = Arc::new(SignalEngine::new(threshold));

    let mut wallet_manager_inst = WalletManager::new();
    wallet_manager_inst.load_from_directory(&config.wallet.keystore_path).await?;
    let wallet_manager = Arc::new(wallet_manager_inst);

    let jito_client = JitoClient::new(config.execution.jito_url.clone());
    let reconciler = ExecutionReconciler::new(ReconciliationStrategy::Rebalance, config.execution.slot_tolerance.0);
    let coordinator = MultiBundleCoordinator::new(config.execution.clone(), Arc::new(jito_client), reconciler, wallet_manager.clone(), rpc_client.clone().into());
    let dex_manager = init_dex_manager(rpc_client.clone());
    let account_cache = Arc::new(AccountCache::new());

    let trading_service = TradingService::new(
        signal_engine.clone(),
        Arc::new(coordinator),
        wallet_manager.clone(),
        Arc::new(dex_manager),
        rpc_client.clone(),
        sell_percent,
        account_cache,
    );

    println!("Starting Automation Engine...");
    println!("Monitoring {} for incoming buys > {} SOL", mint_pubkey, threshold);
    println!("Auto-sell set to {}% of balance", sell_percent);

    let engine_clone = signal_engine.clone();
    stream_manager.monitor(mint_pubkey, Box::new(move |update| {
        let engine = engine_clone.clone();
        tokio::spawn(async move {
            engine.process_update(update).await;
        });
    })).await?;

    trading_service.run().await?;

    Ok(())
}

/// Helper to calculate SOL value of a token amount
/// Fixes Bug #2: "Million Dollar Benny"
async fn calc_token_value_sol(mint: &Pubkey, amount: u64, decimals_opt: Option<u8>, client: &RpcClient) -> Result<f64> {
    let decimals = match decimals_opt {
        Some(d) => d as u32,
        None => {
            if mint.to_string() == tokens::WSOL {
                tokens::SOL_DECIMALS
            } else {
                // Fetch from chain (Rule 1: KISS - no cache for MVP, safe but slower)
                // Fetch from chain (Rule 1: KISS - no cache for MVP, safe but slower)
                match client.get_token_supply(mint).await {
                    Ok(ui_amount) => ui_amount.decimals as u32,
                    Err(e) => {
                        error!("Failed to fetch decimals for {}: {}. CANNOT TRADE safely.", mint, e);
                        return Err(anyhow!("Critical: Impossible to determine token valuation"));
                    }
                }
            }
        }
    };

    Ok(amount as f64 / 10u64.pow(decimals) as f64)
}
