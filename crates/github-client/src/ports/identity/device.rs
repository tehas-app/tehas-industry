//! GitHub's device flow and a user token's refresh, for the App's client
//! (#1846): the requests and GitHub's answers to them, read into what
//! `person_tokens` decides on. Each goes to the client's web root, as the
//! web flow's exchange does, with no credential of the App's in a header.
//!
//! The device code, the client's secret and every token GitHub hands back
//! are told to the wire as secrets before an answer is read further, so a
//! recording keeps none of them. The user code is shown to a person on a
//! terminal, so one with anything but letters, digits and hyphens is no
//! code: a terminal would act on it.

use serde::Deserialize;
use tehas_ports::{
    Account, At, Holder, HolderId, Outcome, Refusal, Secret, Token, Unread, WebLink,
};

use super::super::outcome;
use super::super::person_tokens::{DeviceClient, DeviceCode};
use super::super::pools::Asked;
use super::super::site::Handle;
use super::super::wire::Ask;
use super::{User, account_of};
use crate::Method;

/// The device flow's grant type.
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// The longest user code taken; GitHub's are nine characters.
const USER_CODE_MAX: usize = 32;
/// The least wait between two polls, as GitHub sets it.
const LEAST_EVERY: u32 = 5;
/// How much longer a poll waits after GitHub says it polled too often,
/// when GitHub names no new interval.
const SLOWER: u32 = 5;

/// What GitHub answers a device flow's start.
#[derive(Deserialize)]
struct Started {
    device_code: Option<String>,
    user_code: Option<String>,
    verification_uri: Option<String>,
    expires_in: Option<i64>,
    interval: Option<u32>,
    error: Option<String>,
}

/// What GitHub answers a poll or a refresh: a pair of tokens, or an error
/// named in a 200.
#[derive(Deserialize)]
struct Granted {
    access_token: Option<String>,
    expires_in: Option<i64>,
    refresh_token: Option<String>,
    refresh_token_expires_in: Option<i64>,
    interval: Option<u32>,
    error: Option<String>,
}

/// What a poll or a refresh came to.
pub(crate) enum Answered {
    /// A user token and its refresh token, both with their time, and the
    /// account the token is of.
    Pair {
        account: Account,
        access: Token,
        refresh: Token,
    },
    /// The person has not answered yet: poll again after this many
    /// seconds.
    Waiting(u32),
    /// The person said no.
    Denied,
    /// The device code is past its time.
    Expired,
    /// GitHub no longer takes the refresh token: revoked, or past its
    /// time.
    Gone,
}

/// The holder the meter counts these requests under, as the web flow's.
fn holder() -> Holder {
    Holder::Anonymous(HolderId::new("sign-in"))
}

