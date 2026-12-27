//! IDN's refusals as this API's errors.

use idn_common::code::{Code, Refusal};
use protocol::{ApiError, ErrorCode};

/// An IDN refusal (a Site Manager's, a desk's) as an API error, by its code (its text is what
/// people read).
pub fn from_idn(e: Refusal) -> ApiError {
    let code = match e.code {
        // (Not signed in at the Site Manager: the client's own pairing here is fine, so never
        // `Unauthorized`, which would tell it to pair again.)
        Code::NotAllowed | Code::NotSignedIn | Code::NeedsApproval | Code::SiteLocked => {
            ErrorCode::Forbidden
        }
        Code::NotFound => ErrorCode::NotFound,
        Code::MachineOffline
        | Code::MachineRefused
        | Code::Conflict
        | Code::InUse
        | Code::InSite
        | Code::NoSite
        | Code::Archived => ErrorCode::Conflict,
        // (`Busy`: a file or the store can't be read or written just now, or too many passwords
        // are being checked. Nobody changed anything, so never a conflict.)
        Code::Busy => return busy(&e.text),
        Code::Timeout | Code::NotRunning | Code::NoLink | Code::OutsideFailed => {
            ErrorCode::Unavailable
        }
        Code::TooMany => ErrorCode::RateLimited,
        Code::NoRoom => ErrorCode::InsufficientStorage,
        Code::Internal => ErrorCode::Internal,
        _ => ErrorCode::BadRequest,
    };
    ApiError::new(code, e.text)
}

/// Refused only for now: why, and that trying again helps.
pub fn busy(why: &str) -> ApiError {
    let why = why.trim().trim_end_matches('.');
    let msg = match why {
        "" => "The server is busy. Try again in a moment.".to_string(),
        w if w.to_lowercase().contains("again") => format!("{w}."),
        w => format!("{w}. Try again in a moment."),
    };
    ApiError::new(ErrorCode::Unavailable, msg)
}
