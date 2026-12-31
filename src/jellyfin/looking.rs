//! The one place Jellyfin is asked to look over its libraries, and where it is told whether
//! a look it was asked for began.
//!
//! Jellyfin 12.4 drops the look a new library asks for while one is running, and a look that
//! is running has listed the libraries already. Adding a library while one runs is answered
//! only once that one is over. So a running look is stopped before a library is added, and
//! one look is asked for after the last. Whether a library was looked over is read from
//! Jellyfin's own times: when the last look began, against when the library was made.

use std::time::Duration;

use lemonfiber_adapter_kit::endpoint::form_encoded;
use lemonfiber_ports::http::Method;
use lemonfiber_ports::service::Failure;
use serde::Deserialize;

use super::Jellyfin;

const TASKS: &str = "/ScheduledTasks";

const RUNNING: &str = "/ScheduledTasks/Running/";

const LOOK: &str = "/Library/Refresh";

const LOOKING_KEY: &str = "RefreshLibrary";

const COMPLETED: &str = "Completed";

/// How long passes between two questions about a look.
const BETWEEN: Duration = Duration::from_millis(250);

/// How often a look is asked about before Jellyfin counts as busy.
const ASKS: usize = 40;

/// What is said where a look does not begin.
const BUSY: &str = "Jellyfin is still busy; films and series that are already there show up later";

/// A moment as Jellyfin writes it, in UTC.
///
/// Jellyfin leaves the zeros at the end of a fraction out, which orders as text once the
/// zone is off.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Moment(String);

impl Moment {
    pub(super) fn read(written: &str) -> Self {
        Self(written.trim_end_matches('Z').to_owned())
    }
}

/// What Jellyfin is doing about its look over the libraries.
#[derive(Deserialize, PartialEq, Eq, Clone, Copy)]
enum Doing {
    Idle,
    Cancelling,
    Running,
}

#[derive(Deserialize)]
struct Task {
    #[serde(rename = "Id")]
    id: String,
    #[serde(rename = "Key", default)]
    key: String,
    #[serde(rename = "State")]
    doing: Doing,
    #[serde(rename = "LastExecutionResult")]
    last: Option<Ran>,
}

/// The last look that ended.
#[derive(Deserialize)]
struct Ran {
    #[serde(rename = "StartTimeUtc", default)]
    began: String,
    #[serde(rename = "Status", default)]
    status: String,
}

impl Task {
    /// When the last look that ended began, before any moment where none ended.
    fn began(&self) -> Moment {
        self.last
            .as_ref()
            .map_or_else(Moment::default, |ran| Moment::read(&ran.began))
    }

    /// Whether a look that ran to its end began after `made`.
    fn covers(&self, made: &Moment) -> bool {
        self.last
            .as_ref()
            .is_some_and(|ran| ran.status == COMPLETED && Moment::read(&ran.began) > *made)
    }
}

#[derive(Deserialize)]
struct Dated {
    #[serde(rename = "Items", default)]
    items: Vec<Made>,
}

#[derive(Deserialize)]
struct Made {
    #[serde(rename = "DateCreated")]
    at: String,
}

impl Jellyfin {
    /// The look over every library, as Jellyfin lists it among its tasks.
    async fn look(&self) -> Result<Task, Failure> {
        let response = self.as_admin(Method::Get, TASKS, None).await?;
        let tasks: Vec<Task> = self
            .endpoint()
            .decode(&response, "what Jellyfin is doing could not be read")?;
        tasks
            .into_iter()
            .find(|task| task.key == LOOKING_KEY)
            .ok_or_else(|| {
                self.endpoint()
                    .refused_itself("Jellyfin names no task that looks over its libraries")
            })
    }

    /// The look, once `settled` holds of it, or that Jellyfin is still busy.
    async fn look_once(&self, settled: impl Fn(&Task) -> bool + Send) -> Result<Task, Failure> {
        for _ in 0..ASKS {
            let look = self.look().await?;
            if settled(&look) {
                return Ok(look);
            }
            tokio::time::sleep(BETWEEN).await;
        }
        Err(self.endpoint().refused_itself(BUSY))
    }

    /// Stop the look that is running, where one is. What it had yet to do is done by the
    /// next one, so [`Self::looked_over`] is asked for afterwards.
    pub(super) async fn stand_still(&self) -> Result<(), Failure> {
        let look = self.look().await?;
        if look.doing == Doing::Idle {
            return Ok(());
        }
        let running = format!("{RUNNING}{}", look.id);
        self.as_admin(Method::Delete, &running, None).await?;
        self.look_once(|look| look.doing == Doing::Idle)
            .await
            .map(|_| ())
    }

    /// Ask for a look over every library, and answer once Jellyfin itself says one that
    /// began after `made` runs or ran.
    pub(super) async fn looked_over(&self, made: &Moment) -> Result<(), Failure> {
        let after = self.look().await?.began().max(made.clone());
        let response = self.as_admin(Method::Post, LOOK, None).await?;
        self.endpoint().expect_success(&response)?;
        self.look_once(|look| look.doing == Doing::Running || look.began() > after)
            .await?;
        self.set_covered(made.clone());
        Ok(())
    }

    /// Ask for a look where no look covers the libraries `ids`, of which the newest is the
    /// one that counts. One that runs is left to it where this adapter had it begin after
    /// that library was made, and is begun again where it did not.
    pub(super) async fn looked_over_since(&self, ids: &[&str]) -> Result<(), Failure> {
        let made = self.newest(ids).await?;
        let look = self.look().await?;
        let running = look.doing != Doing::Idle;
        if look.covers(&made) || (running && self.covered() >= Some(made.clone())) {
            return Ok(());
        }
        self.looked_over(&made).await
    }

    /// When the newest of the libraries `ids` was made.
    async fn newest(&self, ids: &[&str]) -> Result<Moment, Failure> {
        let asked = form_encoded(&[("Ids", ids.join(",").as_str()), ("Fields", "DateCreated")]);
        let response = self
            .as_admin(Method::Get, &format!("/Items?{asked}"), None)
            .await?;
        let dated: Dated = self.endpoint().decode(
            &response,
            "when Jellyfin's libraries were made could not be read",
        )?;
        dated
            .items
            .iter()
            .map(|one| Moment::read(&one.at))
            .max()
            .ok_or_else(|| {
                self.endpoint()
                    .refused_itself("Jellyfin does not say when its libraries were made")
            })
    }
}

#[cfg(test)]
mod tests {
    use super::Moment;

    #[test]
    fn moments_are_ordered_whatever_their_fraction_leaves_out() {
        let ordered = [
            "",
            "2026-12-29T02:01:02Z",
            "2026-12-29T02:01:02.128874Z",
            "2026-12-29T02:01:02.1288741Z",
            "2026-12-29T02:01:03Z",
        ]
        .map(Moment::read);
        assert!(ordered.is_sorted());
        assert!(ordered.windows(2).all(|two| two.first() != two.last()));
    }
}
