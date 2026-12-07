//! Read-only probe: an element's subtree, each element's noun, its SPRE,
//! POSS / POSE and what the built-in AABB makes of it under the confirmed
//! rules.
//!
//! `cargo run --example spatial_subtree -- <db> <word0/word1> [session]`

use std::path::Path;

use e3d_attlib::{db1_dehash, db1_hash};
use e3d_io::core_rules::RuleSet;
use e3d_io::session::SessionSelector;
use e3d_io::spatial::aabb::{BuiltInAabb, ChainComposer};
use e3d_io::spatial::state::ReadState;
use e3d_io::spatial::SpatialState;
use e3d_io::RefNo;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let [_, db, refno, ..] = args.as_slice() else {
        return Err("usage: spatial_subtree <db> <word0/word1> [session]".into());
    };
    let (w0, w1) = refno.split_once('/').ok_or("refno is word0/word1")?;
    let root = RefNo::new(w0.parse().map_err(|e| format!("{e}"))?, w1.parse().map_err(|e| format!("{e}"))?);
    let at = match args.get(3) {
        Some(n) => SessionSelector::Exact(n.parse().map_err(|e| format!("{e}"))?),
        None => SessionSelector::Latest,
    };
    let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31/binaries");
    let state = ReadState::open_from_paths(db, at, &pack.join("desvir.dat"), &pack.join("attlib.dat"))?;
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let built_in = BuiltInAabb::new(rules, &composer);
    let mut stack = vec![(root, 0usize)];
    while let Some((at, depth)) = stack.pop() {
        let noun = state.noun(at).map(|n| db1_dehash(n).unwrap_or_else(|| format!("#{n}"))).unwrap_or_default();
        let attr = |name: &str| match state.attr(at, db1_hash(name)) {
            Ok(Some(value)) => format!("{value:?}"),
            Ok(None) => "-".into(),
            Err(error) => format!("undecodable: {error}"),
        };
        let aabb = built_in.compute(&state, at).map(|o| format!("{o:?}")).unwrap_or_else(|e| e.to_string());
        let shown: Vec<String> = ["SPRE", "CATR", "POS", "ORI", "POSS", "POSE", "ZDIS", "NPOS", "OBST"]
            .iter()
            .map(|name| (name, attr(name)))
            .filter(|(_, value)| value != "-")
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        println!("{:indent$}{at} {noun} {} -> {aabb}", "", shown.join(" "), indent = depth * 2);
        let mut members = state.members(at).unwrap_or_default();
        members.reverse();
        stack.extend(members.into_iter().map(|m| (m, depth + 1)));
    }
    Ok(())
}
