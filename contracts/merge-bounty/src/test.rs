#![cfg(test)]
extern crate std;

use super::*;
use soroban_sdk::{
    testutils::{Address as _, Events as _, Ledger, MockAuth, MockAuthInvoke},
    token::{StellarAssetClient, TokenClient},
    vec, Event, IntoVal,
};

const REPO: &str = "acme/widgets";
const START: u64 = 1_800_000_000;
const DAY: u64 = 86_400;

struct Setup<'a> {
    env: Env,
    id: Address,
    client: MergeBountyClient<'a>,
    token: TokenClient<'a>,
    token_admin: StellarAssetClient<'a>,
    maintainer: Address,
    releaser: Address,
    alice: Address,
    bob: Address,
    dev: Address,
    dev2: Address,
}

fn setup_with_challenge(challenge: u64) -> Setup<'static> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.timestamp = START);

    let issuer = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(issuer);
    let token = TokenClient::new(&env, &sac.address());
    let token_admin = StellarAssetClient::new(&env, &sac.address());

    let id = env.register(MergeBounty, ());
    let client = MergeBountyClient::new(&env, &id);

    let maintainer = Address::generate(&env);
    let releaser = Address::generate(&env);
    let alice = Address::generate(&env);
    let bob = Address::generate(&env);
    let dev = Address::generate(&env);
    let dev2 = Address::generate(&env);
    for a in [&maintainer, &alice, &bob] {
        token_admin.mint(a, &1_000_000);
    }
    client.register_repo(&maintainer, &s(&env, REPO), &releaser, &challenge);

    Setup {
        env,
        id,
        client,
        token,
        token_admin,
        maintainer,
        releaser,
        alice,
        bob,
        dev,
        dev2,
    }
}

fn setup() -> Setup<'static> {
    setup_with_challenge(0)
}

fn s(env: &Env, v: &str) -> String {
    String::from_str(env, v)
}

fn one(env: &Env, to: &Address) -> Vec<Payout> {
    vec![
        env,
        Payout {
            to: to.clone(),
            bps: 10_000,
        },
    ]
}

fn open(t: &Setup, funder: &Address, issue: u64, amount: i128) -> u64 {
    t.client.create_bounty(
        funder,
        &s(&t.env, REPO),
        &issue,
        &t.token.address,
        &amount,
        &(START + 30 * DAY),
    )
}

fn advance(env: &Env, secs: u64) {
    env.ledger().with_mut(|l| l.timestamp += secs);
}

// ------------------------------------------------------------ repos ---

#[test]
fn register_repo_stores_record() {
    let t = setup();
    let r = t.client.get_repo(&s(&t.env, REPO)).unwrap();
    assert_eq!(r.owner, t.maintainer);
    assert_eq!(r.releaser, t.releaser);
    assert_eq!(r.challenge_secs, 0);
    assert!(t.client.get_repo(&s(&t.env, "other/repo")).is_none());
}

#[test]
fn register_repo_twice_fails() {
    let t = setup();
    let squatter = Address::generate(&t.env);
    let res = t
        .client
        .try_register_repo(&squatter, &s(&t.env, REPO), &squatter, &0);
    assert_eq!(res, Err(Ok(ce(Error::RepoAlreadyRegistered))));
}

#[test]
fn repo_name_validation() {
    let t = setup();
    let o = &t.maintainer;
    for bad in [
        "",
        "ab",
        "noslash",
        "/lead",
        "trail/",
        "a/b/c",
        "Acme/Widgets",
        "acme/wid gets",
        "acme/wïdgets",
    ] {
        let res = t.client.try_register_repo(o, &s(&t.env, bad), o, &0);
        assert_eq!(res, Err(Ok(ce(Error::InvalidRepoName))), "accepted {bad:?}");
    }
    for good in ["a/b", "my-org/my_repo.rs", "x1/y2"] {
        t.client.register_repo(o, &s(&t.env, good), o, &0);
    }
    let long = std::format!("{}/{}", "a".repeat(50), "b".repeat(50)); // 101 bytes
    let res = t.client.try_register_repo(o, &s(&t.env, &long), o, &0);
    assert_eq!(res, Err(Ok(ce(Error::InvalidRepoName))));
}

