//! Who may use this Workbook.
//!
//! The sign-in gate in front of the API establishes who is asking: it forwards the verified
//! email of the signed-in person as `X-Auth-Request-Email` (and strips anything a client sends
//! under that name). This module decides whether that person gets in: owners (config) always,
//! anyone else only while their address is in `invitations`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::http::HeaderMap;

use crate::content_store::ContentStore;
use crate::settings::AccessSettings;

pub const EMAIL_HEADER: &str = "x-auth-request-email";

/// How long a yes/no for an address is remembered. Changes made through this process clear it
/// at once; this only bounds how stale another replica can be.
const REMEMBER: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq)]
pub enum Caller {
    /// Access isn't managed here (no owners configured): everyone who reaches the API is served.
    Open,
    /// The gate didn't say who this is.
    Unknown,
    Owner(String),
    Invited(String),
    /// Signed in, but not on the list.
    Stranger(String),
}

impl Caller {
    pub fn allowed(&self) -> bool {
        matches!(self, Caller::Open | Caller::Owner(_) | Caller::Invited(_))
    }

    pub fn email(&self) -> Option<&str> {
        match self {
            Caller::Owner(e) | Caller::Invited(e) | Caller::Stranger(e) => Some(e),
            _ => None,
        }
    }

    pub fn is_owner(&self) -> bool {
        matches!(self, Caller::Owner(_))
    }
}

pub struct Access {
    owners: Vec<String>,
    dev_email: Option<String>,
    remembered: Mutex<HashMap<String, (bool, Instant)>>,
}

impl Access {
    pub fn new(settings: &AccessSettings) -> Self {
        Access {
            owners: settings.owners.iter().filter_map(|e| normalize(e)).collect(),
            dev_email: settings.dev_email.as_deref().and_then(normalize),
            remembered: Mutex::new(HashMap::new()),
        }
    }

    /// True when this API decides who gets in.
    pub fn managed(&self) -> bool {
        !self.owners.is_empty()
    }

    pub fn is_owner(&self, email: &str) -> bool {
        self.owners.iter().any(|o| o == email)
    }

    pub fn caller(&self, headers: &HeaderMap, store: &ContentStore) -> anyhow::Result<Caller> {
        if !self.managed() {
            return Ok(Caller::Open);
        }
        let email = headers.get(EMAIL_HEADER)
            .and_then(|v| v.to_str().ok())
            .and_then(normalize)
            .or_else(|| self.dev_email.clone());
        let Some(email) = email else { return Ok(Caller::Unknown) };
        if self.is_owner(&email) {
            return Ok(Caller::Owner(email));
        }
        if let Some((invited, at)) = self.remembered.lock().unwrap().get(&email).copied() {
            if at.elapsed() < REMEMBER {
                return Ok(if invited { Caller::Invited(email) } else { Caller::Stranger(email) });
            }
        }
        let invitation = store.get_invitation(&email)?;
        if let Some(invitation) = &invitation {
            if invitation.accepted_at.is_none() {
                store.accept_invitation(&email)?;
            }
        }
        self.remembered.lock().unwrap().insert(email.clone(), (invitation.is_some(), Instant::now()));
        Ok(if invitation.is_some() { Caller::Invited(email) } else { Caller::Stranger(email) })
    }

    /// Call after the list changes, so the change applies to the next request.
    pub fn forget(&self, email: &str) {
        self.remembered.lock().unwrap().remove(email);
    }
}

/// Lowercased and trimmed, or None when it isn't shaped like an address.
pub fn normalize(email: &str) -> Option<String> {
    let e = email.trim().to_lowercase();
    let (local, domain) = e.split_once('@')?;
    if local.is_empty() || domain.is_empty() || !domain.contains('.') || e.contains(char::is_whitespace) || e.len() > 254 {
        return None;
    }
    Some(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_addresses() {
        assert_eq!(normalize("  Pat@Example.COM "), Some("pat@example.com".into()));
        assert_eq!(normalize("pat"), None);
        assert_eq!(normalize("pat@localhost"), None);
        assert_eq!(normalize("pat @example.com"), None);
        assert_eq!(normalize("@example.com"), None);
    }

    #[test]
    fn unmanaged_without_owners() {
        let access = Access::new(&AccessSettings::default());
        assert!(!access.managed());
        let access = Access::new(&AccessSettings { owners: vec![" Owner@Example.com".into()], dev_email: None });
        assert!(access.managed());
        assert!(access.is_owner("owner@example.com"));
        assert!(!access.is_owner("other@example.com"));
    }
}
