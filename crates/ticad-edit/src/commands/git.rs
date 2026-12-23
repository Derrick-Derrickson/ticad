//! Git commands (T4.010, REQ_UI_240, ARCH_IO_007): `git.init`, `git.status`, `git.stage`,
//! `git.unstage`, `git.commit` and `git.log`, on the repository that holds the open board. Paths
//! are relative to the repository root. They act on the files on disk and never change the board,
//! so they make no history entry. The ones that walk the tree or the history run as foreground
//! jobs keyed by the command ID, so the status bar shows them and can cancel them.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_core::jobs::JobCtx;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_project::{Change, CommitInfo, FileStatus, Monitor, Vcs, VcsError, VcsRepo, VcsResult};

fn spec(id: &str, title: &str, description: &str, params: Vec<ParamSpec>, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some("File/Git".into());
    s.keywords = id.split('.').chain(["version", "control", "repository"]).map(str::to_owned).collect();
    s.params = params;
    s.example = Some(example.into());
    s
}

/// The directory of the open board.
fn project_dir(e: &Engine) -> Option<PathBuf> {
    let board = e.board_path()?;
    Some(match board.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    })
}

fn open(e: &Engine) -> Result<VcsRepo, Reply> {
    let dir = project_dir(e).ok_or_else(|| Reply::error("no board is open"))?;
    VcsRepo::open(&dir).map_err(fail)
}

fn fail(e: VcsError) -> Reply {
    Reply::error(e.to_string())
}

/// Git sees the saved files, so edits still only in memory are pointed out.
fn warn_unsaved(e: &Engine, mut reply: Reply, mut warnings: Vec<String>) -> Reply {
    if e.session.as_ref().is_some_and(|s| s.unsaved()) {
        warnings.push("the open board has unsaved changes, which Git does not see".to_owned());
    }
    if !warnings.is_empty() {
        reply.warning = Some(warnings.join("\n"));
    }
    reply
}

/// The two status letters of `git status --short`.
fn code(f: &FileStatus) -> String {
    let letter = |c: Option<Change>| match c {
        None => ' ',
        Some(Change::New) => 'A',
        Some(Change::Modified) => 'M',
        Some(Change::Deleted) => 'D',
        Some(Change::TypeChanged) => 'T',
        Some(Change::Conflicted) => 'U',
    };
    if f.staged.is_none() && f.unstaged == Some(Change::New) {
        "??".to_owned()
    } else {
        [letter(f.staged), letter(f.unstaged)].iter().collect()
    }
}

/// `seconds` since the epoch at `offset` minutes from UTC, as `YYYY-MM-DD HH:MM +hhmm`.
fn date(seconds: i64, offset: i32) -> String {
    // A commit can claim any time at all.
    let local = seconds.saturating_add(i64::from(offset) * 60);
    let (days, rest) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let sign = if offset < 0 { '-' } else { '+' };
    let o = offset.unsigned_abs();
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02} {sign}{:02}{:02}", rest / 3600, rest / 60 % 60, o / 60, o % 60)
}

fn short(id: &str) -> &str {
    id.get(..10).unwrap_or(id)
}

fn init(e: &mut Engine, p: &Params) -> Reply {
    let given = p.str("dir").map(str::trim).filter(|s| !s.is_empty()).map(Path::new);
    let dir = match (given, project_dir(e)) {
        (Some(d), Some(project)) => project.join(d),
        (Some(d), None) => d.to_path_buf(),
        (None, Some(project)) => project,
        (None, None) => return Reply::error("no board is open: give the directory"),
    };
    match VcsRepo::init(&dir) {
        Ok(repo) => Reply::text(format!("initialised a Git repository in {}", repo.root().display())),
        Err(e) => fail(e),
    }
}

struct Watch<'a>(&'a JobCtx);

impl Monitor for Watch<'_> {
    fn cancelled(&self) -> bool {
        self.0.cancelled()
    }

    fn progress(&self, done: usize, total: usize) {
        self.0.progress(done, total);
    }
}

/// The repositories whose index a command is changing. A job leaves the commit thread free, so a
/// commit sent before `git.stage` has answered would otherwise miss what is being staged.
static CHANGING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

struct IndexClaim(PathBuf);

impl IndexClaim {
    fn new(repo: &VcsRepo) -> Result<IndexClaim, Reply> {
        let root = repo.root().to_path_buf();
        if !CHANGING.lock().unwrap().insert(root.clone()) {
            return Err(Reply::error("another git command is still changing the index: try again when it has finished"));
        }
        Ok(IndexClaim(root))
    }
}

impl Drop for IndexClaim {
    fn drop(&mut self) {
        CHANGING.lock().unwrap().remove(&self.0);
    }
}

/// `git.status` and `git.log` answer, rather than fail, where there is no repository.
fn query(e: &mut Engine, key: &str, title: &str, unsaved: bool, f: impl FnOnce(&VcsRepo, &dyn Monitor) -> VcsResult<String> + Send + 'static) -> Reply {
    let repo = match project_dir(e).map(|dir| VcsRepo::open(&dir)) {
        None => return Reply::error("no board is open"),
        Some(Err(err @ VcsError::NotARepository(_))) => return Reply::text(err.to_string()),
        Some(Err(err)) => return fail(err),
        Some(Ok(repo)) => repo,
    };
    e.run_job(key, title, move |ctx| f(&repo, &Watch(ctx)), move |e, out| match out {
        Ok(Ok(text)) if unsaved => warn_unsaved(e, Reply::text(text), Vec::new()),
        Ok(Ok(text)) => Reply::text(text),
        Ok(Err(err)) => fail(err),
        Err(err) => Reply::error(err),
    })
}

