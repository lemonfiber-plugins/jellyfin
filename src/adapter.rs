//! What this adapter says it is, and the kit that serves its contracts.

use std::path::Path;
use std::sync::Arc;

use lemonfiber_adapter_kit::exporting::{self, Reading};
use lemonfiber_adapter_kit::recounting::{History, Recounter};
use lemonfiber_adapter_kit::{Kit, Readiness};
use lemonfiber_contract::adapter::{About, Release, Statement};
use lemonfiber_contract::capabilities::{identity, media};
use lemonfiber_contract::Spoken;
use lemonfiber_ports::narration::Narrator;

use crate::jellyfin::{household, serving, Happenings, Jellyfin, Metering, SERVICE};

/// Where Jellyfin answers, by its service id and the port it listens on.
pub const ADDRESS: &str = "http://jellyfin:8096";

/// Where Jellyfin reaches the adapter, by its service id and the port it listens on.
pub const REACHED_AT: &str = "http://jellyfin-adapter:8080";

/// The upstream this adapter fronts, as its project names itself.
pub const UPSTREAM: &str = "Jellyfin";

include!(concat!(env!("OUT_DIR"), "/fronted.rs"));

/// The minor of `media.serve` this adapter knows every operation and field up to.
const MEDIA_SERVE_MINOR: u32 = 10;

/// The minor of `identity.source` this adapter knows every operation and field up to.
const IDENTITY_SOURCE_MINOR: u32 = 4;

/// Each contract this adapter speaks, without the operations it refuses whatever is asked.
const SPEAKS: &[Spoken] = &[
    media::serve::speaking(MEDIA_SERVE_MINOR).without(serving::WITHHELD),
    identity::source::speaking(IDENTITY_SOURCE_MINOR).without(household::WITHHELD),
];

/// What this adapter states of itself: what it speaks and offers, and the release it supports.
fn statement() -> Statement {
    Statement {
        speaks: SPEAKS,
        upstream: UPSTREAM,
        releases: vec![Release {
            version: RELEASE.to_owned(),
            digest: DIGEST.to_owned(),
        }],
    }
}

/// What this adapter says it is.
#[must_use]
pub fn about() -> About {
    statement().about()
}

/// Both contracts, served from `jellyfin` under `key`, ready while Jellyfin answers.
#[must_use]
pub fn kit(key: String, jellyfin: Arc<Jellyfin>) -> Kit {
    answering(Kit::new(key, statement()), jellyfin)
}

/// Both contracts, served from `jellyfin` under `key`, telling the core what happened
/// with its cursor kept beneath `configuration` and what it says said to `narrator`,
/// and pushed to by Jellyfin at [`REACHED_AT`] where its Webhook plugin is installed.
#[must_use]
pub fn recounting_kit(
    key: String,
    jellyfin: Arc<Jellyfin>,
    configuration: &Path,
    narrator: Arc<dyn Narrator>,
) -> Kit {
    let happenings = Arc::new(Happenings(Arc::downgrade(&jellyfin)));
    let recounter = Recounter::new(
        SERVICE,
        configuration,
        Arc::clone(&happenings) as Arc<dyn History>,
        narrator,
    )
    .pushed_through(happenings, REACHED_AT);
    jellyfin.recounted_by(recounter.clone());
    answering(Kit::new(key, statement()).recounted_by(recounter), jellyfin)
}

/// `kit` ready while Jellyfin answers, serving both contracts from `jellyfin` beside what
/// is counted from it.
fn answering(kit: Kit, jellyfin: Arc<Jellyfin>) -> Kit {
    let asked = Arc::clone(&jellyfin);
    let ready: Readiness = Arc::new(move || {
        let asked = Arc::clone(&asked);
        Box::pin(async move { asked.answers().await })
    });
    let metering = Arc::new(Metering::of(Arc::clone(&jellyfin)));
    let metrics: Reading = Arc::new(move || {
        let metering = Arc::clone(&metering);
        Box::pin(async move { metering.page().await })
    });
    kit.ready_when(ready)
        .answering(exporting::page(metrics))
        .serving(media::serve::served(Arc::clone(&jellyfin)))
        .serving(identity::source::served(jellyfin))
}

#[cfg(test)]
mod tests;