#[test]
fn challenge_window_capped() {
    let t = setup();
    let res = t.client.try_register_repo(
        &t.maintainer,
        &s(&t.env, "acme/other"),
        &t.releaser,
        &(MAX_CHALLENGE_SECS + 1),
    );
    assert_eq!(res, Err(Ok(ce(Error::InvalidChallengeWindow))));
}

#[test]
fn update_repo_requires_owner_auth() {
    let t = setup();
    let new_releaser = Address::generate(&t.env);
    t.client.update_repo(&s(&t.env, REPO), &new_releaser, &3600);
    assert_eq!(
        t.env.auths()[0].0,
        t.maintainer,
        "update_repo must be authorized by the maintainer"
    );
    let r = t.client.get_repo(&s(&t.env, REPO)).unwrap();
    assert_eq!(r.releaser, new_releaser);
    assert_eq!(r.challenge_secs, 3600);
}

#[test]
fn transfer_repo_needs_both_signatures() {
    let t = setup();
    let new_owner = Address::generate(&t.env);
    t.client.transfer_repo(&s(&t.env, REPO), &new_owner);
    let signers: std::vec::Vec<Address> = t.env.auths().iter().map(|a| a.0.clone()).collect();
    assert!(signers.contains(&t.maintainer));
    assert!(signers.contains(&new_owner));
    assert_eq!(
        t.client.get_repo(&s(&t.env, REPO)).unwrap().owner,
        new_owner
    );
}

// ---------------------------------------------------------- funding ---

#[test]
fn create_bounty_escrows_funds() {
    let t = setup();
    let id = open(&t, &t.alice, 42, 500);
    assert_eq!(id, 1);
    assert_eq!(t.client.bounty_count(), 1);
    assert_eq!(t.token.balance(&t.alice), 1_000_000 - 500);
    assert_eq!(t.token.balance(&t.id), 500);

    let b = t.client.get_bounty(&id).unwrap();
    assert_eq!(b.repo, s(&t.env, REPO));
    assert_eq!(b.issue, 42);
    assert_eq!(b.total, 500);
    assert_eq!(b.status, Status::Open);
    assert_eq!(b.funders, vec![&t.env, t.alice.clone()]);
    assert_eq!(b.created_at, START);
    assert_eq!(t.client.bounty_for_issue(&s(&t.env, REPO), &42), Some(id));
    assert_eq!(t.client.contribution(&id, &t.alice), 500);
}

#[test]
fn create_bounty_emits_event() {
    let t = setup();
    let id = open(&t, &t.alice, 7, 100);
    let expected = BountyCreated {
        id,
        repo: s(&t.env, REPO),
        issue: 7,
        token: t.token.address.clone(),
        funder: t.alice.clone(),
        amount: 100,
        expires_at: START + 30 * DAY,
    };
    let ours = t.env.events().all().filter_by_contract(&t.id);
    assert_eq!(ours, [expected.to_xdr(&t.env, &t.id)]);
}

#[test]
fn create_bounty_requires_funder_auth() {
    let env = Env::default();
    env.ledger().with_mut(|l| l.timestamp = START);
    let issuer = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(issuer);
    let token_admin = StellarAssetClient::new(&env, &sac.address());
    let id = env.register(MergeBounty, ());
    let client = MergeBountyClient::new(&env, &id);
    let owner = Address::generate(&env);
    let victim = Address::generate(&env);
    let repo = s(&env, REPO);

    env.mock_auths(&[MockAuth {
        address: &owner,
        invoke: &MockAuthInvoke {
            contract: &id,
            fn_name: "register_repo",
            args: (owner.clone(), repo.clone(), owner.clone(), 0u64).into_val(&env),
            sub_invokes: &[],
        },
    }]);
    client.register_repo(&owner, &repo, &owner, &0);
    env.mock_all_auths();
    token_admin.mint(&victim, &1000);

    // No auth from the victim: someone tries to fund a bounty with their money.
    env.set_auths(&[]);
    let res = client.try_create_bounty(&victim, &repo, &1, &sac.address(), &100, &(START + DAY));
    assert!(
        res.is_err(),
        "funding without the funder's signature must fail"
    );
}

