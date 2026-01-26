use solana_program::{
    account_info::{next_account_info, AccountInfo},
    entrypoint::ProgramResult,
    pubkey::Pubkey,
    msg,
    program_pack::Pack,
    program::{invoke, invoke_signed},
    instruction::{Instruction, AccountMeta},
};
use crate::instruction::RouterInstruction;
use borsh::BorshDeserialize;
use spl_token::state::Account as TokenAccount;

pub struct Processor;

impl Processor {
    pub fn process(
        _program_id: &Pubkey,
        accounts: &[AccountInfo],
        instruction_data: &[u8],
    ) -> ProgramResult {
        let instruction = RouterInstruction::try_from_slice(instruction_data)?;

        match instruction {
            RouterInstruction::BuyAndSellPercent {
                amount_in,
                min_sol_out_buy,
                percent_sell_bps,
                min_sol_out_sell,
                dex_discriminator
            } => {
                Self::process_buy_sell_percent(
                    accounts,
                    amount_in,
                    min_sol_out_buy,
                    percent_sell_bps,
                    min_sol_out_sell,
                    dex_discriminator
                )
            }
        }
    }

    fn process_buy_sell_percent(
        accounts: &[AccountInfo],
        amount_in: u64,
        min_sol_out_buy: u64,
        percent_sell_bps: u16,
        min_sol_out_sell: u64,
        dex_discriminator: u8,
    ) -> ProgramResult {
        let account_info_iter = &mut accounts.iter();

        let _user = next_account_info(account_info_iter)?; // Signer
        let _user_source = next_account_info(account_info_iter)?; // SOL Source
        let user_token = next_account_info(account_info_iter)?; // Token Account

        // --- 1. Snapshot Pre-Balance ---
        let pre_balance = {
            let data = user_token.try_borrow_data()?;
            let account = TokenAccount::unpack(&data)?;
            account.amount
        };
        msg!("Router: Pre-Buy Balance: {}", pre_balance);

        // --- 2. CPI Buy ---
        if dex_discriminator == 0 { // Pump.fun
            // Accounts expected for PumpFun Buy:
            // [Global, FeeRecipient, Mint, BondingCurve, AssociatedBondingCurve, AssociatedUser, User, System, Token, Rent, EventAuth, Program]
            // We expect these passed AFTER our first 3 accounts.

            // Collect remaining accounts for CPI
            let mut cpi_accounts = Vec::with_capacity(accounts.len() - 3);
            for acc in account_info_iter.as_slice() {
                cpi_accounts.push(acc.clone());
            }
            // Last account is program_id
            let dex_program = cpi_accounts.last().ok_or(solana_program::program_error::ProgramError::NotEnoughAccountKeys)?;

            // Construct PumpFun Buy Ix
            // Discriminator: [102, 6, 61, 18, 1, 218, 235, 234] = "buy"
            let discriminator: [u8; 8] = [102, 6, 61, 18, 1, 218, 235, 234];
            let mut data = Vec::with_capacity(8 + 8 + 8);
            data.extend_from_slice(&discriminator);
            data.extend_from_slice(&amount_in.to_le_bytes()); // Amount
            data.extend_from_slice(&min_sol_out_buy.to_le_bytes()); // Max SOL Cost

            let instruction = Instruction {
                program_id: *dex_program.key,
                accounts: cpi_accounts.iter().map(|a| {
                    if a.is_signer {
                        AccountMeta::new(*a.key, true)
                    } else if a.is_writable {
                        AccountMeta::new(*a.key, false)
                    } else {
                        AccountMeta::new_readonly(*a.key, false)
                    }
                }).collect(),
                data,
            };

            invoke(&instruction, &cpi_accounts)?;
        } else {
            msg!("Router: Dex not supported yet");
            return Err(solana_program::program_error::ProgramError::InvalidInstructionData);
        }

        // --- 3. Snapshot Post-Balance ---
        let post_balance = {
            let data = user_token.try_borrow_data()?;
            let account = TokenAccount::unpack(&data)?;
            account.amount
        };
        msg!("Router: Post-Buy Balance: {}", post_balance);

        let delta = post_balance.checked_sub(pre_balance).ok_or(solana_program::program_error::ProgramError::Custom(1))?;
        msg!("Router: Tokens Acquired: {}", delta);

        if delta == 0 {
            msg!("Router: No tokens acquired");
            return Ok(());
        }

        // --- 4. Calculate Sell Amount ---
        let sell_amount = (delta as u128 * percent_sell_bps as u128 / 10000) as u64;
        msg!("Router: Selling {} tokens ({}%)", sell_amount, percent_sell_bps as f64 / 100.0);

        if sell_amount == 0 {
             return Ok(());
        }

        // --- 5. CPI Sell ---
        // Same accounts pattern, just Sell instruction
         if dex_discriminator == 0 { // Pump.fun
            // Construct PumpFun Sell Ix
            // Discriminator: [51, 230, 133, 164, 1, 127, 131, 173] = "sell"
            let discriminator: [u8; 8] = [51, 230, 133, 164, 1, 127, 131, 173];
            let mut data = Vec::with_capacity(8 + 8 + 8);
            data.extend_from_slice(&discriminator);
            data.extend_from_slice(&sell_amount.to_le_bytes());
            data.extend_from_slice(&min_sol_out_sell.to_le_bytes()); // Min SOL Out

            // Re-use cpi_accounts array.
            // CAREFUL: PumpFun Sell might expect same accounts?
            // Usually yes: [Global, FeeRecipient, Mint, BondingCurve, AssociatedBondingCurve, AssociatedUser, User, System, Token, Rent, EventAuth, Program]

             let mut cpi_accounts = Vec::with_capacity(accounts.len() - 3);
            // Need to re-iterate because iterator was consumed?
            // account_info_iter is mutable ref, so we need to access via original slice offset
            let cpi_slice = &accounts[3..];
            for acc in cpi_slice {
                cpi_accounts.push(acc.clone());
            }
            let dex_program = cpi_accounts.last().ok_or(solana_program::program_error::ProgramError::NotEnoughAccountKeys)?;

            let instruction = Instruction {
                program_id: *dex_program.key,
                accounts: cpi_accounts.iter().map(|a| {
                     // Need to match signers again
                    if a.is_signer { AccountMeta::new(*a.key, true) }
                    else if a.is_writable { AccountMeta::new(*a.key, false) }
                    else { AccountMeta::new_readonly(*a.key, false) }
                }).collect(),
                data,
            };

            invoke(&instruction, &cpi_accounts)?;
        }

        Ok(())
    }
}
