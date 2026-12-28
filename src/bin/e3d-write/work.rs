//! Line-oriented local working session. Each input line is one request and
//! gets one flushed response. Only an explicit save can publish a session.
use super::{default_schema_31, json, BTreeMap, ExitCode, Path, SessionRequest, Value, DEFAULT_USER};
use e3d_io::write::{WorkMark, WorkingSession};
use std::io::{self, BufRead, Write};

struct Driver {
    work: WorkingSession,
    marks: BTreeMap<String, WorkMark>,
    allow_save: bool,
}

impl Driver {
    fn execute(&mut self, line: &str, request: &SessionRequest<'_>) -> Result<Value, String> {
        let (action, value) =
            e3d_io::write::BatchSpec::parse_work_command(line).map_err(|e| e.to_string())?;
        let arg = &value;
        let flag = arg == true;
        let ids = || -> Result<Vec<u64>, String> {
            serde_json::from_value(arg.clone()).map_err(|e| e.to_string())
        };
        let mark_name = || {
            arg.as_str()
                .filter(|s| !s.is_empty())
                .ok_or("expected a mark name")
        };
        let error = |e: e3d_io::write::WorkError| e.to_string();
        match action.as_str() {
            // Feed the original bytes to the order-preserving batch parser.
            "ops" => Ok(json!({"batch":self.work.append(line).map_err(error)?})),
            "latest" if flag => Ok(json!(self.work.latest_session().map_err(error)?)),
            "find" => Ok(json!(self
                .work
                .find_by_name(arg.as_str().ok_or("expected a name")?)
                .map_err(error)?
                .map(|id| id.to_string()))),
            "preview_name" => Ok(self
                .work
                .preview_name(arg.as_str().ok_or("expected a name")?, request)
                .map_err(error)?
                .to_json()),
            "preview_element" => {
                let id = super::parse_refno_text(arg.as_str().ok_or("expected a RefNo")?)?;
                Ok(self
                    .work
                    .preview_element(id, request)
                    .map_err(error)?
                    .to_json())
            }
            "status" if flag => Ok(Value::Null),
            "undo" if flag => Ok(json!(self.work.undo())),
            "redo" if flag => Ok(json!(self.work.redo())),
            "mark" => {
                let name = mark_name()?;
                if self.marks.contains_key(name) {
                    return Err("duplicate mark".into());
                }
                self.marks.insert(name.into(), self.work.mark());
                Ok(Value::Null)
            }
            "restore" => {
                let m = self.marks.get(mark_name()?).ok_or("unknown mark")?;
                self.work.restore(m).map_err(error)?;
                Ok(Value::Null)
            }
            "discard" => {
                if flag {
                    self.work.discard().map_err(error)?;
                } else {
                    self.work.discard_batches(&ids()?).map_err(error)?;
                }
                self.marks.clear();
                Ok(Value::Null)
            }
            "preview" if flag => Ok(json!({"next":self.work.preview(request).map_err(error)?})),
            "save" | "save_all_but" => {
                if !self.allow_save {
                    return Err("publication requires --allow-save".into());
                }
                let commit = match (action.as_str(), flag) {
                    ("save", true) => self.work.save(request),
                    ("save", false) => self.work.save_batches(&ids()?, request),
                    _ => self.work.save_all_but(&ids()?, request),
                }
                .map_err(error)?;
                self.marks.clear();
                Ok(json!({"published":commit.report.written.sesno,
                    "merged_onto":commit.merged_onto,
                    "reminted":commit.reminted.iter().map(|(a,b)|[a.to_string(),b.to_string()]).collect::<Vec<_>>()}))
            }
            _ => Err("unknown action or invalid argument".into()),
        }
    }
}

fn run(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let mut options = BTreeMap::new();
    let mut allow_save = false;
    let mut compact = false;
    let mut writer_wins = false;
    while let Some(flag) = args.next() {
        if flag == "--widen-compact" && !compact {
            compact = true;
            continue;
        }
        if flag == "--writer-wins" && !writer_wins {
            writer_wins = true;
            continue;
        }
        if flag == "--allow-save" && !allow_save {
            allow_save = true;
            continue;
        }
        if !matches!(flag.as_str(), "--db" | "--schema" | "--user" | "--comment")
            || options.contains_key(&flag)
        {
            return Err(format!("unexpected or repeated option {flag}"));
        }
        let value = args
            .next()
            .filter(|s| !s.starts_with("--"))
            .ok_or_else(|| format!("missing {flag} value"))?;
        options.insert(flag, value);
    }
    let db = options.get("--db").ok_or("missing --db")?;
    let schema = options
        .get("--schema")
        .map(String::as_str)
        .unwrap_or_else(|| default_schema_31());
    let request = SessionRequest {
        user: options
            .get("--user")
            .map(String::as_str)
            .unwrap_or(DEFAULT_USER),
        comment: options.get("--comment").map(String::as_str).unwrap_or(""),
        clock: None,
    };
    let mut work =
        WorkingSession::open(Path::new(db), Path::new(schema)).map_err(|e| e.to_string())?;
    if compact {
        work.enable_compact_widening().map_err(|e| e.to_string())?;
    }
    if writer_wins {
        work.set_on_clash(e3d_io::write::OnClash::WriterWins)
            .map_err(|e| e.to_string())?;
    }
    let mut driver = Driver {
        work,
        marks: BTreeMap::new(),
        allow_save,
    };
    let mut stdout = io::stdout().lock();
    for (i, line) in io::stdin().lock().lines().enumerate() {
        let line = line.map_err(|e| e.to_string())?;
        let result = driver
            .execute(&line, &request)
            .map_err(|e| format!("line {}: {e}", i + 1))?;
        let reply = json!({"status":"ok","line":i+1,"result":result,"dbno":driver.work.dbno(),
            "base":driver.work.base_session(),"pending":driver.work.pending_ids().collect::<Vec<_>>()});
        writeln!(stdout, "{reply}")
            .and_then(|_| stdout.flush())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(super) fn command(args: impl Iterator<Item = String>) -> ExitCode {
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            let _ = writeln!(
                io::stdout(),
                "{}",
                json!({"status":"error","reason":reason,"replay_allowed":false})
            );
            ExitCode::FAILURE
        }
    }
}