#[test]
fn create_bounty_rejects_bad_input() {
    let t = setup();
    let repo = s(&t.env, REPO);
    let tok = &t.token.address;
    let a = &t.alice;
    let exp = START + DAY;
    assert_eq!(
        t.client.try_create_bounty(a, &repo, &1, tok, &0, &exp),
        Err(Ok(ce(Error::InvalidAmount)))
    );
    assert_eq!(
        t.client.try_create_bounty(a, &repo, &1, tok, &-5, &exp),
        Err(Ok(ce(Error::InvalidAmount)))
    );
    assert_eq!(
        t.client
            .try_create_bounty(a, &s(&t.env, "nobody/here"), &1, tok, &10, &exp),
        Err(Ok(ce(Error::RepoNotFound)))
    );
    assert_eq!(
        t.client
            .try_create_bounty(a, &repo, &1, tok, &10, &(START + 59)),
        Err(Ok(ce(Error::InvalidExpiry)))
    );
    assert_eq!(
        t.client
            .try_create_bounty(a, &repo, &1, tok, &10, &(START + MAX_DURATION_SECS + 1)),
        Err(Ok(ce(Error::InvalidExpiry)))
    );
}

#[test]
fn one_open_bounty_per_issue() {
    let t = setup();
    open(&t, &t.alice, 5, 100);
    let res = t.client.try_create_bounty(
        &t.bob,
        &s(&t.env, REPO),
        &5,
        &t.token.address,
        &100,
        &(START + DAY),
    );
    assert_eq!(res, Err(Ok(ce(Error::BountyAlreadyOpen))));
    // A different issue is fine.
    assert_eq!(open(&t, &t.bob, 6, 100), 2);
}

#[test]
fn issue_can_be_rebountied_after_close() {
    let t = setup();
    let first = open(&t, &t.alice, 5, 100);
    t.client.cancel(&first);
    let second = open(&t, &t.bob, 5, 300);
    assert_ne!(first, second);
    assert_eq!(
        t.client.bounty_for_issue(&s(&t.env, REPO), &5),
        Some(second)
    );
}

#[test]
fn top_up_multi_funder() {
    let t = setup();
    let id = open(&t, &t.alice, 1, 100);
    t.client.top_up(&t.bob, &id, &250);
    t.client.top_up(&t.alice, &id, &50);
    let b = t.client.get_bounty(&id).unwrap();
    assert_eq!(b.total, 400);
    assert_eq!(b.funders, vec![&t.env, t.alice.clone(), t.bob.clone()]);
    assert_eq!(t.client.contribution(&id, &t.alice), 150);
    assert_eq!(t.client.contribution(&id, &t.bob), 250);
    assert_eq!(t.token.balance(&t.id), 400);
}

#[test]
fn top_up_emits_event() {
    let t = setup();
    let id = open(&t, &t.alice, 1, 100);
    t.client.top_up(&t.bob, &id, &25);
    let ours = t.env.events().all().filter_by_contract(&t.id);
    let expected = BountyFunded {
        id,
        funder: t.bob.clone(),
        amount: 25,
        total: 125,
    };
    assert_eq!(ours, [expected.to_xdr(&t.env, &t.id)]);
}

#[test]
fn top_up_rules() {
    let t = setup();
    let id = open(&t, &t.alice, 1, 100);
    assert_eq!(
        t.client.try_top_up(&t.bob, &id, &0),
        Err(Ok(ce(Error::InvalidAmount)))
    );
    assert_eq!(
        t.client.try_top_up(&t.bob, &99, &10),
        Err(Ok(ce(Error::BountyNotFound)))
    );
    advance(&t.env, 30 * DAY);
    assert_eq!(
        t.client.try_top_up(&t.bob, &id, &10),
        Err(Ok(ce(Error::Expired)))
    );
}

