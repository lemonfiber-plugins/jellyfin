//! A password put on an account in place of its own, and what a hold set aside put back.
//!
//! The provider that refuses every password answers a change of one and makes none, so an
//! account under it is moved to the server's own passwords first, switched off in the same
//! write. It stays off until its new password stands, so an account cut off at any step is
//! off or opens with that password alone, and the same reset again finishes it.

use lemonfiber_adapter_kit::guarding::own;
use lemonfiber_ports::http::Method;
use lemonfiber_ports::service::{Failure, HoldAside, Locks};

use super::opening::CLOSED_PROVIDER;
use super::policy::{self, Edit};
use super::{whoever, PolicyResource, UserResource};
use crate::jellyfin::{Family, Jellyfin, SERVICE};
use crate::shape::an_id;

/// The device a new password is proved from.
const PROVING_DEVICE: &str = "lemonfiber-reset";

const ELSEWHERE: &str = "the account is signed in by another service, so its password is not \
     kept at Jellyfin";

const OUR_OWN: &str = "that is the account lemonfiber itself signs in to Jellyfin with";

const NOT_OWED: &str = "the account administers Jellyfin, and nothing was changed";

const NOWHERE: &str =
    "this adapter has nowhere to note an administrator being reset, and nothing was changed";

const NOT_PROVEN: &str = "Jellyfin refused the new password at a sign-in, as it also does \
     outside the hours an account may be used, so the account is switched off";

const STILL_ON: &str = "Jellyfin refused the new password at a sign-in, and the account could \
     not be switched off again";

const NOT_AN_ADMINISTRATOR: &str =
    "the account does not administer Jellyfin, so its limit of wrong passwords stays";

const NO_NUMBER: &str = "an account is locked after one wrong password at the least";

const KEEPS_NO_LOCK: &str = "this release of Jellyfin is not one that locks an account after \
     wrong passwords, as 12 does";

const HELD_CLOSED: &str = "the account is held closed for the moment, and nothing was changed";

const NO_NUMBER_READ: &str = "after how many wrong passwords Jellyfin locks the account does not \
     read, and nothing was changed";

/// The account `id`, as Jellyfin holds it.
pub(super) async fn held(jellyfin: &Jellyfin, id: &str) -> Result<UserResource, Failure> {
    if !an_id(id) {
        return Err(jellyfin.misshapen("an account"));
    }
    let response = jellyfin
        .as_admin(Method::Get, &format!("/Users/{id}"), None)
        .await?;
    jellyfin
        .endpoint()
        .decode(&response, "the account could not be read")
}

/// Give the account `id` `password`, and the administrator's right where it is `owed`.
pub(super) async fn reset(
    jellyfin: &Jellyfin,
    id: &str,
    password: &str,
    owed: bool,
) -> Result<(), Failure> {
    if password.is_empty() {
        return Err(jellyfin.endpoint().refused_itself(super::NO_PASSWORD));
    }
    let account = held(jellyfin, id).await?;
    let policy = account.policy.as_ref();
    if policy.is_some_and(PolicyResource::signed_in_elsewhere) {
        return Err(Family::unsupported(ELSEWHERE));
    }
    if account.name.to_lowercase() == jellyfin.credential()?.username.to_lowercase() {
        return Err(jellyfin.endpoint().refused_itself(OUR_OWN));
    }
    let owes = jellyfin
        .rights
        .as_ref()
        .is_some_and(|rights| rights.owes(id));
    let administers = policy.is_some_and(|policy| policy.administrator);
    if administers && !owed && !owes {
        return Err(jellyfin.endpoint().refused_itself(NOT_OWED));
    }
    jellyfin.untried(id)?;
    if !owed && !owes {
        return given(jellyfin, &account, password).await;
    }
    let Some(rights) = &jellyfin.rights else {
        return Err(jellyfin.endpoint().refused_itself(NOWHERE));
    };
    rights
        .reset(&jellyfin.server, id, &account.name, password)
        .await
}

/// Have `account` open with `password` alone, switched off until it does, and prove it.
pub(super) async fn given(
    jellyfin: &Jellyfin,
    account: &UserResource,
    password: &str,
) -> Result<(), Failure> {
    policy::rewritten(jellyfin, &account.id, &Edit::Shut).await?;
    worded(jellyfin, &account.id, password).await?;
    policy::rewritten(jellyfin, &account.id, &Edit::Open).await?;
    proved(jellyfin, account, password).await
}

/// Set the password of the account `id`, one Jellyfin could hold, which ends every session it has.
pub(super) async fn worded(jellyfin: &Jellyfin, id: &str, password: &str) -> Result<(), Failure> {
    let body = serde_json::json!({ "NewPw": password }).to_string();
    let response = jellyfin
        .as_admin(Method::Post, &format!("/Users/{id}/Password"), Some(body))
        .await?;
    jellyfin.endpoint().expect_success(&response)
}

