use super::super::Jellyfin;
use adapter_kit_jellyfin::standing::Policy;
use lemonfiber_ports::service::{Allowed, Failure, HoldAside, Unrated};

const EVERY_LIBRARY: &str = "EnableAllFolders";

const CHOSEN_LIBRARIES: &str = "EnabledFolders";

const AGE_LIMIT: &str = "MaxParentalRating";

const UNRATED_KINDS: [&str; 9] = [
    "Movie",
    "Trailer",
    "Series",
    "Music",
    "Book",
    "LiveTvChannel",
    "LiveTvProgram",
    "ChannelContent",
    "Other",
];

const UNRATED: &str = "BlockUnratedItems";

/// What of an account moves by itself while it is changed: its count of wrong passwords.
const MOVING: [&str; 1] = [WRONG_SO_FAR];

pub(super) enum Edit<'a> {
    /// What the operator chose it may watch.
    Allow(&'a Allowed),
    /// Switched on, its wrong passwords forgotten, bounded from here on, and narrowed to
    /// what was chosen.
    Claimable(&'a Allowed),
    /// Switched off, and kept, its wrong passwords forgotten: no administrator any more
    /// first, where it was one.
    Suspend,
    /// Signed in by the server's own passwords, and switched off in the same write.
    Shut,
    /// Switched on, its wrong passwords forgotten.
    Open,
    /// Locked after so many wrong passwords counted from none, where it is neither locked
    /// after a number already nor held closed.
    LockAfter(u32),
    /// Never locked for wrong passwords, and those counted forgotten, where it still
    /// administers the server.
    NeverLock,
    /// What a hold set aside put back, its wrong passwords forgotten.
    Unhold(&'a HoldAside),
}

pub(super) async fn rewritten(
    jellyfin: &Jellyfin,
    id: &str,
    edit: &Edit<'_>,
) -> Result<(), Failure> {
    if !crate::shape::an_id(id) {
        return Err(jellyfin.misshapen("an account"));
    }
    let mut policy = jellyfin.policy(id).await?;
    let administered = matches!(edit, Edit::Suspend)
        && policy.get(ADMINISTRATOR) == Some(&serde_json::Value::Bool(true));
    if administered {
        policy.insert(ADMINISTRATOR.to_owned(), false.into());
        if let Some(refusal) = jellyfin.stood(id, &policy, &MOVING).await? {
            if refusal.status == KEPT {
                return Err(jellyfin.endpoint().refused_itself(STILL_ADMINISTERS));
            }
            return jellyfin.endpoint().expect_success(&refusal);
        }
    }
    edited(&mut policy, edit);

    let done = jellyfin
        .stood(id, &policy, &MOVING)
        .await
        .and_then(|refusal| match refusal {
            Some(refusal) => jellyfin.endpoint().expect_success(&refusal),
            None => Ok(()),
        });
    done.map_err(|why| {
        if administered {
            jellyfin.endpoint().refused_after(STILL_ON, &why)
        } else {
            why
        }
    })
}

fn edited(policy: &mut Policy, edit: &Edit<'_>) {
    match edit {
        Edit::Allow(allowed) => narrowed(policy, allowed),
        Edit::Claimable(allowed) => {
            narrowed(policy, allowed);
            policy.insert(DISABLED.to_owned(), false.into());
            policy.insert(WRONG_SO_FAR.to_owned(), 0.into());
            policy.insert(WRONG_BEFORE_LOCKOUT.to_owned(), WRONG_ALLOWED.into());
        }
        Edit::Suspend => {
            policy.insert(DISABLED.to_owned(), true.into());
            policy.insert(WRONG_SO_FAR.to_owned(), 0.into());
        }
        Edit::Shut => {
            policy.insert(PROVIDER.to_owned(), super::OWN_PROVIDER.into());
            policy.insert(DISABLED.to_owned(), true.into());
        }
        Edit::Open => {
            policy.insert(DISABLED.to_owned(), false.into());
            policy.insert(WRONG_SO_FAR.to_owned(), 0.into());
        }
        Edit::LockAfter(wrong) => {
            let named = policy.get(WRONG_BEFORE_LOCKOUT);
            let is_never = named.and_then(serde_json::Value::as_i64) == Some(super::NEVER_LOCKED);
            let provider = policy.get(PROVIDER).and_then(serde_json::Value::as_str);
            let is_closed = provider
                .is_some_and(|named| named.eq_ignore_ascii_case(super::opening::CLOSED_PROVIDER));
            if is_never && !is_closed {
                policy.insert(WRONG_BEFORE_LOCKOUT.to_owned(), (*wrong).into());
                policy.insert(WRONG_SO_FAR.to_owned(), 0.into());
            }
        }
        Edit::NeverLock => {
            if policy.get(ADMINISTRATOR) == Some(&true.into()) {
                policy.insert(WRONG_BEFORE_LOCKOUT.to_owned(), super::NEVER_LOCKED.into());
                policy.insert(WRONG_SO_FAR.to_owned(), 0.into());
            }
        }
        Edit::Unhold(aside) => {
            policy.insert(PROVIDER.to_owned(), aside.provider.clone().into());
            policy.insert(WRONG_BEFORE_LOCKOUT.to_owned(), aside.allowed.into());
            policy.insert(WRONG_SO_FAR.to_owned(), 0.into());
        }
    }
}

fn narrowed(policy: &mut Policy, allowed: &Allowed) {
    if let Some(libraries) = &allowed.libraries {
        policy.insert(EVERY_LIBRARY.to_owned(), false.into());
        policy.insert(CHOSEN_LIBRARIES.to_owned(), libraries.clone().into());
    }
    if let Some(limit) = allowed.age_limit {
        policy.insert(AGE_LIMIT.to_owned(), limit.into());
    }
    if let Some(unrated) = allowed.unrated {
        let kinds = match unrated {
            Unrated::HeldBack => UNRATED_KINDS.to_vec(),
            Unrated::LetThrough => Vec::new(),
        };
        policy.insert(UNRATED.to_owned(), kinds.into());
    }
}

const ADMINISTRATOR: &str = "IsAdministrator";

/// What Jellyfin answers where the role is asked of the only account that has it.
const KEPT: u16 = 403;

const STILL_ADMINISTERS: &str = "the account administers Jellyfin and is still switched on: \
     Jellyfin did not let the role be taken from it, as it does not from the only account \
     that has it";

const STILL_ON: &str = "the account administers Jellyfin no more and is still switched on, so \
     ask again";

const DISABLED: &str = "IsDisabled";

const PROVIDER: &str = "AuthenticationProviderId";

const WRONG_SO_FAR: &str = "InvalidLoginAttemptCount";

const WRONG_BEFORE_LOCKOUT: &str = "LoginAttemptsBeforeLockout";

const WRONG_ALLOWED: i64 = 5;