#[test]
fn funder_cap_enforced() {
    let t = setup();
    let id = open(&t, &t.alice, 1, 1);
    for _ in 1..MAX_FUNDERS {
        let f = Address::generate(&t.env);
        t.token_admin.mint(&f, &10);
        t.client.top_up(&f, &id, &1);
    }
    let late = Address::generate(&t.env);
    t.token_admin.mint(&late, &10);
    assert_eq!(
        t.client.try_top_up(&late, &id, &1),
        Err(Ok(ce(Error::TooManyFunders)))
    );
    // Existing funders can still add more.
    t.client.top_up(&t.alice, &id, &5);
    assert_eq!(t.client.get_bounty(&id).unwrap().funders.len(), MAX_FUNDERS);
}

// ---------------------------------------------------------- release ---

#[test]
fn release_pays_single_contributor() {
    let t = setup();
    let id = open(&t, &t.alice, 1, 700);
    t.client.top_up(&t.bob, &id, &300);
    t.client.release(&id, &12, &one(&t.env, &t.dev));
    assert_eq!(t.token.balance(&t.dev), 1000);
    assert_eq!(t.token.balance(&t.id), 0);
    let b = t.client.get_bounty(&id).unwrap();
    assert_eq!(b.status, Status::Released);
    let r = t.client.get_release(&id).unwrap();
    assert_eq!(r.pr, 12);
    assert_eq!(r.unlock_at, START);
}

#[test]
fn release_requires_releaser_auth() {
    let t = setup();
    let id = open(&t, &t.alice, 1, 700);
    t.client.release(&id, &12, &one(&t.env, &t.dev));
    let signers: std::vec::Vec<Address> = t.env.auths().iter().map(|a| a.0.clone()).collect();
    assert_eq!(signers, std::vec![t.releaser.clone()]);
}

#[test]
fn release_by_stranger_is_rejected() {
    let t = setup();
    let id = open(&t, &t.alice, 1, 700);
    let attacker = Address::generate(&t.env);
    // Only the attacker signs; the releaser does not.
    t.env.mock_auths(&[MockAuth {
        address: &attacker,
        invoke: &MockAuthInvoke {
            contract: &t.id,
            fn_name: "release",
            args: (id, 12u64, one(&t.env, &attacker)).into_val(&t.env),
            sub_invokes: &[],
        },
    }]);
    let res = t.client.try_release(&id, &12, &one(&t.env, &attacker));
    assert!(res.is_err());
    assert_eq!(t.token.balance(&attacker), 0);
    assert_eq!(t.token.balance(&t.id), 700);
}

#[test]
fn maintainer_key_alone_cannot_release() {
    // The releaser is a separate key; the maintainer must rotate it to release.
    let t = setup();
    let id = open(&t, &t.alice, 1, 700);
    t.env.mock_auths(&[MockAuth {
        address: &t.maintainer,
        invoke: &MockAuthInvoke {
            contract: &t.id,
            fn_name: "release",
            args: (id, 12u64, one(&t.env, &t.maintainer)).into_val(&t.env),
            sub_invokes: &[],
        },
    }]);
    assert!(t
        .client
        .try_release(&id, &12, &one(&t.env, &t.maintainer))
        .is_err());
}

#[test]
fn release_split_with_rounding_dust() {
    let t = setup();
    let id = open(&t, &t.alice, 1, 1001);
    let payouts = vec![
        &t.env,
        Payout {
            to: t.dev.clone(),
            bps: 3333,
        },
        Payout {
            to: t.dev2.clone(),
            bps: 6667,
        },
    ];
    t.client.release(&id, &3, &payouts);
    // 1001 * 3333 / 10000 = 333 (floor); last recipient takes the remainder.
    assert_eq!(t.token.balance(&t.dev), 333);
    assert_eq!(t.token.balance(&t.dev2), 668);
    assert_eq!(t.token.balance(&t.id), 0);
}

