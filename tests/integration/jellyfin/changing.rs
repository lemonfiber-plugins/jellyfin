//! A Jellyfin holding one account, whose policy it changes well or badly.

use std::sync::{Arc, Mutex, PoisonError};

use lemonfiber_fixtures::http::Fake;
use lemonfiber_ports::http::{Method, Response, Unreachable};

use super::SIGNED_IN;

/// What Jellyfin does with one change of the account's policy.
#[derive(Clone)]
pub(super) enum Takes {
    /// It says that it took it and does not hold it.
    Loses,
    /// It says that it took it and holds this policy instead.
    PutsBack(serde_json::Value),
    /// It answers this status and does not hold it.
    Answers(u16),
    /// It does not answer and does not hold it.
    Silent,
    /// It does not answer and holds it.
    KeepsSilent,
    /// It holds it and answers nothing more.
    GoesDark,
}

struct Held {
    policy: serde_json::Value,
    takes: std::vec::IntoIter<Takes>,
    dark: bool,
}

/// A Jellyfin whose account reads as `account`, which does with each change of its policy what
/// `takes` says in turn, and keeps every one after those.
pub(super) fn changing(account: &str, takes: Vec<Takes>) -> Arc<Fake> {
    let account: serde_json::Value = serde_json::from_str(account).unwrap_or_default();
    let held = Mutex::new(Held {
        policy: account.get("Policy").cloned().unwrap_or_default(),
        takes: takes.into_iter(),
        dark: false,
    });
    Fake::handing(move |request| {
        let mut held = held.lock().unwrap_or_else(PoisonError::into_inner);
        let answered = if request.url.ends_with("/Users/AuthenticateByName") {
            Some((200, SIGNED_IN.to_owned()))
        } else if held.dark {
            Some((503, String::new()))
        } else if request.method == Method::Post {
            let asked = request.body.as_deref().unwrap_or_default();
            held.changed(serde_json::from_str(asked).unwrap_or_default())
        } else {
            let account = serde_json::json!({ "Name": "Ana", "Policy": held.policy });
            Some((200, account.to_string()))
        };
        Box::pin(async move {
            answered
                .map(|(status, body)| Response {
                    status,
                    headers: Vec::new(),
                    body,
                })
                .ok_or(Unreachable {
                    url: request.url,
                    reason: "gone".to_owned(),
                    attempts: 1,
                    connected: true,
                    timed_out: false,
                })
        })
    })
}

impl Held {
    /// What is answered to `policy` being asked for, or nothing where nothing is.
    fn changed(&mut self, policy: serde_json::Value) -> Option<(u16, String)> {
        let took = Some((204, String::new()));
        match self.takes.next() {
            None => {
                self.policy = policy;
                took
            }
            Some(Takes::Loses) => took,
            Some(Takes::PutsBack(older)) => {
                self.policy = older;
                took
            }
            Some(Takes::Answers(status)) => Some((status, String::new())),
            Some(Takes::Silent) => None,
            Some(Takes::KeepsSilent) => {
                self.policy = policy;
                None
            }
            Some(Takes::GoesDark) => {
                self.policy = policy;
                self.dark = true;
                took
            }
        }
    }
}

/// Every policy `fake` was asked to keep.
pub(super) fn asked(fake: &Fake) -> Vec<serde_json::Value> {
    fake.requests()
        .into_iter()
        .filter(|request| request.url.ends_with("/Policy"))
        .filter_map(|request| serde_json::from_str(&request.body?).ok())
        .collect()
}
