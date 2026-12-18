// Modified for Shellscope from milo-guards. See NOTICE.
//! Cross-platform static path normalization, device spelling detection, and
//! glob matching shared with `shellscope-shell`.
//!
//! Depends on nothing beyond `std`, performs zero filesystem or environment I/O,
//! and resolves POSIX and Windows spellings identically on every host.

mod paths;
mod place;
mod resolve;
pub mod spelling;

pub use paths::{Link, Links, Paths};
pub use place::{Place, SessionKind};
pub use resolve::{Flavour, Resolver, Spelling};
