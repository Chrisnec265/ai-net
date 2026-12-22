//! Typed event structs for the platform_config contract.
//!
//! ## Topic convention
//!
//! All events use a two-symbol topic prefix:
//!
//! ```text
//! ("platform", "<action>")
//! ```
//!
//! | Function              | topic[1]       | Data fields                                      |
//! |-----------------------|----------------|--------------------------------------------------|
//! | `initialize`          | `init`         | `admin`, `treasury`, `fee_bps`                   |
//! | `set_fee_bps`         | `fee_set`      | `old_fee_bps`, `new_fee_bps`                     |
//! | `set_treasury`        | `treas_set`    | `old_treasury`, `new_treasury`                   |
//! | `collect_fee`         | `fee_coll`     | `asset`, `gross_amount`, `fee_amount`, `net_amount` |
//! | `withdraw_treasury`   | `treas_wdraw`  | `to`, `asset`, `amount`                          |

use soroban_sdk::{contracttype, Address};

/// Emitted by `initialize`.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct PlatformInitializedEvent {
    pub admin: Address,
    pub treasury: Address,
    pub fee_bps: u32,
}

/// Emitted by `set_fee_bps`.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct FeeSetEvent {
    pub old_fee_bps: u32,
    pub new_fee_bps: u32,
}

/// Emitted by `set_treasury`.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct TreasurySetEvent {
    pub old_treasury: Address,
    pub new_treasury: Address,
}

/// Emitted by `collect_fee`.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct FeeCollectedEvent {
    /// The asset whose tokens were split.
    pub asset: Address,
    /// Total amount passed in before the fee.
    pub gross_amount: i128,
    /// Fee portion transferred to the treasury.
    pub fee_amount: i128,
    /// Net amount returned to the caller.
    pub net_amount: i128,
}

/// Emitted by `withdraw_treasury`.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct TreasuryWithdrawnEvent {
    /// Recipient of the withdrawal.
    pub to: Address,
    /// Asset withdrawn.
    pub asset: Address,
    /// Amount transferred.
    pub amount: i128,
}
