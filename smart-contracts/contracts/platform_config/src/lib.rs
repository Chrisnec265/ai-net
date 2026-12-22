#![no_std]

//! # Platform Config Contract
//!
//! Manages platform-wide configuration for ai-net: fee basis points, the
//! treasury address that receives collected fees, and admin-only controls over
//! both.
//!
//! ## Fee model
//!
//! Fees are expressed in basis points (bp): 1 bp = 0.01 %, so 500 bp = 5 %.
//! The hard cap is 500 bp; `set_fee_bps` rejects values above that.
//!
//! `collect_fee(amount, asset)` calculates `fee = amount * fee_bps / 10_000`,
//! transfers `fee` from the caller to the treasury via a token SAC call, and
//! returns `net = amount - fee`.  The caller is responsible for transferring
//! the net portion to whichever address should receive it.
//!
//! ## Storage layout
//!
//! | Key              | Storage tier | Description                        |
//! |------------------|--------------|------------------------------------|
//! | `DataKey::Admin`    | Instance  | Admin address                      |
//! | `DataKey::Treasury` | Instance  | Treasury address                   |
//! | `DataKey::FeeBps`   | Instance  | Fee in basis points (u32 ≤ 500)    |

mod errors;
mod events;

#[cfg(test)]
mod test;

pub use errors::Error;
use events::{
    FeeCollectedEvent, FeeSetEvent, PlatformInitializedEvent, TreasurySetEvent,
    TreasuryWithdrawnEvent,
};

use soroban_sdk::{
    contract, contractimpl, contracttype, symbol_short, token, Address, Env,
};

/// Maximum fee the contract will ever accept, in basis points (5 %).
pub const MAX_FEE_BPS: u32 = 500;

/// Denominator for basis-point arithmetic.
const BPS_DENOMINATOR: i128 = 10_000;

// ─── Storage keys ────────────────────────────────────────────────────────────

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    /// Admin address (Instance storage).
    Admin,
    /// Treasury address that receives collected fees (Instance storage).
    Treasury,
    /// Platform fee in basis points (Instance storage).
    FeeBps,
}

// ─── Contract ────────────────────────────────────────────────────────────────

#[contract]
pub struct PlatformConfigContract;

// ─── Helpers ─────────────────────────────────────────────────────────────────

/// Require that the stored admin has authorised this invocation and return it.
fn require_admin(env: &Env) -> Result<Address, Error> {
    let admin: Address = env
        .storage()
        .instance()
        .get(&DataKey::Admin)
        .ok_or(Error::NotInitialized)?;
    admin.require_auth();
    Ok(admin)
}

/// Read the current fee in basis points; defaults to 0 when not set.
fn current_fee_bps(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&DataKey::FeeBps)
        .unwrap_or(0u32)
}

// ─── Implementation ───────────────────────────────────────────────────────────

#[contractimpl]
impl PlatformConfigContract {
    // ── Initialisation ────────────────────────────────────────────────────────

    /// Initialise the contract with an admin, a treasury address, and an
    /// opening fee.  Can only be called once.
    ///
    /// # Errors
    /// - `AlreadyInitialized` if the contract has been set up before.
    /// - `FeeTooHigh` if `fee_bps > MAX_FEE_BPS`.
    pub fn initialize(
        env: Env,
        admin: Address,
        treasury: Address,
        fee_bps: u32,
    ) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
        if fee_bps > MAX_FEE_BPS {
            return Err(Error::FeeTooHigh);
        }

        admin.require_auth();

        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().set(&DataKey::Treasury, &treasury);
        env.storage().instance().set(&DataKey::FeeBps, &fee_bps);

        env.events().publish(
            (symbol_short!("platform"), symbol_short!("init")),
            PlatformInitializedEvent {
                admin,
                treasury,
                fee_bps,
            },
        );

