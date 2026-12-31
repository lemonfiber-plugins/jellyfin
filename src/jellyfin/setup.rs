use async_trait::async_trait;
use serde::Deserialize;

use super::replacing::{self, left};
use super::{Jellyfin, SERVICE};
use crate::credential::Credential;
use adapter_kit_jellyfin::client::SETUP_DEVICE;
use lemonfiber_ports::http::Method;
use lemonfiber_ports::service::{Failure, MediaServer};

/// How Jellyfin refuses a first account where it holds one with a password already.
const HELD_ALREADY: u16 = 403;

/// What Jellyfin tells anybody of itself. What answers in its place while it starts says
/// nothing under this name of whether its first run is done.
#[derive(Deserialize)]
struct PublicInfo {
    #[serde(rename = "StartupWizardCompleted")]
    startup_wizard_completed: Option<bool>,
}

#[async_trait]
impl MediaServer for Jellyfin {
    async fn startup_completed(&self) -> Result<bool, Failure> {
        let response = self
            .endpoint()
            .send(&self.request(Method::Get, "/System/Info/Public", None))
            .await?;
        let info: PublicInfo = self
            .endpoint()
            .decode(&response, "the public system info could not be read")?;
        info.startup_wizard_completed
            .ok_or_else(|| Failure::Unavailable {
                service: SERVICE.to_owned(),
            })
    }

    async fn replace_admin_password(&self, replacement: &str) -> Result<(), Failure> {
        replacing::replaced(self, replacement).await
    }

    async fn create_admin(&self, name: &str, password: &str) -> Result<(), Failure> {
        let waiting = self
            .endpoint()
            .send(&self.request(Method::Get, "/Startup/User", None))
            .await?;
        self.endpoint().expect_success(&waiting)?;

        let body = serde_json::json!({ "Name": name, "Password": password }).to_string();
        let created = self
            .endpoint()
            .send(&self.request(Method::Post, "/Startup/User", Some(body)))
            .await?;
        if created.status == HELD_ALREADY {
            opened_by(self, name, password).await?;
        } else {
            self.endpoint().expect_success(&created)?;
            self.server.given(&Credential {
                username: name.to_owned(),
                password: password.to_owned(),
            });
        }

        let completed = self
            .endpoint()
            .send(&self.request(Method::Post, "/Startup/Complete", None))
            .await?;
        self.endpoint().expect_success(&completed)
    }
}

/// Whether the first account Jellyfin holds is `name`, opened by `password`, as a first run
/// that was cut off before its last step leaves it.
async fn opened_by(jellyfin: &Jellyfin, name: &str, password: &str) -> Result<(), Failure> {
    let ours = Credential {
        username: name.to_owned(),
        password: password.to_owned(),
    };
    jellyfin.server.ask_again(&ours);
    match jellyfin.server.signed_in(&ours, SETUP_DEVICE).await {
        Ok(session) => {
            left(jellyfin, &session).await;
            Ok(())
        }
        Err(why) if why.is_unauthorised() => Err(jellyfin.endpoint().refused_itself(
            "Jellyfin already holds a first account, and the password given does not open it",
        )),
        Err(failure) => Err(failure),
    }
}
