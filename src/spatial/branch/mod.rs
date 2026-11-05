//! Branch trees: the read side the SPAMAP writer is checked against
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, requirement 2).
//!
//! Nothing here is in `src/write/`: the corpus checks that gate the first
//! branch write run this code before any write-side commit exists, and the
//! write side then runs the same arithmetic over its batch end state.
//!
//! [`catalogue::CatalogueSource`] is the only door to a catalogue database.
//! The design database itself is never mounted there: its state has to come
//! from [`super::SpatialState`], or the write side would read the previous
//! session instead of the batch's end state.

pub mod catalogue;
#[doc(hidden)]
pub mod design_host;

use std::fmt;

use crate::refno::RefNo;

/// A catalogue reference that does not resolve: which element asked, which
/// attribute, which value, and where the chain stopped
/// (requirement 2.5, requirement 6.8).
///
/// The four fields are exactly what a refusal has to name, so a caller never
/// has to reconstruct them from a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogueUnreachable {
    /// The element the reference was read from.
    pub element: RefNo,
    /// The reference attribute (`SPRE`, `LSTU`, `LSRO`, `HSTU`, `HSRO`, …).
    pub attr: &'static str,
    /// The value stored in that attribute.
    pub value: RefNo,
    /// Which of the three ways it failed.
    pub cause: CatalogueBreak,
}

/// Where a catalogue chain stopped.
///
/// Three cases, because they need three different answers from the caller: a
/// database nobody mounted, an element that is not in the database it names,
/// and a link that broke part way along a chain.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogueBreak {
    /// The value's database number is not one of the mounted databases.
    NotMounted { dbno: u32 },
    /// The database is mounted and indexes no such element.
    NoSuchElement { refno: RefNo },
    /// The chain broke at an element that is not in its database.
    BrokenLink { at: RefNo, attr: &'static str },
}

impl fmt::Display for CatalogueBreak {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotMounted { dbno } => write!(f, "database {dbno} is not mounted"),
            Self::NoSuchElement { refno } => write!(f, "{refno} is not in its database"),
            Self::BrokenLink { at, attr } => {
                write!(f, "the chain breaks at {at} on {attr}")
            }
        }
    }
}

impl fmt::Display for CatalogueUnreachable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {} = {} is unreachable: {}",
            self.element, self.attr, self.value, self.cause
        )
    }
}

impl std::error::Error for CatalogueUnreachable {}
