pub(crate) mod attr_formula;
pub mod attlib_metadata;
pub mod core_rules;
pub mod dabacon_tags;
pub mod db_element;
mod db_element_cache;
pub mod db_param_env;
#[doc(hidden)]
pub mod design_host;
pub mod element_name;
pub mod engine;
pub mod error;
pub(crate) mod fast_hash;
pub mod index;
pub mod mdb;
pub mod meta;
pub mod page;
pub mod picture;
pub mod read_stats;
pub mod record;
pub mod refno;
pub mod schema;
pub mod schema_compile;
pub mod session;
pub mod spatial;
pub mod tty;
pub mod uda_catalog;
pub mod write;

pub use dabacon_tags::{
    project_dabacon_tags, DatabaseDabaconTagReport, ProjectDabaconTagIssue,
    ProjectDabaconTagReport, SessionDabaconTag,
};
pub use db_element::{
    DbElement, DbElementError, DbFilePin, DbFileResolver, DbSet, ElementCacheStats, MemberCursor,
};
pub use db_param_env::DbElementParamEnv;
pub use element_name::{ElementName, NameLink};
pub use engine::{
    database_header_diagnostics, DatabaseHeaderDiagnostics, ElementScan, ReadOnlyEngine, ScanTier,
    ScannedElement,
};
pub use error::E3dReaderError;
pub use meta::{DbDescriptor, FileInfo};
pub use page::{PageHeader, PageType};
pub use refno::{PageAddress, RefNo};
pub use schema::{
    bundled_schema_root, database_version_evidence, project_database_paths,
    project_version_evidence, DatabaseVersionEvidence, E3dVersion, SchemaError, SchemaPack,
    VersionEvidenceSource, E3D210, E3D31,
};
#[allow(deprecated)]
pub use schema::{detect_database_version, detect_project_version};
pub mod noun_catalog;

/// Where this crate's unit tests read the sample projects from: the same
/// definition the integration tests use, so one pair of variables moves both.
#[cfg(test)]
#[path = "../tests/common/sample_roots.rs"]
pub(crate) mod sample_roots;

/// This crate's version as its manifest states it, for a report that has to
/// say which reader produced it.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
