use dashmap::DashMap;
use solana_sdk::account::Account;
use solana_sdk::pubkey::Pubkey;
use std::sync::Arc;
use spl_token::state::{Account as TokenAccount, GenericTokenAccount};
use solana_program::program_pack::Pack;

#[derive(Clone, Default)]
pub struct AccountCache {
    accounts: Arc<DashMap<Pubkey, Account>>,
}

impl AccountCache {
    pub fn new() -> Self {
        Self {
            accounts: Arc::new(DashMap::new()),
        }
    }

    pub fn update(&self, pubkey: Pubkey, account: Account) {
        self.accounts.insert(pubkey, account);
    }

    pub fn get(&self, pubkey: &Pubkey) -> Option<Account> {
        self.accounts.get(pubkey).map(|r| r.clone())
    }

    /// Optimized helper to get token balance from cached account data
    /// Returns None if account not found or parsing failed
    pub fn get_token_balance(&self, pubkey: &Pubkey) -> Option<u64> {
        if let Some(entry) = self.accounts.get(pubkey) {
            let data = &entry.data;
            if entry.owner == spl_token::id() {
                 return TokenAccount::unpack(data).ok().map(|t| t.amount);
            }
        }
        None
    }
}
