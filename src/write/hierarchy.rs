//! Table-driven E3D parent-child hierarchy guard used by project-level writes.

/// Error raised when a requested child noun cannot be created under a parent noun.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HierarchyError {
    #[error(
        "{child_noun} 必须挂在 {allowed} 下，不能挂在 {parent_noun} 下",
        allowed = .allowed_parents.join(" / ")
    )]
    InvalidOwner {
        child_noun: String,
        parent_noun: String,
        allowed_parents: &'static [&'static str],
    },
}

const BRAN_PARENTS: &[&str] = &["PIPE"];
const ZONE_CHILDREN_PARENTS: &[&str] = &["ZONE"];
const SITE_PARENTS: &[&str] = &["WORL"];
const ZONE_PARENTS: &[&str] = &["SITE"];
const NOZZ_PARENTS: &[&str] = &["EQUI", "SUBE"];
const GPWL_PARENTS: &[&str] = &["WORL"];
const GPSET_PARENTS: &[&str] = &["GPWL"];
const GPITEM_PARENTS: &[&str] = &["GPSET"];
const BRAN_MEMBER_PARENTS: &[&str] = &["BRAN"];

const ALLOWED_OWNERS: &[(&str, &[&str])] = &[
    ("SITE", SITE_PARENTS),
    ("ZONE", ZONE_PARENTS),
    ("PIPE", ZONE_CHILDREN_PARENTS),
    ("EQUI", ZONE_CHILDREN_PARENTS),
    ("STRU", ZONE_CHILDREN_PARENTS),
    ("HVAC", ZONE_CHILDREN_PARENTS),
    ("CWAY", ZONE_CHILDREN_PARENTS),
    ("BRAN", BRAN_PARENTS),
    ("NOZZ", NOZZ_PARENTS),
    ("GPWL", GPWL_PARENTS),
    ("GPSET", GPSET_PARENTS),
    ("GPITEM", GPITEM_PARENTS),
    ("FTUB", BRAN_MEMBER_PARENTS),
    ("ELBO", BRAN_MEMBER_PARENTS),
    ("BEND", BRAN_MEMBER_PARENTS),
    ("TEE", BRAN_MEMBER_PARENTS),
    ("FLAN", BRAN_MEMBER_PARENTS),
    ("VALV", BRAN_MEMBER_PARENTS),
    ("GASK", BRAN_MEMBER_PARENTS),
    ("REDU", BRAN_MEMBER_PARENTS),
    ("INST", BRAN_MEMBER_PARENTS),
    ("OLET", BRAN_MEMBER_PARENTS),
    ("CAP", BRAN_MEMBER_PARENTS),
    ("COUP", BRAN_MEMBER_PARENTS),
    ("UNIO", BRAN_MEMBER_PARENTS),
    ("ATTA", BRAN_MEMBER_PARENTS),
    ("TRAP", BRAN_MEMBER_PARENTS),
    ("FILT", BRAN_MEMBER_PARENTS),
    ("PCOM", BRAN_MEMBER_PARENTS),
    ("SHU", BRAN_MEMBER_PARENTS),
    ("FBLI", BRAN_MEMBER_PARENTS),
    ("VTWA", BRAN_MEMBER_PARENTS),
    ("VFWA", BRAN_MEMBER_PARENTS),
    ("CROSS", BRAN_MEMBER_PARENTS),
    ("WELD", BRAN_MEMBER_PARENTS),
];

/// Validate that `child_noun` is allowed directly under `parent_noun` in E3D.
pub fn validate_parent_child(parent_noun: &str, child_noun: &str) -> Result<(), HierarchyError> {
    let parent = parent_noun.trim().to_ascii_uppercase();
    let child = child_noun.trim().to_ascii_uppercase();
    if let Some((_, allowed)) = ALLOWED_OWNERS.iter().find(|(c, _)| *c == child) {
        if allowed.contains(&parent.as_str()) {
            return Ok(());
        }
        return Err(HierarchyError::InvalidOwner {
            child_noun: child,
            parent_noun: parent,
            allowed_parents: allowed,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_pipe_for_branch_and_branch_for_members() {
        assert_eq!(validate_parent_child("PIPE", "BRAN"), Ok(()));
        assert!(matches!(
            validate_parent_child("ZONE", "BRAN"),
            Err(HierarchyError::InvalidOwner {
                allowed_parents: &["PIPE"],
                ..
            })
        ));
        assert!(matches!(
            validate_parent_child("SITE", "BRAN"),
            Err(HierarchyError::InvalidOwner { .. })
        ));
        assert_eq!(validate_parent_child("BRAN", "FTUB"), Ok(()));
        assert_eq!(validate_parent_child("BRAN", "ELBO"), Ok(()));
        assert!(matches!(
            validate_parent_child("PIPE", "FTUB"),
            Err(HierarchyError::InvalidOwner {
                allowed_parents: &["BRAN"],
                ..
            })
        ));
    }
}
