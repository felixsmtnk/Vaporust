//! What kind of trouble an error is, whatever part of the program it came from.

use std::fmt;
use std::io::ErrorKind as Io;
use std::time::Duration;
use steam_vent::{EResult, LoginError, NetworkError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    NotFound,
    RateLimited,
    AccessDenied,
    NetworkTimeout,
    AuthRequired,
    /// Sign-in declined, or dropped by Steam.
    LoginDenied,
    /// The code ran out before it was approved.
    LoginExpired,
    /// The time the program was ready to wait is over.
    Timeout,
    Cancelled,
    DiskFull,
    /// No network route or DNS.
    Offline,
    /// Steam expects other depots than the installed ones.
    SteamConfigMismatch,
    /// A running Steam holds a file that has to change.
    SteamRunning,
    /// The other library already has the game.
    AlreadyInstalled,
    /// The folder of the game belongs to other games too.
    SharedFolder,
    /// Steam is downloading the game itself.
    SteamDownloading,
    Unknown,
}

/// An error whose kind is known where it happens.
#[derive(Debug)]
pub struct TypedError {
    pub kind: ErrorKind,
    pub message: String,
    pub retry_after: Option<Duration>,
}

impl TypedError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into(), retry_after: None }
    }

    pub fn with_retry_after(mut self, retry_after: Option<Duration>) -> Self {
        self.retry_after = retry_after;
        self
    }
}

impl fmt::Display for TypedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)?;
        match self.retry_after {
            Some(wait) => write!(f, " (in {} s)", wait.as_secs()),
            None => Ok(()),
        }
    }
}

impl std::error::Error for TypedError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Classified {
    pub kind: ErrorKind,
    pub retry_after: Option<Duration>,
}

/// The kind of an error: the outermost cause that tells one, else the text.
pub fn classify(err: &anyhow::Error) -> Classified {
    let kind = |kind| Classified { kind, retry_after: None };
    err.chain()
        .find_map(|cause| {
            if let Some(typed) = cause.downcast_ref::<TypedError>() {
                return Some(Classified { kind: typed.kind, retry_after: typed.retry_after });
            }
            cause
                .downcast_ref()
                .and_then(network_kind)
                .or_else(|| cause.downcast_ref().and_then(login_kind))
                .or_else(|| cause.downcast_ref().and_then(web_kind))
                .or_else(|| cause.downcast_ref().and_then(io_kind))
                .map(kind)
        })
        .unwrap_or_else(|| kind(message_kind(&format!("{err:#}")).unwrap_or(ErrorKind::Unknown)))
}

pub fn io_kind(err: &std::io::Error) -> Option<ErrorKind> {
    Some(match err.kind() {
        Io::StorageFull | Io::QuotaExceeded => ErrorKind::DiskFull,
        Io::NetworkUnreachable | Io::HostUnreachable | Io::NetworkDown => ErrorKind::Offline,
        Io::TimedOut | Io::ConnectionRefused => ErrorKind::NetworkTimeout,
        _ => return None,
    })
}

/// A web request without an answer: no network, or a slow one.
fn web_kind(err: &reqwest::Error) -> Option<ErrorKind> {
    if !err.is_timeout() && !err.is_connect() {
        return None;
    }
    let mut source = std::error::Error::source(err);
    while let Some(cause) = source {
        let kind = cause.downcast_ref().and_then(io_kind).or_else(|| message_kind(&cause.to_string()));
        if kind == Some(ErrorKind::Offline) {
            return kind;
        }
        source = cause.source();
    }
    Some(ErrorKind::NetworkTimeout)
}

/// Texts of errors that reach us without their type. Windows words them in the language of the
/// system, only the number is always the same: 39 and 112 - no room, 11001-11004 - no such address,
/// 10050, 10051 and 10065 - no network.
const MESSAGE_KINDS: &[(&str, ErrorKind)] = &[
    ("(os error 39)", ErrorKind::DiskFull),
    ("(os error 112)", ErrorKind::DiskFull),
    ("not enough space on the disk", ErrorKind::DiskFull),
    ("(os error 1100", ErrorKind::Offline),
    ("(os error 10050)", ErrorKind::Offline),
    ("(os error 10051)", ErrorKind::Offline),
    ("(os error 10065)", ErrorKind::Offline),
    ("dns error", ErrorKind::Offline),
    ("failed to lookup address", ErrorKind::Offline),
    ("no such host is known", ErrorKind::Offline),
];