fn status(e: &mut Engine, _: &Params) -> Reply {
    query(e, "git.status", "Git status", true, |repo, monitor| {
        let files = repo.status_with(monitor)?;
        Ok(if files.is_empty() {
            "nothing to commit, working tree clean".to_owned()
        } else {
            files.iter().map(|f| format!("{} {}", code(f), f.path)).collect::<Vec<_>>().join("\n")
        })
    })
}

fn log(e: &mut Engine, p: &Params) -> Reply {
    let limit = match p.int("limit") {
        Some(n) if n >= 1 => n as usize,
        _ => return Reply::error("git.log limit must be at least 1"),
    };
    query(e, "git.log", "Git log", false, move |repo, monitor| {
        let commits = repo.log_with(limit, monitor)?;
        let line = |c: &CommitInfo| format!("{}  {}  {}  {}", short(&c.id), date(c.time, c.offset_minutes), c.author, c.summary);
        Ok(if commits.is_empty() { "no commits yet".to_owned() } else { commits.iter().map(line).collect::<Vec<_>>().join("\n") })
    })
}

/// `git.stage` and `git.unstage`.
fn index_change(e: &mut Engine, p: &Params, key: &str, title: &str, verb: &'static str, f: fn(&mut VcsRepo, &[&Path], &dyn Monitor) -> VcsResult<usize>) -> Reply {
    let mut repo = match open(e) {
        Ok(r) => r,
        Err(reply) => return reply,
    };
    let path = PathBuf::from(p.str("path").unwrap_or_default());
    if path.as_os_str().is_empty() {
        return Reply::error("the path is empty (use . for the whole repository)");
    }
    let claim = match IndexClaim::new(&repo) {
        Ok(c) => c,
        Err(reply) => return reply,
    };
    e.run_job(
        key,
        title,
        move |ctx| {
            let out = f(&mut repo, &[path.as_path()], &Watch(ctx));
            drop(claim);
            out
        },
        move |e, out| match out {
            Ok(Ok(n)) => {
                let reply = Reply::text(format!("{verb} {n} file{}", if n == 1 { "" } else { "s" }));
                if verb == "staged" { warn_unsaved(e, reply, Vec::new()) } else { reply }
            }
            Ok(Err(err)) => fail(err),
            Err(err) => Reply::error(err),
        },
    )
}

fn commit(e: &mut Engine, p: &Params) -> Reply {
    let mut repo = match open(e) {
        Ok(r) => r,
        Err(reply) => return reply,
    };
    let _claim = match IndexClaim::new(&repo) {
        Ok(c) => c,
        Err(reply) => return reply,
    };
    match repo.commit(p.str("message").unwrap_or_default()) {
        Ok(done) => warn_unsaved(e, Reply::text(format!("committed {}", short(&done.id))), done.warnings),
        Err(e) => fail(e),
    }
}

fn path_param() -> ParamSpec {
    ParamSpec::required("path", ParamType::Text).doc("A file or directory, relative to the repository root; `.` is the whole repository.")
}

/// Register the `git.*` commands.
pub fn register(r: &mut Registry) -> Result<(), String> {
    r.register(
        spec(
            "git.init",
            "Initialise Git Repository",
            "Create a Git repository in the directory of the open board, or in the given directory.",
            vec![ParamSpec::optional_keep("dir", ParamType::Text).doc("The directory, relative to the open board's; its own by default.")],
            "git.init",
        ),
        Box::new(init),
    )?;

    let mut s = spec("git.status", "Git Status", "List the files of the repository that differ from the last commit, with the two status letters of Git.", Vec::new(), "git.status");
    s.read_only = true;
    s.long = true;
    r.register(s, Box::new(status))?;

    let mut s = spec("git.stage", "Git Stage", "Stage the changes of a file or directory for the next commit.", vec![path_param()], "git.stage .");
    s.long = true;
    r.register(s, Box::new(|e: &mut Engine, p: &Params| index_change(e, p, "git.stage", "Git stage", "staged", |r, paths, m| r.stage_with(paths, m))))?;

    let mut s = spec("git.unstage", "Git Unstage", "Take the changes of a file or directory out of the next commit, leaving the files as they are.", vec![path_param()], "git.unstage .");
    s.long = true;
    r.register(s, Box::new(|e: &mut Engine, p: &Params| index_change(e, p, "git.unstage", "Git unstage", "unstaged", |r, paths, m| r.unstage_with(paths, m))))?;

    r.register(
        spec(
            "git.commit",
            "Git Commit",
            "Commit the staged changes, with the author from the Git configuration.",
            vec![ParamSpec::required("message", ParamType::Text).doc("The commit message.")],
            "git.commit \"Move U1\"",
        ),
        Box::new(commit),
    )?;

    let mut s = spec(
        "git.log",
        "Git Log",
        "List the commits of the current branch, newest first.",
        vec![ParamSpec::optional("limit", ParamType::Int, Value::Int(50)).doc("The most commits to list.")],
        "git.log",
    );
    s.read_only = true;
    s.long = true;
    r.register(s, Box::new(log))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_civil_dates_at_the_offset() {
        assert_eq!(date(0, 0), "1970-01-01 00:00 +0000");
        assert_eq!(date(951_868_799, 0), "2000-02-29 23:59 +0000");
        assert_eq!(date(0, -90), "1969-12-31 22:30 -0130");
        assert_eq!(date(1_800_000_000, 330), "2027-01-15 13:30 +0530");
        assert!(date(i64::MAX, 60).ends_with("+0100"));
        assert!(date(i64::MIN, -60).ends_with("-0100"));
    }
}