#[test]
fn release_events() {
    let t = setup();
    let id = open(&t, &t.alice, 1, 100);
    let payouts = vec![
        &t.env,
        Payout {
            to: t.dev.clone(),
            bps: 5000,
        },
        Payout {
            to: t.dev2.clone(),
            bps: 5000,
        },
    ];
    t.client.release(&id, &9, &payouts);
    let ours = t.env.events().all().filter_by_contract(&t.id);
    assert_eq!(
        ours,
        [
            ReleaseRequested {
                id,
                pr: 9,
                unlock_at: START
            }
            .to_xdr(&t.env, &t.id),
            BountyPaid {
                id,
                to: t.dev.clone(),
                amount: 50,
                pr: 9
            }
            .to_xdr(&t.env, &t.id),
            BountyPaid {
                id,
                to: t.dev2.clone(),
                amount: 50,
                pr: 9
            }
            .to_xdr(&t.env, &t.id),
            BountyClosed {
                id,
                status: Status::Released
            }
            .to_xdr(&t.env, &t.id),
        ]
    );
}

#[test]
fn invalid_payouts_rejected() {
    let t = setup();
    let id = open(&t, &t.alice, 1, 100);
    let e = &t.env;
    let p = |to: &Address, bps: u32| Payout {
        to: to.clone(),
        bps,
    };
    let cases: std::vec::Vec<Vec<Payout>> = std::vec![
        Vec::new(e),                                  // empty
        vec![e, p(&t.dev, 9_999)],                    // under 100%
        vec![e, p(&t.dev, 6_000), p(&t.dev2, 5_000)], // over 100%
        vec![e, p(&t.dev, 0), p(&t.dev2, 10_000)],    // zero share
        vec![e, p(&t.dev, 5_000), p(&t.dev, 5_000)],  // duplicate
        vec![e, p(&t.id, 10_000)],                    // escrow itself
    ];
    for c in cases {
        assert_eq!(
            t.client.try_release(&id, &1, &c),
            Err(Ok(ce(Error::InvalidPayouts)))
        );
    }
    let mut many = Vec::new(e);
    for _ in 0..(MAX_RECIPIENTS + 1) {
        many.push_back(p(&Address::generate(e), 1));
    }
    assert_eq!(
        t.client.try_release(&id, &1, &many),
        Err(Ok(ce(Error::InvalidPayouts)))
    );
    assert_eq!(t.token.balance(&t.id), 100);
}

#[test]
fn cannot_release_twice() {
    let t = setup();
    let id = open(&t, &t.alice, 1, 100);
    t.client.release(&id, &1, &one(&t.env, &t.dev));
    assert_eq!(
        t.client.try_release(&id, &1, &one(&t.env, &t.dev2)),
        Err(Ok(ce(Error::NotOpen)))
    );
    assert_eq!(t.token.balance(&t.dev2), 0);
}

#[test]
fn release_still_allowed_after_expiry_until_refunded() {
    // A PR merged just after expiry can still be paid until someone refunds.
    let t = setup();
    let id = open(&t, &t.alice, 1, 100);
    advance(&t.env, 31 * DAY);
    t.client.release(&id, &1, &one(&t.env, &t.dev));
    assert_eq!(t.token.balance(&t.dev), 100);
    assert_eq!(
        t.client.try_refund_expired(&id),
        Err(Ok(ce(Error::NotOpen)))
    );
}

// ------------------------------------------------- challenge window ---