/// A user code a terminal shows as it is: letters, digits and hyphens.
fn shown_as_is(code: &str) -> bool {
    (1..=USER_CODE_MAX).contains(&code.len())
        && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn malformed() -> Outcome {
    Outcome::Unread(Unread::Malformed)
}

/// A time `secs` from now, for a number GitHub gave: none, or none above
/// zero, is no time.
fn from_now(secs: Option<i64>) -> Option<At> {
    secs.filter(|s| *s > 0)
        .map(|s| At::new(net::now().saturating_add(s)))
}

impl Handle {
    /// A device flow started for the client: the code the person types and
    /// where, how long it lasts and how often it may be polled.
    pub(crate) fn device_start(&mut self, client: &DeviceClient) -> Result<DeviceCode, Outcome> {
        self.within()?;
        let mut ask = Ask::new(
            Method::POST,
            format!(
                "{}/login/device/code",
                client.exchange.trim_end_matches('/')
            ),
        );
        ask.accept = Some("application/json");
        ask.body = Some(serde_json::json!({ "client_id": client.id }).to_string());
        let answer = self.exchange(Asked::Write, ask, &holder())?;
        outcome::of(&answer, Asked::Write, net::now())?;
        let started: Started = serde_json::from_slice(&answer.body).map_err(|_| malformed())?;
        if let Some(device) = &started.device_code {
            self.shared.wire.secret(device);
        }
        match started.error.as_deref() {
            None => {}
            Some("device_flow_disabled") => return Err(Outcome::Refused(Refusal::Unsupported)),
            Some(_) => return Err(Outcome::Refused(Refusal::Invalid)),
        }
        let (Some(device), Some(user_code), Some(link), Some(until), Some(every)) = (
            started.device_code.filter(|d| !d.is_empty()),
            started.user_code.filter(|c| shown_as_is(c)),
            started.verification_uri,
            from_now(started.expires_in),
            started.interval,
        ) else {
            return Err(malformed());
        };
        let link = WebLink::new(link).map_err(|_| malformed())?;
        Ok(DeviceCode {
            user_code,
            link,
            until,
            every: every.max(LEAST_EVERY),
            device: Secret::new(device),
        })
    }

    /// One poll of a started flow.
    pub(crate) fn device_poll(
        &mut self,
        client: &DeviceClient,
        code: &DeviceCode,
    ) -> Result<Answered, Outcome> {
        self.within()?;
        self.shared.wire.secret(code.device.expose());
        let body = serde_json::json!({
            "client_id": client.id,
            "device_code": code.device.expose(),
            "grant_type": DEVICE_GRANT,
        });
        let granted = self.grant(client, body.to_string())?;
        match granted.error.as_deref() {
            None => self.pair(granted),
            Some("authorization_pending") => Ok(Answered::Waiting(code.every)),
            Some("slow_down") => Ok(Answered::Waiting(
                granted
                    .interval
                    .unwrap_or(code.every.saturating_add(SLOWER))
                    .max(LEAST_EVERY),
            )),
            Some("expired_token") => Ok(Answered::Expired),
            Some("access_denied") => Ok(Answered::Denied),
            Some("device_flow_disabled") => Err(Outcome::Refused(Refusal::Unsupported)),
            Some(_) => Err(Outcome::Refused(Refusal::Invalid)),
        }
    }

    /// A refresh token traded for a new pair. GitHub rotates the refresh
    /// token: the one sent is spent.
    pub(crate) fn device_refresh(
        &mut self,
        client: &DeviceClient,
        refresh: &Secret,
    ) -> Result<Answered, Outcome> {
        self.within()?;
        self.shared.wire.secret(client.secret.expose());
        self.shared.wire.secret(refresh.expose());
        let body = serde_json::json!({
            "client_id": client.id,
            "client_secret": client.secret.expose(),
            "grant_type": "refresh_token",
            "refresh_token": refresh.expose(),
        });
        let granted = self.grant(client, body.to_string())?;
        match granted.error.as_deref() {
            None => self.pair(granted),
            Some("bad_refresh_token") => Ok(Answered::Gone),
            Some(_) => Err(Outcome::Refused(Refusal::Invalid)),
        }
    }

    /// `body` sent to the client's token exchange, and the answer read.
    fn grant(&mut self, client: &DeviceClient, body: String) -> Result<Granted, Outcome> {
        let mut ask = Ask::new(
            Method::POST,
            format!(
                "{}/login/oauth/access_token",
                client.exchange.trim_end_matches('/')
            ),
        );
        ask.accept = Some("application/json");
        ask.body = Some(body);
        let answer = self.exchange(Asked::Write, ask, &holder())?;
        outcome::of(&answer, Asked::Write, net::now())?;
        let granted: Granted = serde_json::from_slice(&answer.body).map_err(|_| malformed())?;
        for token in [&granted.access_token, &granted.refresh_token]
            .into_iter()
            .flatten()
        {
            self.shared.wire.secret(token);
        }
        Ok(granted)
    }

    /// A granted pair, and the account its token is of. A token with no
    /// time, or no refresh token, is of an App whose user tokens never
    /// expire: one that would outlive every sandbox, so none is taken.
    fn pair(&mut self, granted: Granted) -> Result<Answered, Outcome> {
        let Some(access) = granted.access_token.filter(|t| !t.is_empty()) else {
            return Err(malformed());
        };
        let (Some(until), Some(refresh), Some(refresh_until)) = (
            from_now(granted.expires_in),
            granted.refresh_token.filter(|t| !t.is_empty()),
            from_now(granted.refresh_token_expires_in),
        ) else {
            return Err(Outcome::Refused(Refusal::Unsupported));
        };
        let access = Secret::new(access);
        let mut ask = Ask::new(Method::GET, "/user");
        ask.token = Some(access.clone());
        let answer = self.exchange(Asked::Read, ask, &holder())?;
        outcome::of(&answer, Asked::Read, net::now())?;
        let user: User = serde_json::from_slice(&answer.body).map_err(|_| malformed())?;
        let account = account_of(
            &user.login,
            user.kind.as_deref(),
            user.id,
            self.shared.bot(),
        );
        Ok(Answered::Pair {
            account,
            access: Token::new(access, until),
            refresh: Token::new(Secret::new(refresh), refresh_until),
        })
    }
}
