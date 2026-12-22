#![cfg(test)]

extern crate std;

use soroban_sdk::{
    testutils::{Address as _, AuthorizedFunction, AuthorizedInvocation},
    token::{Client as TokenClient, StellarAssetClient},
    Address, Env, IntoVal,
};

use crate::{Error, PlatformConfigContract, PlatformConfigContractClient, MAX_FEE_BPS};

// ─── Test helpers ─────────────────────────────────────────────────────────────

struct TestSetup {
    env: Env,
    contract_id: Address,
    admin: Address,
    treasury: Address,
    token_id: Address,
}

impl TestSetup {
    /// Deploy a fresh contract and a mock SAC token; do NOT call `initialize`.
    fn new() -> Self {
        let env = Env::default();
        env.mock_all_auths();

        let contract_id = env.register_contract(None, PlatformConfigContract);
        let admin = Address::generate(&env);
        let treasury = Address::generate(&env);

        // Deploy a Stellar Asset Contract token for use in fee tests.
        let token_id = env.register_stellar_asset_contract_v2(admin.clone()).address();

        TestSetup {
            env,
            contract_id,
            admin,
            treasury,
            token_id,
        }
    }

    fn client(&self) -> PlatformConfigContractClient {
        PlatformConfigContractClient::new(&self.env, &self.contract_id)
    }

    /// Mint `amount` tokens to `recipient` using the SAC admin interface.
    fn mint(&self, recipient: &Address, amount: i128) {
        let sac = StellarAssetClient::new(&self.env, &self.token_id);
        sac.mint(recipient, &amount);
    }

    fn token_balance(&self, addr: &Address) -> i128 {
        TokenClient::new(&self.env, &self.token_id).balance(addr)
    }

    /// Initialize with a given `fee_bps`.
    fn init(&self, fee_bps: u32) {
        self.client()
            .initialize(&self.admin, &self.treasury, &fee_bps)
            .unwrap();
    }
}

// ─── Initialisation ───────────────────────────────────────────────────────────

#[test]
fn test_initialize_stores_values() {
    let s = TestSetup::new();
    s.init(100);

    let c = s.client();
    assert_eq!(c.get_fee_bps(), 100);
    assert_eq!(c.get_treasury().unwrap(), s.treasury);
    assert_eq!(c.get_admin().unwrap(), s.admin);
}

#[test]
fn test_initialize_rejects_duplicate() {
    let s = TestSetup::new();
    s.init(100);
    let err = s
        .client()
        .initialize(&s.admin, &s.treasury, &100)
        .unwrap_err();
    assert_eq!(err, Error::AlreadyInitialized);
}

#[test]
fn test_initialize_rejects_fee_above_cap() {
    let s = TestSetup::new();
    let err = s
        .client()
        .initialize(&s.admin, &s.treasury, &(MAX_FEE_BPS + 1))
        .unwrap_err();
    assert_eq!(err, Error::FeeTooHigh);
}

// ─── set_fee_bps ─────────────────────────────────────────────────────────────

#[test]
fn test_set_fee_bps_updates_value() {
    let s = TestSetup::new();
    s.init(100);
    s.client().set_fee_bps(&200).unwrap();
    assert_eq!(s.client().get_fee_bps(), 200);
}

#[test]
fn test_set_fee_bps_at_cap_is_accepted() {
    let s = TestSetup::new();
    s.init(0);
    s.client().set_fee_bps(&MAX_FEE_BPS).unwrap();
    assert_eq!(s.client().get_fee_bps(), MAX_FEE_BPS);
}

#[test]
fn test_set_fee_bps_above_cap_rejected() {
    let s = TestSetup::new();
    s.init(100);
    let err = s.client().set_fee_bps(&(MAX_FEE_BPS + 1)).unwrap_err();
    assert_eq!(err, Error::FeeTooHigh);
}

#[test]
fn test_set_fee_bps_zero_accepted() {
    let s = TestSetup::new();
    s.init(100);
    s.client().set_fee_bps(&0).unwrap();
    assert_eq!(s.client().get_fee_bps(), 0);
}

#[test]
fn test_set_fee_bps_non_admin_rejected() {
    let s = TestSetup::new();
    s.init(100);

    // Replace mock_all_auths with a fresh env that does NOT auto-approve.
    let env2 = Env::default();
    let contract_id2 = env2.register_contract(None, PlatformConfigContract);
    let admin2 = Address::generate(&env2);
    let treasury2 = Address::generate(&env2);
    let stranger = Address::generate(&env2);

    env2.mock_all_auths();
    PlatformConfigContractClient::new(&env2, &contract_id2)
        .initialize(&admin2, &treasury2, &100)
        .unwrap();

    // Now disable auto-auth and attempt a call signed by a stranger.
    // We set up auths only for the stranger, not the admin.
    env2.set_auths(&[AuthorizedInvocation {
        function: AuthorizedFunction::Contract((
            contract_id2.clone(),
            soroban_sdk::symbol_short!("set_fee_bps"),
            (200u32,).into_val(&env2),
        )),
        sub_invocations: std::vec![],
    }]);

    // The contract must require_auth for the stored admin, not for the caller,
    // so this will fail when stranger is not the admin.
    let result = PlatformConfigContractClient::new(&env2, &contract_id2).set_fee_bps(&200);
    assert!(result.is_err());
}