/// Prove that `password` opens `account`, by a sign-in that is ended again, and switch the
/// account off where it does not.
async fn proved(
    jellyfin: &Jellyfin,
    account: &UserResource,
    password: &str,
) -> Result<(), Failure> {
    let signed = match whoever(jellyfin, &account.name, password, PROVING_DEVICE).await {
        Err(Failure::Closed { .. }) => None,
        signed => signed?,
    };
    let Some(signed) = signed.filter(|signed| signed.id == account.id) else {
        let off = policy::rewritten(jellyfin, &account.id, &Edit::Suspend).await;
        let said = if off.is_ok() { NOT_PROVEN } else { STILL_ON };
        return Err(jellyfin.endpoint().refused_itself(said));
    };
    let leaving = Family::carried(
        &jellyfin.request(Method::Post, "/Sessions/Logout", None),
        &signed.token,
    );
    let response = jellyfin.endpoint().send(&leaving).await?;
    jellyfin.endpoint().expect_success(&response)
}

/// Have Jellyfin lock the account `id`, which it never locks, after `wrong` wrong passwords
/// counted from none.
pub(super) async fn lock_after(jellyfin: &Jellyfin, id: &str, wrong: u32) -> Result<(), Failure> {
    if wrong == 0 {
        return Err(jellyfin.endpoint().refused_itself(NO_NUMBER));
    }
    let release = super::release(jellyfin).await?;
    if release.locking() != super::Locking::Keeps {
        return Err(Family::unsupported(KEEPS_NO_LOCK));
    }
    let account = held(jellyfin, id).await?;
    let policy = account.policy.as_ref();
    if policy.is_some_and(PolicyResource::closed) {
        return Err(jellyfin.endpoint().refused_itself(HELD_CLOSED));
    }
    match policy.and_then(PolicyResource::locks) {
        Some(Locks::After { .. }) => return Ok(()),
        Some(Locks::Never) => {}
        _ => return Err(jellyfin.endpoint().refused_itself(NO_NUMBER_READ)),
    }
    jellyfin.untried(id)?;
    policy::rewritten(jellyfin, id, &Edit::LockAfter(wrong)).await
}

/// Have Jellyfin never lock the account `id`, which administers it, whatever is counted.
pub(super) async fn never_lock(jellyfin: &Jellyfin, id: &str) -> Result<(), Failure> {
    let release = super::release(jellyfin).await?;
    if release.locking() != super::Locking::Keeps {
        return Err(Family::unsupported(KEEPS_NO_LOCK));
    }
    let policy = held(jellyfin, id).await?.policy.unwrap_or_default();
    if !policy.administrator {
        return Err(Failure::Disallowed {
            service: SERVICE.to_owned(),
            detail: own(NOT_AN_ADMINISTRATOR),
        });
    }
    if policy.closed() {
        return Err(jellyfin.endpoint().refused_itself(HELD_CLOSED));
    }
    match policy.wrong_allowed {
        Some(super::NEVER_LOCKED) => return Ok(()),
        Some(_) => {}
        None => return Err(jellyfin.endpoint().refused_itself(NO_NUMBER_READ)),
    }
    jellyfin.untried(id)?;
    policy::rewritten(jellyfin, id, &Edit::NeverLock).await
}

#[derive(serde::Deserialize)]
struct ProviderResource {
    #[serde(rename = "Id", default)]
    id: String,
}

/// Put back what a hold set `aside` of the account `id`, where no password opens it.
pub(super) async fn unhold(
    jellyfin: &Jellyfin,
    id: &str,
    aside: &HoldAside,
) -> Result<(), Failure> {
    let account = held(jellyfin, id).await?;
    let response = jellyfin
        .as_admin(Method::Get, "/Auth/Providers", None)
        .await?;
    let named: Vec<ProviderResource> = jellyfin
        .endpoint()
        .decode(&response, "what signs accounts in could not be read")?;
    let takes_passwords = !aside.provider.eq_ignore_ascii_case(CLOSED_PROVIDER)
        && named.iter().any(|one| one.id == aside.provider);
    if !takes_passwords {
        return Err(jellyfin.endpoint().refused(&format!(
            "{} is nothing Jellyfin names that signs accounts in by a password",
            aside.provider
        )));
    }
    if !account.policy.is_some_and(|policy| policy.closed()) {
        return Ok(());
    }
    jellyfin.untried(id)?;
    policy::rewritten(jellyfin, id, &Edit::Unhold(aside)).await
}
