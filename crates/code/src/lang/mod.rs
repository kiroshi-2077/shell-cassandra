//! Language-specific code readers and unified dispatch over [`Language`].

use crate::parse::Budget;
use crate::{scan, Language, Reading};

pub(crate) mod javascript;
#[cfg(feature = "perl")]
pub(crate) mod perl;
pub(crate) mod python;
#[cfg(feature = "ruby")]
pub(crate) mod ruby;
#[cfg(any(feature = "ruby", feature = "perl"))]
pub(crate) mod scripting;

/// The acts of `code`, before the environment they set is marked.
pub(crate) fn read(language: Language, code: &str, budget: &Budget) -> Reading {
    match language {
        Language::Python => python::read(code, budget),
        Language::JavaScript => javascript::read(code, budget),
        #[cfg(feature = "ruby")]
        Language::Ruby => ruby::read(code, budget),
        #[cfg(not(feature = "ruby"))]
        Language::Ruby => Reading::only_unread(code),
        #[cfg(feature = "perl")]
        Language::Perl => perl::read(code, budget),
        #[cfg(not(feature = "perl"))]
        Language::Perl => Reading::only_unread(code),
    }
}

/// Whether `code` parses whole.
pub(crate) fn parses(language: Language, code: &str, budget: &Budget) -> bool {
    match language {
        Language::Python => python::parses(code, budget),
        Language::JavaScript => javascript::parses(code, budget),
        #[cfg(feature = "ruby")]
        Language::Ruby => ruby::parses(code, budget),
        #[cfg(not(feature = "ruby"))]
        Language::Ruby => false,
        #[cfg(feature = "perl")]
        Language::Perl => perl::parses(code, budget),
        #[cfg(not(feature = "perl"))]
        Language::Perl => false,
    }
}

/// Why the grammar does not read `code` as the language does, if so.
pub(crate) fn refusal(language: Language, code: &str) -> Option<&'static str> {
    match language {
        Language::Python => None,
        Language::JavaScript => scan::javascript_refusal(code),
        #[cfg(feature = "ruby")]
        Language::Ruby => scan::ruby_refusal(code),
        #[cfg(not(feature = "ruby"))]
        Language::Ruby => None,
        #[cfg(feature = "perl")]
        Language::Perl => scan::perl_refusal(code),
        #[cfg(not(feature = "perl"))]
        Language::Perl => None,
    }
}
