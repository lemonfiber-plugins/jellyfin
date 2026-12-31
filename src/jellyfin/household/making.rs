//! Making the account of somebody invited, with a bound on the wrong passwords it allows.
//!
//! Jellyfin makes an account switched on, without a password for a moment and with any
//! number of wrong ones allowed. So it is switched off in the write that bounds it, which ends
//! every session it has, and switched on again only where nobody was ever signed in to it.

use adapter_kit_jellyfin::clock;
use adapter_kit_jellyfin::inviting::Making;
use adapter_kit_jellyfin::log;
use adapter_kit_jellyfin::recounting::Activity;
use async_trait::async_trait;
use lemonfiber_ports::http::Method;
use lemonfiber_ports::service::{Failure, Household as _, Member};
use lemonfiber_ports::Instant;

use super::policy::{self, Edit};
use super::{resetting, UserResource, ACCOUNT_MADE};
use crate::jellyfin::Jellyfin;

const SIGNED_IN_TO: &str = "somebody signed in to the account while it was being made, so it was \
     not switched on";

/// Make the account `name` without a password, or leave none.
pub(super) async fn offered(jellyfin: &Jellyfin, name: &str) -> Result<Member, Failure> {
    let made = made(jellyfin, serde_json::json!({ "Name": name })).await?;
    let Err(why) = bounded(jellyfin, &made.id).await else {
        return Ok(made);
    };
    Err(match jellyfin.withdraw(&made.id).await {
        Ok(()) => why,
        Err(still) => jellyfin.endpoint().refused(&format!(
            "{why}; the account made for {name} is still there, so remove it at Jellyfin: {still}"
        )),
    })
}

/// Have the account `id`, just made, bound the wrong passwords it allows, switched off until
/// it does and is known to have been signed in to by nobody.
async fn bounded(jellyfin: &Jellyfin, id: &str) -> Result<(), Failure> {
    policy::rewritten(jellyfin, id, &Edit::Bound).await?;
    if resetting::held(jellyfin, id)
        .await?
        .member()
        .last_seen
        .is_some()
    {
        return Err(jellyfin.endpoint().refused(SIGNED_IN_TO));
    }
    policy::rewritten(jellyfin, id, &Edit::Open).await
}

#[async_trait]
impl Making for Jellyfin {
    fn service(&self) -> &'static str {
        crate::jellyfin::SERVICE
    }

    async fn accounts(&self) -> Result<Vec<Member>, Failure> {
        self.household().await
    }

    async fn clock(&self) -> Result<Option<Instant>, Failure> {
        clock::now(&self.server).await
    }

    async fn made_at(&self, id: &str, since: Instant) -> Result<Option<Instant>, Failure> {
        let recorded = log::since(&self.server, since).await?;
        Ok(recorded
            .entries
            .iter()
            .find(|entry| entry.kind == ACCOUNT_MADE && entry.user.as_deref() == Some(id))
            .and_then(Activity::at))
    }

    async fn taken_up(&self, id: &str, password: &str) -> Result<(), Failure> {
        policy::rewritten(self, id, &Edit::Bound).await?;
        resetting::given(self, id, password).await
    }

    async fn made(&self, name: &str, password: &str) -> Result<Member, Failure> {
        made(
            self,
            serde_json::json!({ "Name": name, "Password": password }),
        )
        .await
    }

    async fn finished(&self, id: &str, _password: &str) -> Result<(), Failure> {
        bounded(self, id).await
    }

    async fn taken_away(&self, id: &str) -> Result<(), Failure> {
        self.withdraw(id).await
    }

    async fn switched_off(&self, id: &str) -> Result<(), Failure> {
        self.suspend(id).await
    }
}

/// The account Jellyfin makes where it is asked for `asked`.
async fn made(jellyfin: &Jellyfin, asked: serde_json::Value) -> Result<Member, Failure> {
    let response = jellyfin
        .as_admin(Method::Post, "/Users/New", Some(asked.to_string()))
        .await?;
    let made: UserResource = jellyfin
        .endpoint()
        .decode(&response, "the account could not be read back")?;
    Ok(made.member())
}
