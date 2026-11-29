//! `DbElementParamEnv` as the crates downstream name it.
//!
//! e3d-model and gen-model keep the environment in struct fields, behind
//! references whose lifetime the holder names, and return it from a function
//! that takes two `&DbElement`. None of those shapes compiles once the type
//! takes a lifetime parameter of its own, and nothing else in this crate would
//! notice. The write side's state-backed design host does need such a
//! parameter, so that lives on a second type and `DbElementParamEnv` stays the
//! name 0.5.0 published.
//!
//! This file compiling is most of the test.

use e3d_io::db_element::DbElement;
use e3d_io::record::catalogue_eval::{AttribRef, ParamEnv};
use e3d_io::DbElementParamEnv;

/// The environment owned by a wrapper: e3d-model `catalogue_point.rs` and
/// `hvac_tube.rs`, gen-model `mbd/host.rs` and `mbd/civil_query.rs`.
struct Owning {
    inner: DbElementParamEnv,
}

/// Two borrowed environments under one lifetime the holder names: gen-model
/// `mbd/branch_query/fields.rs` and `mbd/support_geometry.rs`.
struct Borrowing<'a> {
    env: &'a DbElementParamEnv,
    bare_env: Option<&'a DbElementParamEnv>,
}

/// Two borrowed inputs, an owned environment out: e3d-model
/// `catalogue_point.rs::member_env`. With a lifetime parameter on the type the
/// signature would have to say which input the result borrows from, and it
/// borrows from neither.
#[allow(dead_code)]
fn member_env(member: &DbElement, component: &DbElement) -> DbElementParamEnv {
    DbElementParamEnv::new(Some(member.clone()), Some(component.clone()))
}

#[test]
fn the_environment_is_named_without_a_lifetime() {
    let owning = Owning {
        inner: DbElementParamEnv::new(None, None),
    };
    let borrowing = Borrowing {
        env: &owning.inner,
        bare_env: None,
    };
    // With neither host there is nothing to answer, through either holder.
    let angle = AttribRef::named("ANGL");
    assert_eq!(owning.inner.attribute_number(&angle), None);
    assert_eq!(borrowing.env.attribute_number(&angle), None);
    assert!(borrowing.bare_env.is_none());
}