#[test]
fn challenge_window_pending_then_finalize() {
    let t = setup_with_challenge(DAY);
    let id = open(&t, &t.alice, 1, 100);
    t.client.release(&id, &4, &one(&t.env, &t.dev));
    let b = t.client.get_bounty(&id).unwrap();
    assert_eq!(b.status, Status::PendingRelease);
    assert_eq!(t.client.get_release(&id).unwrap().unlock_at, START + DAY);
    assert_eq!(t.token.balance(&t.dev), 0);

    assert_eq!(
        t.client.try_finalize(&id),
        Err(Ok(ce(Error::ChallengeWindowActive)))
    );
    // Pending bounties can't be topped up or released again.
    assert_eq!(
        t.client.try_top_up(&t.bob, &id, &1),
        Err(Ok(ce(Error::NotOpen)))
    );
    assert_eq!(
        t.client.try_release(&id, &5, &one(&t.env, &t.dev2)),
        Err(Ok(ce(Error::NotOpen)))
    );

    advance(&t.env, DAY);
    t.client.finalize(&id);
    assert_eq!(t.token.balance(&t.dev), 100);
    assert_eq!(t.client.get_bounty(&id).unwrap().status, Status::Released);
    assert_eq!(t.client.try_finalize(&id), Err(Ok(ce(Error::NotPending))));
}

#[test]
fn veto_returns_bounty_to_open() {
    let t = setup_with_challenge(DAY);
    let id = open(&t, &t.alice, 1, 100);
    let thief = Address::generate(&t.env);
    t.client.release(&id, &4, &one(&t.env, &thief));
    t.client.veto(&id);
    assert_eq!(t.env.auths()[0].0, t.maintainer);
    let b = t.client.get_bounty(&id).unwrap();
    assert_eq!(b.status, Status::Open);
    assert!(t.client.get_release(&id).is_none());
    advance(&t.env, 2 * DAY);
    assert_eq!(t.client.try_finalize(&id), Err(Ok(ce(Error::NotPending))));
    assert_eq!(t.token.balance(&thief), 0);
    // A correct release afterwards works.
    t.client.release(&id, &5, &one(&t.env, &t.dev));
    advance(&t.env, DAY);
    t.client.finalize(&id);
    assert_eq!(t.token.balance(&t.dev), 100);
}

#[test]
fn veto_only_when_pending() {
    let t = setup_with_challenge(DAY);
    let id = open(&t, &t.alice, 1, 100);
    assert_eq!(t.client.try_veto(&id), Err(Ok(ce(Error::NotPending))));
}

#[test]
fn pending_release_keeps_unlock_after_window_change() {
    let t = setup_with_challenge(DAY);
    let id = open(&t, &t.alice, 1, 100);
    t.client.release(&id, &4, &one(&t.env, &t.dev));
    t.client.update_repo(&s(&t.env, REPO), &t.releaser, &0);
    assert_eq!(
        t.client.try_finalize(&id),
        Err(Ok(ce(Error::ChallengeWindowActive)))
    );
}

// --------------------------------------------------------- unwinding ---

#[test]
fn cancel_refunds_every_funder_exactly() {
    let t = setup();
    let id = open(&t, &t.alice, 1, 100);
    t.client.top_up(&t.bob, &id, &40);
    t.client.top_up(&t.alice, &id, &10);
    t.client.cancel(&id);
    assert_eq!(t.env.auths()[0].0, t.maintainer);
    assert_eq!(t.token.balance(&t.alice), 1_000_000);
    assert_eq!(t.token.balance(&t.bob), 1_000_000);
    assert_eq!(t.token.balance(&t.id), 0);
    assert_eq!(t.client.get_bounty(&id).unwrap().status, Status::Cancelled);
    assert_eq!(t.client.contribution(&id, &t.alice), 0);
    assert_eq!(t.client.try_cancel(&id), Err(Ok(ce(Error::NotOpen))));
}

