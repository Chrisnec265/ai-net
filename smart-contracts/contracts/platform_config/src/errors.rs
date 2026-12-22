//! Error codes for the platform_config contract.

use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    /// Contract has already been initialised.
    AlreadyInitialized = 1,
    /// Caller is not the admin.
    NotAdmin = 2,
    /// Fee in basis points exceeds the 500 bp (5 %) hard cap.
    FeeTooHigh = 3,
    /// Amount supplied to `collect_fee` or `withdraw_treasury` is not positive.
    InvalidAmount = 4,
    /// Contract has not been initialised yet.
    NotInitialized = 5,
}
