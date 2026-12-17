//! Servers and accounts for one local profile (D193), as VISION's accounts and multiple servers describe them.
//!
//! Each local profile keeps its own [`Directory`], as it keeps its own scores, favorites and settings. A directory
//! lists [`Server`]s by host name; each server keeps its own [`Account`]s, one of them active, and each account says
//! whether it signs in when the app starts. [`Directory::sessions`] gives, for every server, what happens at start:
//! the active account when it signs in by itself, otherwise the first account that does, otherwise a guest visit
//! when the server allows one, otherwise nothing.
//!
//! Scores go only to the server a chart came from, as VISION asks. The player can add other servers as extra
//! targets; [`Directory::upload_targets`] lists the source first, then those targets, each with the account to use.
//! A local chart with no server source gives no targets, extra ones included, so the default server never receives
//! a score by accident, and neither does a server that has never seen the chart.
//!
//! ```
//! use urg_network::accounts::{Account, Directory, Server, Session};
//!
//! let mut directory = Directory::default();
//! directory.add_server(Server::new("urg.example.org")).unwrap();
//! directory.add_account("urg.example.org", Account::new("rin", true)).unwrap();
//! directory.add_server(Server { allows_guests: true, ..Server::new("Community.Example") }).unwrap();
//! directory.default_server = Some("urg.example.org".into());
//!
//! let sessions = directory.sessions();
//! assert_eq!(sessions[0].session, Session::Account("rin".into()));
//! assert_eq!(sessions[1].session, Session::Guest);
//!
//! // A chart from the community server: its score goes there, not to the default server.
//! let targets = directory.upload_targets(Some("community.example"));
//! assert_eq!(targets.len(), 1);
//! assert_eq!(targets[0].account, None);
//! assert!(directory.upload_targets(None).is_empty());
//! ```

use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

/// The longest account name kept, in characters.
pub const MAX_ACCOUNT_NAME: usize = 64;

/// An account saved on one server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// The name the player signs in with on that server.
    pub name: String,
    /// Whether it signs in when the app starts.
    #[serde(default)]
    pub auto_login: bool,
}

impl Account {
    /// An account named `name`.
    pub fn new(name: impl Into<String>, auto_login: bool) -> Self {
        Self {
            name: name.into(),
            auto_login,
        }
    }
}

/// A server the player connects to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Server {
    /// The host name, with a port if needed, in lower case.
    pub host: String,
    /// The name the player gave it, or empty to show the host.
    #[serde(default)]
    pub name: String,
    /// Whether the server lets players browse without signing in.
    #[serde(default)]
    pub allows_guests: bool,
    /// The accounts saved for it.
    #[serde(default)]
    pub accounts: Vec<Account>,
    /// The account in use, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
}

impl Server {
    /// A server at `host`, with no accounts.
    pub fn new(host: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            name: String::new(),
            allows_guests: false,
            accounts: Vec::new(),
            active: None,
        }
    }

    /// The account named `name`, if saved.
    pub fn account(&self, name: &str) -> Option<&Account> {
        self.accounts.iter().find(|account| account.name == name)
    }

    /// The name to show: the player's name for it, or else its host.
    pub fn label(&self) -> &str {
        if self.name.is_empty() { &self.host } else { &self.name }
    }
}

/// The servers and accounts of one local profile.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Directory {
    /// The servers, in the order the player put them.
    pub servers: Vec<Server>,
    /// The server opened first and searched by default, by host. It never changes where a chart came from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_server: Option<String>,
    /// Servers that also receive scores, by host, besides the server each chart came from.
    pub sync_targets: Vec<String>,
}

/// What a server does when the app starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "account")]
pub enum Session {
    /// Signs in with this account.
    Account(String),
    /// Browses as a guest.
    Guest,
    /// Stays signed out until the player signs in.
    SignedOut,
}

/// What one server does at start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Start {
    /// The server's host.
    pub host: String,
    /// What it does.
    pub session: Session,
}

/// A server to upload a score to, with the account to use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Upload {
    /// The server's host.
    pub host: String,
    /// The active account there, or `None` when the player must sign in first or the server is not in the
    /// directory.
    pub account: Option<String>,
    /// Whether this is the server the chart came from rather than an extra target.
    pub is_source: bool,
}

