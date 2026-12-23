//! Rebuild branch geometry from a pinned design session without consulting its SPAMAP.
use super::*;
use e3d_io::spatial::aabb::{ChainComposer, FrameOutcome};
use e3d_io::spatial::branch::codec::KDisposition;
use e3d_io::spatial::branch::codec::{BranchCodec, BranchElementOutcome};
use e3d_io::spatial::branch::geometry::BranchGeometry;
use e3d_io::spatial::SpatialState;

pub(super) fn command(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let mut options = HashMap::new();
    let mut catalogues = Vec::new();
    while let Some(flag) = args.next() {
        let value = args.next().ok_or_else(usage)?;
        match flag.as_str() {
            "--catalogue" => catalogues.push(PathBuf::from(value)),
            "--schema" | "--session" | "--refno" | "--db" => {
                if options.insert(flag[2..].to_string(), value).is_some() {
                    return Err(format!("repeated {flag}"));
                }
            }
            _ => return Err(format!("move-space does not take {flag}")),
        }
    }
    required(&options, "schema")?;
    let db = required(&options, "db")?;
    let branch = parse_refno(required(&options, "refno")?)?;
    let session: u32 = required(&options, "session")?
        .parse()
        .map_err(|_| "invalid session")?;
    if session == 0 || catalogues.is_empty() || !branch.is_valid() {
        return Err("expected a branch, session and catalogues".into());
    }
    let pin = || {
        std::iter::once(Path::new(db))
            .chain(catalogues.iter().map(PathBuf::as_path))
            .map(change_facts::hash)
            .collect::<Result<Vec<_>, _>>()
    };
    let hashes = pin()?;
    let (state, source) = open_branch_read_session(db, Some(session), &catalogues, &options)?;
    let rules = e3d_io::core_rules::RuleSet::confirmed();
    if state.sesno() != session || state.noun(branch) != Some(db1_hash("BRAN")) {
        return Err("wrong session or branch".into());
    }
    let owner = state.owner(branch).ok_or("missing PIPE")?;
    if state.noun(owner) != Some(db1_hash("PIPE")) {
        return Err("invalid branch owner".into());
    }
    let composer = ChainComposer::new(rules);
    let frame = match composer
        .world_frame(&state, owner)
        .map_err(|e| e.to_string())?
    {
        FrameOutcome::Frame(frame) => frame,
        _ => return Err(format!("unresolved parent frame {owner}")),
    };
    let geometry = BranchGeometry::new(rules, &source, &composer).with_templates(state.templates());
    let segments = geometry
        .segments(&state, branch)
        .map_err(|e| e.to_string())?;
    if segments
        .iter()
        .any(|s| s.holds.is_err() || s.ends_mm.is_none() || s.spec.is_none())
    {
        return Err("unresolved or disconnected branch segment".into());
    }
    let tubes: Vec<_> = segments.iter().map(tube_segment_json).collect();
    let tree = BranchCodec::new(rules, &source, &composer)
        .with_templates(state.templates())
        .encode_tree(&state, branch, &|_| None)
        .map_err(|e| e.to_string())?;
    let mut records = BTreeMap::new();
    for (id, outcome) in &tree.elements {
        let entries = match outcome {
            BranchElementOutcome::Entries {
                by_k, relied_on, ..
            } if relied_on.is_empty() => {
                let mut values = Vec::new();
                for item in by_k.values() {
                    match item {
                        KDisposition::Write(entry) => values.push(entry_words(entry)),
                        KDisposition::Remove => (),
                        _ => return Err(format!("unsupported spatial disposition for {id}")),
                    }
                }
                values
            }
            _ => return Err(format!("unresolved spatial entries {id}: {outcome:?}")),
        };
        records.insert(id.to_string(), entries);
    }
    let mut seen = HashSet::new();
    let mut mounts = Vec::new();
    for m in source.mounts() {
        if !seen.insert(m.dbno) {
            return Err("duplicate catalogue".into());
        }
        let index = catalogues
            .iter()
            .position(|path| path == &m.path)
            .ok_or("unexpected catalogue")?;
        mounts.push(json!({"dbno":m.dbno,"session":m.sesno,"sha256":hashes[index+1]}));
    }
    if hashes != pin()? || mounts.len() != catalogues.len() {
        return Err("capture inputs changed or missing catalogue".into());
    }
    let result = json!({"format":"move-space/1","db":db,"dbno":branch.dbno(),"session":session,
        "sha256":hashes[0],"catalogues":mounts,"branch":branch.to_string(),"pipe":owner.to_string(),
        "origin_mm":frame.origin_mm,"rotation":frame.rotation,
        "order":tree.order.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "segments":tubes,"entries":records});
    println!(
        "{}",
        serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
    );
    Ok(())
}