#[test]
fn cancel_emits_refund_events() {
    let t = setup();
    let id = open(&t, &t.alice, 1, 100);
    t.client.top_up(&t.bob, &id, &40);
    t.client.cancel(&id);
    let ours = t.env.events().all().filter_by_contract(&t.id);
    assert_eq!(
        ours,
        [
            BountyRefunded {
                id,
                funder: t.alice.clone(),
                amount: 100
            }
            .to_xdr(&t.env, &t.id),
            BountyRefunded {
                id,
                funder: t.bob.clone(),
                amount: 40
            }
            .to_xdr(&t.env, &t.id),
            BountyClosed {
                id,
                status: Status::Cancelled
            }
            .to_xdr(&t.env, &t.id),
        ]
    );
}

#[test]
fn cancel_by_non_maintainer_rejected() {
    let t = setup();
    let id = open(&t, &t.alice, 1, 100);
    t.env.mock_auths(&[MockAuth {
        address: &t.alice,
        invoke: &MockAuthInvoke {
            contract: &t.id,
            fn_name: "cancel",
            args: (id,).into_val(&t.env),
            sub_invokes: &[],
        },
    }]);
    assert!(t.client.try_cancel(&id).is_err());
    assert_eq!(t.token.balance(&t.id), 100);
}

#[test]
fn cancel_pending_release() {
    let t = setup_with_challenge(DAY);
    let id = open(&t, &t.alice, 1, 100);
    t.client.release(&id, &4, &one(&t.env, &t.dev));
    t.client.cancel(&id);
    assert_eq!(t.token.balance(&t.alice), 1_000_000);
    assert_eq!(t.token.balance(&t.dev), 0);
}

#[test]
fn refund_after_expiry_is_permissionless() {
    let t = setup();
    let id = open(&t, &t.alice, 1, 100);
    t.client.top_up(&t.bob, &id, &60);
    assert_eq!(
        t.client.try_refund_expired(&id),
        Err(Ok(ce(Error::NotExpired)))
    );
    advance(&t.env, 30 * DAY);
    t.env.set_auths(&[]); // nobody signs
    t.client.refund_expired(&id);
    assert_eq!(t.token.balance(&t.alice), 1_000_000);
    assert_eq!(t.token.balance(&t.bob), 1_000_000);
    assert_eq!(t.client.get_bounty(&id).unwrap().status, Status::Refunded);
    assert_eq!(
        t.client.try_refund_expired(&id),
        Err(Ok(ce(Error::NotOpen)))
    );
}

#[test]
fn extend_expiry() {
    let t = setup();
    let id = open(&t, &t.alice, 1, 100);
    assert_eq!(
        t.client.try_extend(&id, &(START + DAY)),
        Err(Ok(ce(Error::InvalidExpiry)))
    );
    t.client.extend(&id, &(START + 60 * DAY));
    assert_eq!(t.env.auths()[0].0, t.maintainer);
    advance(&t.env, 45 * DAY);
    assert_eq!(
        t.client.try_refund_expired(&id),
        Err(Ok(ce(Error::NotExpired)))
    );
    t.client.top_up(&t.bob, &id, &1);
}

#[test]
fn bounties_are_isolated() {
    let t = setup();
    let a = open(&t, &t.alice, 1, 100);
    let b = open(&t, &t.bob, 2, 200);
    t.client.release(&a, &1, &one(&t.env, &t.dev));
    t.client.cancel(&b);
    assert_eq!(t.token.balance(&t.dev), 100);
    assert_eq!(t.token.balance(&t.bob), 1_000_000);
    assert_eq!(t.token.balance(&t.id), 0);
    assert_eq!(t.client.bounty_count(), 2);
}

#[test]
fn unknown_bounty() {
    let t = setup();
    assert!(t.client.get_bounty(&1).is_none());
    assert_eq!(t.client.try_cancel(&1), Err(Ok(ce(Error::BountyNotFound))));
    assert_eq!(
        t.client.try_finalize(&1),
        Err(Ok(ce(Error::BountyNotFound)))
    );
    assert_eq!(t.client.bounty_for_issue(&s(&t.env, REPO), &1), None);
}

/// Contract functions panic with `Error`; the generated client surfaces it as a host error.
fn ce(e: Error) -> soroban_sdk::Error {
    e.into()
}