// ─── collect_fee ─────────────────────────────────────────────────────────────

#[test]
fn test_collect_fee_correct_split() {
    let s = TestSetup::new();
    s.init(200); // 2 %

    let payer = Address::generate(&s.env);
    s.mint(&payer, 10_000);

    // gross=10_000, fee_bps=200 → fee=200, net=9_800
    let net = s
        .client()
        .collect_fee(&payer, &10_000i128, &s.token_id)
        .unwrap();

    assert_eq!(net, 9_800);
    assert_eq!(s.token_balance(&s.treasury), 200);
    assert_eq!(s.token_balance(&payer), 9_800);
}

#[test]
fn test_collect_fee_zero_bps_no_transfer() {
    let s = TestSetup::new();
    s.init(0); // 0 %

    let payer = Address::generate(&s.env);
    s.mint(&payer, 5_000);

    let net = s
        .client()
        .collect_fee(&payer, &5_000i128, &s.token_id)
        .unwrap();

    assert_eq!(net, 5_000);
    // Treasury should still be empty — no transfer at 0 bps.
    assert_eq!(s.token_balance(&s.treasury), 0);
    assert_eq!(s.token_balance(&payer), 5_000);
}

#[test]
fn test_collect_fee_max_bps() {
    let s = TestSetup::new();
    s.init(MAX_FEE_BPS); // 5 %

    let payer = Address::generate(&s.env);
    s.mint(&payer, 10_000);

    // fee = 10_000 * 500 / 10_000 = 500, net = 9_500
    let net = s
        .client()
        .collect_fee(&payer, &10_000i128, &s.token_id)
        .unwrap();

    assert_eq!(net, 9_500);
    assert_eq!(s.token_balance(&s.treasury), 500);
}

#[test]
fn test_collect_fee_rejects_zero_amount() {
    let s = TestSetup::new();
    s.init(100);

    let payer = Address::generate(&s.env);
    let err = s
        .client()
        .collect_fee(&payer, &0i128, &s.token_id)
        .unwrap_err();
    assert_eq!(err, Error::InvalidAmount);
}

#[test]
fn test_collect_fee_rejects_negative_amount() {
    let s = TestSetup::new();
    s.init(100);

    let payer = Address::generate(&s.env);
    let err = s
        .client()
        .collect_fee(&payer, &(-1i128), &s.token_id)
        .unwrap_err();
    assert_eq!(err, Error::InvalidAmount);
}

// ─── withdraw_treasury ───────────────────────────────────────────────────────

#[test]
fn test_withdraw_treasury_transfers_tokens() {
    let s = TestSetup::new();
    s.init(500); // 5 %

    // Fund the treasury directly.
    s.mint(&s.treasury, 1_000);

    let recipient = Address::generate(&s.env);
    s.client()
        .withdraw_treasury(&recipient, &s.token_id, &400i128)
        .unwrap();

    assert_eq!(s.token_balance(&recipient), 400);
    assert_eq!(s.token_balance(&s.treasury), 600);
}

#[test]
fn test_withdraw_treasury_rejects_zero_amount() {
    let s = TestSetup::new();
    s.init(100);

    let recipient = Address::generate(&s.env);
    let err = s
        .client()
        .withdraw_treasury(&recipient, &s.token_id, &0i128)
        .unwrap_err();
    assert_eq!(err, Error::InvalidAmount);
}

#[test]
fn test_withdraw_treasury_non_admin_rejected() {
    let s = TestSetup::new();
    s.init(100);

    s.mint(&s.treasury, 500);

    // Create a separate env where only a stranger is authed.
    let env2 = Env::default();
    let contract_id2 = env2.register_contract(None, PlatformConfigContract);
    let admin2 = Address::generate(&env2);
    let treasury2 = Address::generate(&env2);
    let token_id2 = env2
        .register_stellar_asset_contract_v2(admin2.clone())
        .address();
    let recipient2 = Address::generate(&env2);

    env2.mock_all_auths();
    PlatformConfigContractClient::new(&env2, &contract_id2)
        .initialize(&admin2, &treasury2, &100)
        .unwrap();

    // Stranger tries to withdraw.
    env2.set_auths(&[AuthorizedInvocation {
        function: AuthorizedFunction::Contract((
            contract_id2.clone(),
            soroban_sdk::symbol_short!("wdraw_trs"),
            (&recipient2, &token_id2, 100i128).into_val(&env2),
        )),
        sub_invocations: std::vec![],
    }]);

    let result = PlatformConfigContractClient::new(&env2, &contract_id2)
        .withdraw_treasury(&recipient2, &token_id2, &100i128);
    assert!(result.is_err());
}

// ─── Rounding / precision ─────────────────────────────────────────────────────

#[test]
fn test_fee_truncation() {
    // 100 bps on 1 token: fee = 1 * 100 / 10_000 = 0 (truncated), net = 1.
    let s = TestSetup::new();
    s.init(100);

    let payer = Address::generate(&s.env);
    s.mint(&payer, 1);

    let net = s
        .client()
        .collect_fee(&payer, &1i128, &s.token_id)
        .unwrap();

    assert_eq!(net, 1);
    assert_eq!(s.token_balance(&s.treasury), 0);
}