/// Something in a directory that cannot be used as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Problem {
    /// The host is not a lower-case host name with an optional port.
    #[error("`{host}` is not a server host name")]
    BadHost {
        /// The host as given.
        host: String,
    },
    /// Two servers have the same host.
    #[error("`{host}` is listed twice")]
    DuplicateServer {
        /// The host.
        host: String,
    },
    /// No server has this host.
    #[error("no server `{host}`")]
    UnknownServer {
        /// The host.
        host: String,
    },
    /// An account name is empty or longer than [`MAX_ACCOUNT_NAME`].
    #[error("account name on `{host}` must be 1 to 64 characters")]
    BadAccountName {
        /// The server's host.
        host: String,
    },
    /// Two accounts on one server have the same name.
    #[error("account `{account}` is saved twice on `{host}`")]
    DuplicateAccount {
        /// The server's host.
        host: String,
        /// The account's name.
        account: String,
    },
    /// The active account, or one asked for, is not saved on the server.
    #[error("no account `{account}` on `{host}`")]
    UnknownAccount {
        /// The server's host.
        host: String,
        /// The account's name.
        account: String,
    },
    /// The default server is not in the directory.
    #[error("the default server `{host}` is not listed")]
    UnknownDefault {
        /// The host.
        host: String,
    },
    /// An extra upload target is not in the directory, or is listed twice.
    #[error("the extra score target `{host}` is not listed or is listed twice")]
    BadSyncTarget {
        /// The host.
        host: String,
    },
}

/// Whether `host` is a host name in lower case, with an optional port: letters, digits, `-` and `.`, or an IPv6
/// address in brackets, then `:` and digits.
pub fn is_host(host: &str) -> bool {
    let (name, port) = match host.rfind(':') {
        Some(colon) if !host.ends_with(']') => (&host[..colon], Some(&host[colon + 1..])),
        _ => (host, None),
    };
    let is_name = if let Some(inner) = name.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
        !inner.is_empty()
            && inner.chars().all(|c| c.is_ascii_hexdigit() || c == ':')
            && !inner.contains(char::is_uppercase)
    } else {
        !name.is_empty()
            && !name.starts_with(['.', '-'])
            && !name.ends_with(['.', '-'])
            && !name.contains("..")
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '.'))
    };
    let is_port = port.is_none_or(|port| port.parse::<u16>().is_ok_and(|port| port > 0) && !port.starts_with('+'));
    is_name && is_port
}

/// The host in the form a directory keeps: trimmed and in lower case.
pub fn normalize_host(host: &str) -> String {
    host.trim().to_ascii_lowercase()
}

fn check_account_name(host: &str, name: &str) -> Result<(), Problem> {
    let length = name.chars().count();
    if name.trim().is_empty() || length > MAX_ACCOUNT_NAME {
        return Err(Problem::BadAccountName { host: host.to_owned() });
    }
    Ok(())
}

impl Directory {
    /// The server at `host`, compared in lower case.
    pub fn server(&self, host: &str) -> Option<&Server> {
        let host = normalize_host(host);
        self.servers.iter().find(|server| server.host == host)
    }

    fn server_mut(&mut self, host: &str) -> Result<&mut Server, Problem> {
        let host = normalize_host(host);
        self.servers
            .iter_mut()
            .find(|server| server.host == host)
            .ok_or(Problem::UnknownServer { host })
    }

    /// Everything in the directory that cannot be used as it is, in order.
    pub fn check(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        let mut hosts = std::collections::BTreeSet::new();
        for server in &self.servers {
            let host = server.host.clone();
            if !is_host(&host) {
                problems.push(Problem::BadHost { host: host.clone() });
            }
            if !hosts.insert(server.host.as_str()) {
                problems.push(Problem::DuplicateServer { host: host.clone() });
            }
            let mut names = std::collections::BTreeSet::new();
            for account in &server.accounts {
                if let Err(problem) = check_account_name(&host, &account.name) {
                    problems.push(problem);
                }
                if !names.insert(account.name.as_str()) {
                    problems.push(Problem::DuplicateAccount {
                        host: host.clone(),
                        account: account.name.clone(),
                    });
                }
            }
            if let Some(active) = &server.active
                && server.account(active).is_none()
            {
                problems.push(Problem::UnknownAccount {
                    host,
                    account: active.clone(),
                });
            }
        }
        if let Some(host) = &self.default_server
            && !hosts.contains(host.as_str())
        {
            problems.push(Problem::UnknownDefault { host: host.clone() });
        }
        let mut targets = std::collections::BTreeSet::new();
        for host in &self.sync_targets {
            if !hosts.contains(host.as_str()) || !targets.insert(host.as_str()) {
                problems.push(Problem::BadSyncTarget { host: host.clone() });
            }
        }
        problems
    }

