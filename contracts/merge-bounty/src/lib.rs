#![no_std]
//! # Merge Bounty
//!
//! A Soroban escrow that pays a GitHub issue bounty when the pull request that
//! closes the issue is merged.
//!
//! * A **maintainer** registers a repository (`"owner/name"`) and names a
//!   **releaser** key. The releaser is the Stellar key the repository's GitHub
//!   Action signs with; it lives in the repository's Actions secrets.
//! * Anyone can **fund** a bounty on an issue of a registered repository, and
//!   anyone can **top it up** while it is open. Every contribution is tracked
//!   per funder so refunds are exact.
//! * On merge, the Action calls [`MergeBounty::release`] with the payout
//!   recipients (one contributor, or a basis-point split). Only the repo's
//!   releaser can do that.
//! * Repos can set a **challenge window**: a release first becomes *pending*
//!   and only pays out after the window, during which the maintainer can
//!   **veto** it (for example if the releaser key leaked). A window of `0`
//!   pays immediately.
//! * The maintainer can **cancel** an open bounty (every funder is refunded),
//!   and once a bounty **expires** without a release anyone can trigger the
//!   refund to every funder.
//!
//! The contract has no admin and no upgrade path: nobody, including its
//! deployer, can move escrowed funds except through the rules above.

use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, panic_with_error, token,
    Address, Env, String, Vec,
};

#[cfg(test)]
mod test;

/// Basis points in 100%.
pub const BPS_DENOMINATOR: u32 = 10_000;
/// Cap on distinct funders per bounty, so refund loops stay inside resource limits.
pub const MAX_FUNDERS: u32 = 20;
/// Cap on payout recipients per release.
pub const MAX_RECIPIENTS: u32 = 10;
/// Shortest allowed bounty lifetime, in seconds.
pub const MIN_DURATION_SECS: u64 = 60;
/// Longest allowed bounty lifetime, in seconds (366 days).
pub const MAX_DURATION_SECS: u64 = 366 * 24 * 60 * 60;
/// Longest allowed challenge window, in seconds (14 days).
pub const MAX_CHALLENGE_SECS: u64 = 14 * 24 * 60 * 60;

// Storage TTL management, in ledgers. 17 280 ledgers is a day at 5s ledgers;
// faster ledgers shorten the wall-clock lifetime, so entries are re-bumped on
// every write. Anyone can also extend TTLs off-chain (`stellar contract extend`).
const DAY_IN_LEDGERS: u32 = 17_280;
const PERSISTENT_BUMP: u32 = 90 * DAY_IN_LEDGERS;
const PERSISTENT_THRESHOLD: u32 = PERSISTENT_BUMP - 7 * DAY_IN_LEDGERS;
const INSTANCE_BUMP: u32 = 90 * DAY_IN_LEDGERS;
const INSTANCE_THRESHOLD: u32 = INSTANCE_BUMP - 7 * DAY_IN_LEDGERS;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    RepoAlreadyRegistered = 1,
    RepoNotFound = 2,
    InvalidRepoName = 3,
    BountyNotFound = 4,
    BountyAlreadyOpen = 5,
    InvalidAmount = 6,
    InvalidExpiry = 7,
    NotOpen = 8,
    Expired = 9,
    NotExpired = 10,
    TooManyFunders = 11,
    InvalidPayouts = 12,
    NotPending = 13,
    ChallengeWindowActive = 14,
    InvalidChallengeWindow = 15,
    Overflow = 16,
}

/// A registered repository.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Repo {
    /// Maintainer: can rotate the releaser, cancel, extend and veto.
    pub owner: Address,
    /// Key the repository's GitHub Action signs releases with.
    pub releaser: Address,
    /// Seconds a release waits (and can be vetoed) before paying out. 0 = instant.
    pub challenge_secs: u64,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    Open,
    PendingRelease,
    Released,
    Cancelled,
    Refunded,
}

/// One payout recipient and their share in basis points.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Payout {
    pub to: Address,
    pub bps: u32,
}

/// The release the Action requested: which PR, who gets paid, and when it unlocks.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Release {
    pub pr: u64,
    pub payouts: Vec<Payout>,
    pub unlock_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Bounty {
    pub id: u64,
    pub repo: String,
    pub issue: u64,
    pub token: Address,
    /// Amount currently escrowed (sum of all contributions while open).
    pub total: i128,
    /// Distinct funders, in first-funded order.
    pub funders: Vec<Address>,
    pub created_at: u64,
    pub expires_at: u64,
    pub status: Status,
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    /// Instance: next bounty id.
    NextId,
    /// Persistent: repo name -> Repo.
    Repo(String),
    /// Persistent: bounty id -> Bounty.
    Bounty(u64),
    /// Persistent: (repo, issue) -> id of the latest bounty for that issue.
    Issue(String, u64),
    /// Persistent: (bounty id, funder) -> amount contributed.
    Contribution(u64, Address),
    /// Persistent: bounty id -> the requested (pending or paid) release.
    Release(u64),
}

