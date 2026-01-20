use crate::signals::engine::{Signal, SignalEngine};
use crate::execution::coordinator::MultiBundleCoordinator;
use crate::execution::types::JitoPacket;
use crate::wallet::manager::WalletManager;
use crate::dex::manager::{DexManager, DexType};
use crate::dex::types::SwapParams;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signer::Signer;
use solana_sdk::transaction::Transaction;
use solana_client::nonblocking::rpc_client::RpcClient;
use std::sync::Arc;
use std::str::FromStr;
use log::{info, error, warn};
use anyhow::{Result, anyhow};
use std::collections::HashSet;
use tokio::sync::RwLock;
use futures::stream::{self, StreamExt};

pub struct TradingService {
    signal_engine: Arc<SignalEngine>,
    coordinator: Arc<MultiBundleCoordinator>,
    wallet_manager: Arc<WalletManager>,
    dex_manager: Arc<DexManager>,
    rpc_client: Arc<RpcClient>,
    sell_percent: f64,
    active_sells: Arc<RwLock<HashSet<Pubkey>>>,
}

impl TradingService {
    pub fn new(
        signal_engine: Arc<SignalEngine>,
        coordinator: Arc<MultiBundleCoordinator>,
        wallet_manager: Arc<WalletManager>,
        dex_manager: Arc<DexManager>,
        rpc_client: Arc<RpcClient>,
        sell_percent: f64,
    ) -> Self {
        Self {
            signal_engine,
            coordinator,
            wallet_manager,
            dex_manager,
            rpc_client,
            sell_percent,
            active_sells: Arc::new(RwLock::new(HashSet::new())),
        }
    }

    pub async fn run(&self) -> Result<()> {
        let mut rx = self.signal_engine.subscribe();
        info!("TradingService started. Listening for signals...");

        while let Ok(signal) = rx.recv().await {
            match signal {
                Signal::AutoSell { mint, inflow_sol } => {
                    info!("AutoSell Signal received for mint {}. Inflow: {} SOL. Triggering {}% sell.", mint, inflow_sol, self.sell_percent);
                    if let Err(e) = self.execute_mass_sell(mint).await {
                        error!("Failed to execute mass sell: {}", e);
                    }
                },
                Signal::Buyback { mint, amount_sol } => {
                   info!("Buyback Signal received for mint {}. Amount: {} SOL.", mint, amount_sol);
                   if let Err(e) = self.execute_mass_buy(mint, amount_sol).await {
                        error!("Failed to execute mass buy: {}", e);
                    }
                },
                _ => {}
            }
        }
        Ok(())
    }

    async fn execute_mass_sell(&self, mint: Pubkey) -> Result<()> {
        // 1. Sell Cooldown / Re-entrancy Guard (Audit Fix)
        {
            let mut active = self.active_sells.write().await;
            if active.contains(&mint) {
                warn!("Mass sell already in progress for {}. Skipping.", mint);
                return Ok(());
            }
            active.insert(mint);
        }

        let wallets = self.wallet_manager.get_wallets();
        info!("Gathering balances for {} wallets for mass sell...", wallets.len());

        // 2. Parallel Balance Gathering (Audit Fix: Performance)
        let balance_results: Vec<_> = stream::iter(wallets.iter()) // Iterate over references
            .map(|wallet| {
                let rpc = self.rpc_client.clone();
                let user = wallet.pubkey();
                async move {
                    let ata = spl_associated_token_account::get_associated_token_address(&user, &mint);
                    match rpc.get_token_account_balance(&ata).await {
                        Ok(b) => Some((user, b.amount.parse::<u64>().unwrap_or(0))),
                        Err(_) => None,
                    }
                }
            })
            .buffer_unordered(10) // Concurrent limit for RPC calls
            .collect()
            .await;

        let mut packets = Vec::new();
        let recent_blockhash = self.rpc_client.get_latest_blockhash().await?;

        for wallet in wallets {
            let user = wallet.pubkey();
            let balance = balance_results.iter()
                .flatten()
                .find(|(u, _)| *u == user)
                .map(|(_, b)| *b)
                .unwrap_or(0);

            let amount_to_sell = (balance as f64 * self.sell_percent / 100.0) as u64;
            if amount_to_sell == 0 { continue; }

            let params = SwapParams {
                input_mint: mint,
                output_mint: Pubkey::from_str("So11111111111111111111111111111111111111112").unwrap(),
                amount_in: amount_to_sell,
                minimum_amount_out: 0,
                slippage_bps: 1000,
                user,
                pool: None,
            };

            let ix = self.dex_manager.build_swap(DexType::Pumpfun, &params).await?;
            let message = solana_sdk::message::Message::new(&[ix], Some(&user));
            let mut tx = Transaction::new_unsigned(message);
            tx.sign(&[wallet], recent_blockhash);

            packets.push(JitoPacket::new(tx).map_err(|e| anyhow!("Serialize failed: {}", e))?);
        }

        if !packets.is_empty() {
            let current_slot = self.rpc_client.get_slot().await?;
            if let Err(e) = self.coordinator.submit_transaction_batch(packets, current_slot).await {
                error!("Mass sell submission failed: {}", e);
            } else {
                info!("Mass sell submitted successfully for {}.", mint);
            }
        } else {
            info!("No positions found to sell for {}.", mint);
        }

        // 3. Cleanup Guard
        self.active_sells.write().await.remove(&mint);

        Ok(())
    }

    pub async fn execute_mass_buy(&self, mint: Pubkey, amount_sol: f64) -> Result<()> {
        let wallets = self.wallet_manager.get_wallets();
        let mut packets = Vec::new();

        if wallets.is_empty() { return Ok(()); }

        let lamports_per_wallet = (amount_sol * 1_000_000_000.0 / wallets.len() as f64) as u64;
        let recent_blockhash = self.rpc_client.get_latest_blockhash().await?;

        for wallet in wallets {
            let user = wallet.pubkey();
            let params = SwapParams {
                input_mint: Pubkey::from_str("So11111111111111111111111111111111111111112").unwrap(),
                output_mint: mint,
                amount_in: lamports_per_wallet,
                minimum_amount_out: 0,
                slippage_bps: 500,
                user,
                pool: None,
            };

            let ix = self.dex_manager.build_swap(DexType::Pumpfun, &params).await?;
            let message = solana_sdk::message::Message::new(&[ix], Some(&user));
            let mut tx = Transaction::new_unsigned(message);
            tx.sign(&[wallet], recent_blockhash);

            packets.push(JitoPacket::new(tx).map_err(|e| anyhow!("Serialize failed: {}", e))?);
        }

        let current_slot = self.rpc_client.get_slot().await?;
        self.coordinator.submit_transaction_batch(packets, current_slot).await?;

        Ok(())
    }
}