    /// Adds `server`, with its host in lower case, at the end.
    ///
    /// # Errors
    ///
    /// [`Problem::BadHost`] for a host that is not a host name, [`Problem::DuplicateServer`] for one already
    /// listed, and the account problems of [`Directory::check`] for the accounts it brings.
    pub fn add_server(&mut self, mut server: Server) -> Result<(), Problem> {
        server.host = normalize_host(&server.host);
        if !is_host(&server.host) {
            return Err(Problem::BadHost { host: server.host });
        }
        if self.server(&server.host).is_some() {
            return Err(Problem::DuplicateServer { host: server.host });
        }
        let mut trial = Self {
            servers: vec![server],
            ..Self::default()
        };
        if let Some(problem) = trial.check().into_iter().next() {
            return Err(problem);
        }
        self.servers.append(&mut trial.servers);
        Ok(())
    }

    /// Removes the server at `host` with its accounts, and takes it off the default server and the extra targets.
    /// Scores already uploaded stay on that server.
    ///
    /// # Errors
    ///
    /// [`Problem::UnknownServer`] when no server has that host.
    pub fn remove_server(&mut self, host: &str) -> Result<Server, Problem> {
        let host = normalize_host(host);
        let index = self
            .servers
            .iter()
            .position(|server| server.host == host)
            .ok_or_else(|| Problem::UnknownServer { host: host.clone() })?;
        if self.default_server.as_deref() == Some(host.as_str()) {
            self.default_server = None;
        }
        self.sync_targets.retain(|target| *target != host);
        Ok(self.servers.remove(index))
    }

    /// Saves `account` on the server at `host`. The first account saved there becomes the active one.
    ///
    /// # Errors
    ///
    /// [`Problem::UnknownServer`], [`Problem::BadAccountName`] or [`Problem::DuplicateAccount`].
    pub fn add_account(&mut self, host: &str, account: Account) -> Result<(), Problem> {
        let server = self.server_mut(host)?;
        check_account_name(&server.host, &account.name)?;
        if server.account(&account.name).is_some() {
            return Err(Problem::DuplicateAccount {
                host: server.host.clone(),
                account: account.name,
            });
        }
        if server.active.is_none() {
            server.active = Some(account.name.clone());
        }
        server.accounts.push(account);
        Ok(())
    }

    /// Removes the account `name` from the server at `host`. If it was active, no account is active until the
    /// player switches to one.
    ///
    /// # Errors
    ///
    /// [`Problem::UnknownServer`] or [`Problem::UnknownAccount`].
    pub fn remove_account(&mut self, host: &str, name: &str) -> Result<Account, Problem> {
        let server = self.server_mut(host)?;
        let index = server
            .accounts
            .iter()
            .position(|account| account.name == name)
            .ok_or_else(|| Problem::UnknownAccount {
                host: server.host.clone(),
                account: name.to_owned(),
            })?;
        if server.active.as_deref() == Some(name) {
            server.active = None;
        }
        Ok(server.accounts.remove(index))
    }

    /// Makes `name` the active account on the server at `host`, or signs out with `None`.
    ///
    /// # Errors
    ///
    /// [`Problem::UnknownServer`] or [`Problem::UnknownAccount`].
    pub fn switch_account(&mut self, host: &str, name: Option<&str>) -> Result<(), Problem> {
        let server = self.server_mut(host)?;
        if let Some(name) = name
            && server.account(name).is_none()
        {
            return Err(Problem::UnknownAccount {
                host: server.host.clone(),
                account: name.to_owned(),
            });
        }
        server.active = name.map(str::to_owned);
        Ok(())
    }

    /// What each server does when the app starts, in the directory's order: the active account if it signs in by
    /// itself, otherwise the first saved account that does, otherwise a guest visit where the server allows it.
    pub fn sessions(&self) -> Vec<Start> {
        self.servers
            .iter()
            .map(|server| {
                let active = server.active.as_deref().and_then(|name| server.account(name));
                let account = active
                    .filter(|account| account.auto_login)
                    .or_else(|| server.accounts.iter().find(|account| account.auto_login));
                let session = match account {
                    Some(account) => Session::Account(account.name.clone()),
                    None if server.allows_guests => Session::Guest,
                    None => Session::SignedOut,
                };
                Start {
                    host: server.host.clone(),
                    session,
                }
            })
            .collect()
    }

    /// Where a score on a chart from `source` goes: the source server first, then each extra target, each once with
    /// its active account. A chart with no source server gives none.
    pub fn upload_targets(&self, source: Option<&str>) -> Vec<Upload> {
        let Some(source) = source.map(normalize_host) else {
            return Vec::new();
        };
        let upload = |host: &str, is_source| Upload {
            host: host.to_owned(),
            account: self.server(host).and_then(|server| server.active.clone()),
            is_source,
        };
        let mut uploads = vec![upload(&source, true)];
        for target in &self.sync_targets {
            if uploads.iter().all(|existing| existing.host != *target) && self.server(target).is_some() {
                uploads.push(upload(target, false));
            }
        }
        uploads
    }
}