        Ok(())
    }

    // ── Fee configuration ─────────────────────────────────────────────────────

    /// Set the platform fee in basis points.  Hard cap: 500 bp (5 %).
    ///
    /// # Errors
    /// - `NotAdmin` / `NotInitialized` if the caller is not the admin.
    /// - `FeeTooHigh` if `fee_bps > 500`.
    pub fn set_fee_bps(env: Env, fee_bps: u32) -> Result<(), Error> {
        require_admin(&env)?;

        if fee_bps > MAX_FEE_BPS {
            return Err(Error::FeeTooHigh);
        }

        let old = current_fee_bps(&env);
        env.storage().instance().set(&DataKey::FeeBps, &fee_bps);

        env.events().publish(
            (symbol_short!("platform"), symbol_short!("fee_set")),
            FeeSetEvent {
                old_fee_bps: old,
                new_fee_bps: fee_bps,
            },
        );

        Ok(())
    }

    /// Return the current fee in basis points.
    pub fn get_fee_bps(env: Env) -> u32 {
        current_fee_bps(&env)
    }

    // ── Treasury configuration ────────────────────────────────────────────────

    /// Update the treasury address.  Only the admin may call this.
    ///
    /// # Errors
    /// - `NotAdmin` / `NotInitialized` if the caller is not the admin.
    pub fn set_treasury(env: Env, treasury: Address) -> Result<(), Error> {
        require_admin(&env)?;

        let old: Address = env
            .storage()
            .instance()
            .get(&DataKey::Treasury)
            .ok_or(Error::NotInitialized)?;

        env.storage().instance().set(&DataKey::Treasury, &treasury);

        env.events().publish(
            (symbol_short!("platform"), symbol_short!("treas_set")),
            TreasurySetEvent {
                old_treasury: old,
                new_treasury: treasury,
            },
        );

        Ok(())
    }

    /// Return the current treasury address.
    pub fn get_treasury(env: Env) -> Result<Address, Error> {
        env.storage()
            .instance()
            .get(&DataKey::Treasury)
            .ok_or(Error::NotInitialized)
    }

    // ── Fee collection ────────────────────────────────────────────────────────

    /// Split `amount` of `asset` into a fee portion and a net portion.
    ///
    /// The caller must have approved this contract to transfer `amount` tokens
    /// on their behalf (standard SAC allowance flow).  This function:
    ///
    /// 1. Calculates `fee = amount * fee_bps / 10_000` (truncated).
    /// 2. Transfers `fee` from the caller to the treasury.
    /// 3. Emits `FeeCollected`.
    /// 4. Returns `net = amount - fee`.
    ///
    /// When `fee_bps` is 0, no transfer is made and `amount` is returned
    /// unchanged.
    ///
    /// # Errors
    /// - `NotInitialized` if the contract has not been set up.
    /// - `InvalidAmount` if `amount <= 0`.
    pub fn collect_fee(env: Env, from: Address, amount: i128, asset: Address) -> Result<i128, Error> {
        // Require the payer to authorise this call so the contract can pull
        // tokens on their behalf.
        from.require_auth();

        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }

        let treasury: Address = env
            .storage()
            .instance()
            .get(&DataKey::Treasury)
            .ok_or(Error::NotInitialized)?;

        let fee_bps = current_fee_bps(&env);
        let fee_amount: i128 = (amount * fee_bps as i128) / BPS_DENOMINATOR;
        let net_amount: i128 = amount - fee_amount;

        if fee_amount > 0 {
            let token_client = token::Client::new(&env, &asset);
            token_client.transfer(&from, &treasury, &fee_amount);
        }

        env.events().publish(
            (symbol_short!("platform"), symbol_short!("fee_coll")),
            FeeCollectedEvent {
                asset,
                gross_amount: amount,
                fee_amount,
                net_amount,
            },
        );

        Ok(net_amount)
    }

    // ── Treasury withdrawal ───────────────────────────────────────────────────

    /// Transfer `amount` of `asset` from the treasury to `to`.
    ///
    /// The treasury address must have granted this contract a sufficient
    /// allowance for the asset, or be a contract account that this contract
    /// can invoke `transfer` on directly.
    ///
    /// Only the admin may call this.
    ///
    /// # Errors
    /// - `NotAdmin` / `NotInitialized` if the caller is not the admin.
    /// - `InvalidAmount` if `amount <= 0`.
    pub fn withdraw_treasury(
        env: Env,
        to: Address,
        asset: Address,
        amount: i128,
    ) -> Result<(), Error> {
        require_admin(&env)?;

        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }

        let treasury: Address = env
            .storage()
            .instance()
            .get(&DataKey::Treasury)
            .ok_or(Error::NotInitialized)?;

        let token_client = token::Client::new(&env, &asset);
        token_client.transfer(&treasury, &to, &amount);

        env.events().publish(
            (symbol_short!("platform"), symbol_short!("treas_wdw")),
            TreasuryWithdrawnEvent {
                to,
                asset,
                amount,
            },
        );

        Ok(())
    }

    // ── Admin rotation ────────────────────────────────────────────────────────

    /// Replace the admin address.  The current admin must authorise this call.
    ///
    /// # Errors
    /// - `NotAdmin` / `NotInitialized` if the caller is not the current admin.
    pub fn set_admin(env: Env, new_admin: Address) -> Result<(), Error> {
        require_admin(&env)?;
        env.storage().instance().set(&DataKey::Admin, &new_admin);
        Ok(())
    }

    /// Return the current admin address.
    pub fn get_admin(env: Env) -> Result<Address, Error> {
        env.storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)
    }
}