pub fn message_kind(text: &str) -> Option<ErrorKind> {
    let text = text.to_ascii_lowercase();
    MESSAGE_KINDS.iter().find(|(part, _)| text.contains(part)).map(|(_, kind)| *kind)
}

pub fn eresult_kind(result: EResult) -> Option<ErrorKind> {
    Some(match result {
        EResult::RateLimitExceeded
        | EResult::LimitExceeded
        | EResult::AccountLimitExceeded
        | EResult::AccountActivityLimitExceeded => ErrorKind::RateLimited,
        EResult::AccessDenied => ErrorKind::AccessDenied,
        EResult::FileNotFound => ErrorKind::NotFound,
        EResult::NoConnection | EResult::Busy | EResult::ServiceUnavailable | EResult::TryAnotherCM => {
            ErrorKind::NetworkTimeout
        }
        _ => return None,
    })
}

fn network_kind(err: &NetworkError) -> Option<ErrorKind> {
    match err {
        NetworkError::ApiError(result) => eresult_kind(*result),
        NetworkError::Timeout | NetworkError::EOF => Some(ErrorKind::NetworkTimeout),
        _ => None,
    }
}

fn login_kind(err: &LoginError) -> Option<ErrorKind> {
    match err {
        LoginError::RateLimited => Some(ErrorKind::RateLimited),
        LoginError::InvalidCredentials | LoginError::SteamGuardRequired | LoginError::UnavailableAccount => {
            Some(ErrorKind::AuthRequired)
        }
        LoginError::Unknown(result) => eresult_kind(*result),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind_of(e: impl Into<anyhow::Error>) -> ErrorKind {
        classify(&e.into().context("outer")).kind
    }

    #[test]
    fn our_own_errors_win() {
        let busy = TypedError::new(ErrorKind::RateLimited, "slow down").with_retry_after(Some(Duration::from_secs(30)));
        assert_eq!(busy.to_string(), "slow down (in 30 s)");
        let found = classify(&anyhow::Error::new(busy).context("outer"));
        assert_eq!((found.kind, found.retry_after), (ErrorKind::RateLimited, Some(Duration::from_secs(30))));
        assert_eq!(kind_of(TypedError::new(ErrorKind::Cancelled, "dns error")), ErrorKind::Cancelled);
    }

    #[test]
    fn errors_of_steam() {
        assert_eq!(kind_of(LoginError::RateLimited), ErrorKind::RateLimited);
        assert_eq!(kind_of(LoginError::InvalidCredentials), ErrorKind::AuthRequired);
        assert_eq!(kind_of(NetworkError::ApiError(EResult::AccessDenied)), ErrorKind::AccessDenied);
        assert_eq!(kind_of(NetworkError::Timeout), ErrorKind::NetworkTimeout);
        assert_eq!(kind_of(NetworkError::IO(Io::NetworkUnreachable.into())), ErrorKind::Offline);
    }

    /// The texts of Windows are translated, the numbers are not.
    #[test]
    fn errors_of_windows() {
        for (number, kind) in [(112, ErrorKind::DiskFull), (10051, ErrorKind::Offline), (10060, ErrorKind::NetworkTimeout), (2, ErrorKind::Unknown)] {
            assert_eq!(kind_of(std::io::Error::from_raw_os_error(number)), kind, "{number}");
        }
        for (text, kind) in [
            ("depot 1: Недостаточно места (os error 112)", ErrorKind::DiskFull),
            ("(os error 11001)", ErrorKind::Offline),
            ("dns error: failed to lookup", ErrorKind::Offline),
            ("something else", ErrorKind::Unknown),
        ] {
            assert_eq!(kind_of(anyhow::anyhow!("{text}")), kind, "{text}");
        }
    }
}