// ---------------------------------------------------------------- events ---

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RepoRegistered {
    #[topic]
    pub repo: String,
    pub owner: Address,
    pub releaser: Address,
    pub challenge_secs: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RepoUpdated {
    #[topic]
    pub repo: String,
    pub releaser: Address,
    pub challenge_secs: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BountyCreated {
    #[topic]
    pub id: u64,
    #[topic]
    pub repo: String,
    pub issue: u64,
    pub token: Address,
    pub funder: Address,
    pub amount: i128,
    pub expires_at: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BountyFunded {
    #[topic]
    pub id: u64,
    pub funder: Address,
    pub amount: i128,
    pub total: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReleaseRequested {
    #[topic]
    pub id: u64,
    pub pr: u64,
    pub unlock_at: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReleaseVetoed {
    #[topic]
    pub id: u64,
    pub pr: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BountyPaid {
    #[topic]
    pub id: u64,
    #[topic]
    pub to: Address,
    pub amount: i128,
    pub pr: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BountyRefunded {
    #[topic]
    pub id: u64,
    #[topic]
    pub funder: Address,
    pub amount: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BountyClosed {
    #[topic]
    pub id: u64,
    pub status: Status,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BountyExtended {
    #[topic]
    pub id: u64,
    pub expires_at: u64,
}

// -------------------------------------------------------------- contract ---

#[contract]
pub struct MergeBounty;

#[contractimpl]
impl MergeBounty {
    // ---- repositories ----

    /// Register `repo` ("owner/name") with its maintainer and releaser key.
    /// First registration wins; see docs/TRUST_MODEL.md for how the web UI
    /// and Action check that the registrant really controls the GitHub repo.
    pub fn register_repo(
        env: Env,
        owner: Address,
        repo: String,
        releaser: Address,
        challenge_secs: u64,
    ) {
        owner.require_auth();
        validate_repo_name(&env, &repo);
        check_challenge(&env, challenge_secs);
        let key = DataKey::Repo(repo.clone());
        if env.storage().persistent().has(&key) {
            panic_with_error!(&env, Error::RepoAlreadyRegistered);
        }
        let record = Repo {
            owner: owner.clone(),
            releaser: releaser.clone(),
            challenge_secs,
        };
        put_persistent(&env, &key, &record);
        bump_instance(&env);
        RepoRegistered {
            repo,
            owner,
            releaser,
            challenge_secs,
        }
        .publish(&env);
    }

    /// Rotate the releaser key and/or change the challenge window. Maintainer only.
    /// Releases already pending keep the unlock time they were given.
    pub fn update_repo(env: Env, repo: String, releaser: Address, challenge_secs: u64) {
        let mut record = load_repo(&env, &repo);
        record.owner.require_auth();
        check_challenge(&env, challenge_secs);
        record.releaser = releaser.clone();
        record.challenge_secs = challenge_secs;
        put_persistent(&env, &DataKey::Repo(repo.clone()), &record);
        RepoUpdated {
            repo,
            releaser,
            challenge_secs,
        }
        .publish(&env);
    }

    /// Hand the repository to a new maintainer. Both sides must sign.
    pub fn transfer_repo(env: Env, repo: String, new_owner: Address) {
        let mut record = load_repo(&env, &repo);
        record.owner.require_auth();
        new_owner.require_auth();
        record.owner = new_owner;
        let releaser = record.releaser.clone();
        let challenge_secs = record.challenge_secs;
        put_persistent(&env, &DataKey::Repo(repo.clone()), &record);
        RepoUpdated {
            repo,
            releaser,
            challenge_secs,
        }
        .publish(&env);
    }

    // ---- funding ----

    /// Open a bounty on `repo#issue`, escrowing `amount` of `token` from `funder`.
    /// Fails if the issue already has an open bounty: use [`Self::top_up`] instead.
    pub fn create_bounty(
        env: Env,
        funder: Address,
        repo: String,
        issue: u64,
        token: Address,
        amount: i128,
        expires_at: u64,
    ) -> u64 {
        funder.require_auth();
        if amount <= 0 {
            panic_with_error!(&env, Error::InvalidAmount);
        }
        // Repo must be registered.
        load_repo(&env, &repo);
        let now = env.ledger().timestamp();
        if expires_at < now.saturating_add(MIN_DURATION_SECS)
            || expires_at > now.saturating_add(MAX_DURATION_SECS)
        {
            panic_with_error!(&env, Error::InvalidExpiry);
        }
        let issue_key = DataKey::Issue(repo.clone(), issue);
        if let Some(existing) = env.storage().persistent().get::<_, u64>(&issue_key) {
            let b = load_bounty(&env, existing);
            if matches!(b.status, Status::Open | Status::PendingRelease) {
                panic_with_error!(&env, Error::BountyAlreadyOpen);
            }
        }

        let id: u64 = env.storage().instance().get(&DataKey::NextId).unwrap_or(1);
        env.storage().instance().set(&DataKey::NextId, &(id + 1));
        bump_instance(&env);

        let mut funders = Vec::new(&env);
        funders.push_back(funder.clone());
        let bounty = Bounty {
            id,
            repo: repo.clone(),
            issue,
            token: token.clone(),
            total: amount,
            funders,
            created_at: now,
            expires_at,
            status: Status::Open,
        };
        put_persistent(&env, &DataKey::Bounty(id), &bounty);
        put_persistent(&env, &issue_key, &id);
        put_persistent(&env, &DataKey::Contribution(id, funder.clone()), &amount);

        token::Client::new(&env, &token).transfer(&funder, env.current_contract_address(), &amount);

        BountyCreated {
            id,
            repo,
            issue,
            token,
            funder,
            amount,
            expires_at,
        }
        .publish(&env);
        id
    }

    /// Add `amount` to an open, unexpired bounty. Anyone can top up.
    pub fn top_up(env: Env, funder: Address, id: u64, amount: i128) {
        funder.require_auth();
        if amount <= 0 {
            panic_with_error!(&env, Error::InvalidAmount);
        }
        let mut b = load_bounty(&env, id);
        if b.status != Status::Open {
            panic_with_error!(&env, Error::NotOpen);
        }
        if env.ledger().timestamp() >= b.expires_at {
            panic_with_error!(&env, Error::Expired);
        }
        let ckey = DataKey::Contribution(id, funder.clone());
        let prev: i128 = env.storage().persistent().get(&ckey).unwrap_or(0);
        if prev == 0 {
            if b.funders.len() >= MAX_FUNDERS {
                panic_with_error!(&env, Error::TooManyFunders);
            }
            b.funders.push_back(funder.clone());
        }
        let new_contrib = checked_add(&env, prev, amount);
        b.total = checked_add(&env, b.total, amount);
        put_persistent(&env, &ckey, &new_contrib);
        put_persistent(&env, &DataKey::Bounty(id), &b);

        token::Client::new(&env, &b.token).transfer(
            &funder,
            env.current_contract_address(),
            &amount,
        );

        BountyFunded {
            id,
            funder,
            amount,
            total: b.total,
        }
        .publish(&env);
    }

    // ---- release ----

    /// Called by the repository's releaser (the GitHub Action) when `pr` is
    /// merged and closes the bounty's issue. `payouts` must sum to 10 000 bps.
    /// Pays immediately when the repo's challenge window is 0, otherwise the
    /// release becomes pending until [`Self::finalize`].
    pub fn release(env: Env, id: u64, pr: u64, payouts: Vec<Payout>) {
        let mut b = load_bounty(&env, id);
        let repo = load_repo(&env, &b.repo);
        repo.releaser.require_auth();
        if b.status != Status::Open {
            panic_with_error!(&env, Error::NotOpen);
        }
        validate_payouts(&env, &payouts);

        let unlock_at = env.ledger().timestamp().saturating_add(repo.challenge_secs);
        let release = Release {
            pr,
            payouts,
            unlock_at,
        };
        put_persistent(&env, &DataKey::Release(id), &release);
        ReleaseRequested { id, pr, unlock_at }.publish(&env);

        if repo.challenge_secs == 0 {
            pay_out(&env, &mut b, &release);
        } else {
            b.status = Status::PendingRelease;
            put_persistent(&env, &DataKey::Bounty(id), &b);
        }
    }

    /// Pay out a pending release once its challenge window has passed. Anyone can call.
    pub fn finalize(env: Env, id: u64) {
        let mut b = load_bounty(&env, id);
        if b.status != Status::PendingRelease {
            panic_with_error!(&env, Error::NotPending);
        }
        let release = load_release(&env, id);
        if env.ledger().timestamp() < release.unlock_at {
            panic_with_error!(&env, Error::ChallengeWindowActive);
        }
        pay_out(&env, &mut b, &release);
    }

    /// Maintainer rejects a pending release (wrong recipient, leaked releaser key, ...).
    /// The bounty goes back to open.
    pub fn veto(env: Env, id: u64) {
        let mut b = load_bounty(&env, id);
        load_repo(&env, &b.repo).owner.require_auth();
        if b.status != Status::PendingRelease {
            panic_with_error!(&env, Error::NotPending);
        }
        let pr = load_release(&env, id).pr;
        b.status = Status::Open;
        env.storage().persistent().remove(&DataKey::Release(id));
        put_persistent(&env, &DataKey::Bounty(id), &b);
        ReleaseVetoed { id, pr }.publish(&env);
    }

    // ---- unwinding ----

    /// Maintainer cancels an open or pending bounty. Every funder gets back exactly
    /// what they put in.
    pub fn cancel(env: Env, id: u64) {
        let mut b = load_bounty(&env, id);
        load_repo(&env, &b.repo).owner.require_auth();
        if !matches!(b.status, Status::Open | Status::PendingRelease) {
            panic_with_error!(&env, Error::NotOpen);
        }
        refund_all(&env, &mut b, Status::Cancelled);
    }

    /// After expiry, refund every funder of a bounty that was never released.
    /// Permissionless, so funders never depend on the maintainer to get money back.
    pub fn refund_expired(env: Env, id: u64) {
        let mut b = load_bounty(&env, id);
        if b.status != Status::Open {
            panic_with_error!(&env, Error::NotOpen);
        }
        if env.ledger().timestamp() < b.expires_at {
            panic_with_error!(&env, Error::NotExpired);
        }
        refund_all(&env, &mut b, Status::Refunded);
    }

    /// Maintainer pushes the expiry of an open bounty later.
    pub fn extend(env: Env, id: u64, expires_at: u64) {
        let mut b = load_bounty(&env, id);
        load_repo(&env, &b.repo).owner.require_auth();
        if b.status != Status::Open {
            panic_with_error!(&env, Error::NotOpen);
        }
        let now = env.ledger().timestamp();
        if expires_at <= b.expires_at || expires_at > now.saturating_add(MAX_DURATION_SECS) {
            panic_with_error!(&env, Error::InvalidExpiry);
        }
        b.expires_at = expires_at;
        put_persistent(&env, &DataKey::Bounty(id), &b);
        BountyExtended { id, expires_at }.publish(&env);
    }

    // ---- views ----

    pub fn get_repo(env: Env, repo: String) -> Option<Repo> {
        env.storage().persistent().get(&DataKey::Repo(repo))
    }

    pub fn get_bounty(env: Env, id: u64) -> Option<Bounty> {
        env.storage().persistent().get(&DataKey::Bounty(id))
    }

    /// The release requested for a bounty: pending, or paid once status is `Released`.
    pub fn get_release(env: Env, id: u64) -> Option<Release> {
        env.storage().persistent().get(&DataKey::Release(id))
    }

    /// Latest bounty id for `repo#issue` (open or closed), if any.
    pub fn bounty_for_issue(env: Env, repo: String, issue: u64) -> Option<u64> {
        env.storage().persistent().get(&DataKey::Issue(repo, issue))
    }

    pub fn contribution(env: Env, id: u64, funder: Address) -> i128 {
        env.storage()
            .persistent()
            .get(&DataKey::Contribution(id, funder))
            .unwrap_or(0)
    }

    /// Number of bounties ever created (ids run 1..=count).
    pub fn bounty_count(env: Env) -> u64 {
        env.storage()
            .instance()
            .get::<_, u64>(&DataKey::NextId)
            .unwrap_or(1)
            - 1
    }
}

// --------------------------------------------------------------- helpers ---

fn put_persistent<V: soroban_sdk::IntoVal<Env, soroban_sdk::Val>>(
    env: &Env,
    key: &DataKey,
    val: &V,
) {
    let st = env.storage().persistent();
    st.set(key, val);
    st.extend_ttl(key, PERSISTENT_THRESHOLD, PERSISTENT_BUMP);
}

fn bump_instance(env: &Env) {
    env.storage()
        .instance()
        .extend_ttl(INSTANCE_THRESHOLD, INSTANCE_BUMP);
}

fn load_repo(env: &Env, repo: &String) -> Repo {
    env.storage()
        .persistent()
        .get(&DataKey::Repo(repo.clone()))
        .unwrap_or_else(|| panic_with_error!(env, Error::RepoNotFound))
}

fn load_bounty(env: &Env, id: u64) -> Bounty {
    env.storage()
        .persistent()
        .get(&DataKey::Bounty(id))
        .unwrap_or_else(|| panic_with_error!(env, Error::BountyNotFound))
}

fn load_release(env: &Env, id: u64) -> Release {
    env.storage()
        .persistent()
        .get(&DataKey::Release(id))
        .unwrap_or_else(|| panic_with_error!(env, Error::NotPending))
}

fn checked_add(env: &Env, a: i128, b: i128) -> i128 {
    a.checked_add(b)
        .unwrap_or_else(|| panic_with_error!(env, Error::Overflow))
}

fn check_challenge(env: &Env, secs: u64) {
    if secs > MAX_CHALLENGE_SECS {
        panic_with_error!(env, Error::InvalidChallengeWindow);
    }
}

/// GitHub "owner/name": 3..=100 bytes, exactly one '/', neither side empty,
/// only [A-Za-z0-9._-]. Names are case-insensitive on GitHub, so we require
/// lowercase to stop "Foo/Bar" and "foo/bar" from becoming two registrations.
fn validate_repo_name(env: &Env, repo: &String) {
    let len = repo.len() as usize;
    if !(3..=100).contains(&len) {
        panic_with_error!(env, Error::InvalidRepoName);
    }
    let mut buf = [0u8; 100];
    repo.copy_into_slice(&mut buf[..len]);
    let bytes = &buf[..len];
    let mut slash_at: Option<usize> = None;
    for (i, c) in bytes.iter().enumerate() {
        match c {
            b'/' => {
                if slash_at.is_some() {
                    panic_with_error!(env, Error::InvalidRepoName);
                }
                slash_at = Some(i);
            }
            b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-' => {}
            _ => panic_with_error!(env, Error::InvalidRepoName),
        }
    }
    match slash_at {
        Some(i) if i > 0 && i < len - 1 => {}
        _ => panic_with_error!(env, Error::InvalidRepoName),
    }
}

fn validate_payouts(env: &Env, payouts: &Vec<Payout>) {
    let n = payouts.len();
    if n == 0 || n > MAX_RECIPIENTS {
        panic_with_error!(env, Error::InvalidPayouts);
    }
    let me = env.current_contract_address();
    let mut sum: u32 = 0;
    for i in 0..n {
        let p = payouts.get_unchecked(i);
        if p.bps == 0 || p.to == me {
            panic_with_error!(env, Error::InvalidPayouts);
        }
        for j in 0..i {
            if payouts.get_unchecked(j).to == p.to {
                panic_with_error!(env, Error::InvalidPayouts);
            }
        }
        sum = sum.saturating_add(p.bps);
    }
    if sum != BPS_DENOMINATOR {
        panic_with_error!(env, Error::InvalidPayouts);
    }
}

/// Split `b.total` by the release's payouts. Integer rounding dust goes to the
/// last recipient, so the escrow always empties exactly.
fn pay_out(env: &Env, b: &mut Bounty, release: &Release) {
    let total = b.total;
    // Effects before interactions.
    b.status = Status::Released;
    put_persistent(env, &DataKey::Bounty(b.id), b);

    let tok = token::Client::new(env, &b.token);
    let me = env.current_contract_address();
    let n = release.payouts.len();
    let mut paid: i128 = 0;
    for i in 0..n {
        let p = release.payouts.get_unchecked(i);
        let amount = if i == n - 1 {
            total - paid
        } else {
            total
                .checked_mul(p.bps as i128)
                .unwrap_or_else(|| panic_with_error!(env, Error::Overflow))
                / BPS_DENOMINATOR as i128
        };
        paid += amount;
        if amount > 0 {
            tok.transfer(&me, &p.to, &amount);
        }
        BountyPaid {
            id: b.id,
            to: p.to.clone(),
            amount,
            pr: release.pr,
        }
        .publish(env);
    }
    BountyClosed {
        id: b.id,
        status: Status::Released,
    }
    .publish(env);
}

fn refund_all(env: &Env, b: &mut Bounty, final_status: Status) {
    b.status = final_status;
    env.storage().persistent().remove(&DataKey::Release(b.id));
    put_persistent(env, &DataKey::Bounty(b.id), b);

    let tok = token::Client::new(env, &b.token);
    let me = env.current_contract_address();
    for funder in b.funders.iter() {
        let ckey = DataKey::Contribution(b.id, funder.clone());
        let amount: i128 = env.storage().persistent().get(&ckey).unwrap_or(0);
        if amount > 0 {
            env.storage().persistent().set(&ckey, &0i128);
            tok.transfer(&me, &funder, &amount);
            BountyRefunded {
                id: b.id,
                funder: funder.clone(),
                amount,
            }
            .publish(env);
        }
    }
    BountyClosed {
        id: b.id,
        status: final_status,
    }
    .publish(env);
}
