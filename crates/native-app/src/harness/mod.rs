//! The UI harness (`--features harness`): opens every route, settings tab
//! and dialog of the real window on a fixture session, with no backend (so
//! no network, no account, no database), and fails on any panic, a debug
//! assertion included (an unknown palette colour is one). Each case leaves a
//! screenshot for the visual pass, rendered from the window's own scene
//! (`Window::render_to_image`), never from the screen.
//!
//! ```text
//! vrcx-0-native --harness <out-dir> [--fixture <dir>] [--only <text>] [--from <n>]
//! ```
//!
//! The supervisor (that command) runs the cases in a child process and starts
//! a new child after the case a crash stopped at, so one panic does not hide
//! the rest. Output in `<out-dir>`:
//! - `report.jsonl`: one line per case (`ok`, `panic` with its message, or
//!   `crash` when the child died without a panic message);
//! - `NNN-<case>.png`: the window after the case settled;
//! - `summary.md`: the failures, then every case.
//!
//! `--big` times the pages on a very large made-up account instead ([`perf`]).
//!
//! Cases live in [`cases`], the fixture session in [`fixture`].

mod cases;
mod fixture;
mod own_desktop;
pub mod perf;
mod runner;
mod sampler;
mod synthetic;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

/// The parsed `--harness` arguments.
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub out: PathBuf,
    /// Run only the cases whose name contains this.
    pub only: Option<String>,
    /// The first case index to run.
    pub from: usize,
    /// Set in the child process the supervisor starts.
    pub child: bool,
    /// `--fixture <dir>`: runtime events to replay (see [`fixture`]).
    pub fixture: Option<PathBuf>,
    /// `--live`: the real backend, signed in with the profile in
    /// `--data-dir` (which must be a copy, never the real profile).
    pub live: bool,
    /// `--big`: times the pages on the profile in `--data-dir`, which the
    /// `big_profile` example wrote (see [`perf`]).
    pub big: bool,
    /// `--profile`: with `--big`, also where the time goes ([`sampler`]).
    pub profile: bool,
    /// `--data-dir <dir>`: passed on to the child, which the backend reads.
    pub data_dir: Option<PathBuf>,
}

impl Options {
    /// `--harness <out>` and its flags; `None` when the app runs normally.
    pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Option<Self> {
        let mut args = args.into_iter().skip(1);
        let mut options: Option<Options> = None;
        let mut rest = Vec::new();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--harness" => {
                    options = Some(Options {
                        out: PathBuf::from(args.next()?),
                        ..Default::default()
                    })
                }
                _ => rest.push(arg),
            }
        }
        let mut options = options?;
        let mut rest = rest.into_iter();
        while let Some(arg) = rest.next() {
            match arg.as_str() {
                "--only" => options.only = rest.next(),
                "--from" => options.from = rest.next()?.parse().ok()?,
                "--child" => options.child = true,
                "--fixture" => options.fixture = rest.next().map(PathBuf::from),
                "--live" => options.live = true,
                "--big" => options.big = true,
                "--profile" => options.profile = true,
                "--data-dir" => options.data_dir = rest.next().map(PathBuf::from),
                _ => {}
            }
        }
        Some(options)
    }

    fn child_args(&self, from: usize) -> Vec<String> {
        let mut args = vec![
            "--harness".to_string(),
            self.out.display().to_string(),
            "--child".into(),
            "--from".into(),
            from.to_string(),
        ];
        if let Some(fixture) = &self.fixture {
            args.push("--fixture".into());
            args.push(fixture.display().to_string());
        }
        if let Some(only) = &self.only {
            args.push("--only".into());
            args.push(only.clone());
        }
        if self.live {
            args.push("--live".into());
        }
        if let Some(dir) = &self.data_dir {
            args.push("--data-dir".into());
            args.push(dir.display().to_string());
        }
        args
    }
}

/// Runs the harness when the arguments ask for it; returns the process exit
/// code then, `None` for a normal start.
pub fn main_if_requested() -> Option<i32> {
    let options = Options::parse(std::env::args())?;
    // Before anything makes a window.
    if options.child || options.big {
        if let Err(error) = own_desktop::enter() {
            eprintln!("harness: {error}");
            return Some(2);
        }
    }
    Some(if options.big {
        perf::run(options)
    } else if options.child {
        runner::run_child(options)
    } else {
        supervise(&options)
    })
}

/// One `report.jsonl` line.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Outcome {
    pub index: usize,
    pub name: String,
    /// `ok`, `panic` or `crash`.
    pub status: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub message: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub screenshot: String,
}

fn report_path(out: &Path) -> PathBuf {
    out.join("report.jsonl")
}

/// `progress.txt`: the index of the case the child is on.
fn progress_path(out: &Path) -> PathBuf {
    out.join("progress.txt")
}

static REPORT_LOCK: Mutex<()> = Mutex::new(());

/// Appends one line to the report.
pub fn record(out: &Path, outcome: &Outcome) {
    let _guard = REPORT_LOCK.lock();
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(report_path(out))
    {
        let _ = writeln!(
            file,
            "{}",
            serde_json::to_string(outcome).unwrap_or_default()
        );
    }
}

fn read_report(out: &Path) -> Vec<Outcome> {
    std::fs::read_to_string(report_path(out))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// A `--live` run signs in and writes to its data folder: it must run on a
/// copy given with `--data-dir`, never on the profile the app normally uses.
pub(crate) fn live_profile_is_a_copy() -> bool {
    match vrcx_0_platform::app_paths::resolve_app_data_dir() {
        Ok(dirs) if dirs.cli_dir.is_some() && dirs.current_dir != dirs.default_dir => true,
        Ok(_) => {
            eprintln!(
                "harness: --live needs --data-dir <a copy of the profile>, never the real one"
            );
            false
        }
        Err(error) => {
            eprintln!("harness: data directory: {error}");
            false
        }
    }
}

/// The supervisor: children until every selected case has a line.
fn supervise(options: &Options) -> i32 {
    if let Err(error) = std::fs::create_dir_all(&options.out) {
        eprintln!("harness: {}: {error}", options.out.display());
        return 2;
    }
    if options.from == 0 {
        let _ = std::fs::remove_file(report_path(&options.out));
    }
    if options.live && !live_profile_is_a_copy() {
        return 2;
    }
    let selected: Vec<_> = cases::selected(options.only.as_deref())
        .into_iter()
        .filter(|(_, case)| !options.live || cases::live_safe(case))
        .collect();
    let Ok(exe) = std::env::current_exe() else {
        eprintln!("harness: no executable path");
        return 2;
    };
    let mut from = options.from;
    while let Some(next) = selected.iter().find(|(i, _)| *i >= from).map(|(i, _)| *i) {
        let _ = std::fs::remove_file(progress_path(&options.out));
        let status = Command::new(&exe).args(options.child_args(next)).status();
        let reported: Vec<usize> = read_report(&options.out)
            .into_iter()
            .map(|o| o.index)
            .collect();
        if status.as_ref().is_ok_and(|s| s.success()) {
            break;
        }
        // The case the child was on when it died.
        let stopped = std::fs::read_to_string(progress_path(&options.out))
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(next);
        if !reported.contains(&stopped) {
            let name = selected
                .iter()
                .find(|(i, _)| *i == stopped)
                .map(|(_, c)| c.name())
                .unwrap_or_default();
            record(
                &options.out,
                &Outcome {
                    index: stopped,
                    name,
                    status: "crash".into(),
                    message: match &status {
                        Ok(status) => format!("child exited: {status}"),
                        Err(error) => format!("child did not start: {error}"),
                    },
                    screenshot: String::new(),
                },
            );
        }
        from = stopped + 1;
    }
    let outcomes = read_report(&options.out);
    let failures: Vec<&Outcome> = outcomes.iter().filter(|o| o.status != "ok").collect();
    let _ = std::fs::write(options.out.join("summary.md"), summary(&outcomes));
    println!(
        "harness: {} cases, {} failed; report in {}",
        outcomes.len(),
        failures.len(),
        options.out.display()
    );
    i32::from(!failures.is_empty())
}

/// `summary.md`.
fn summary(outcomes: &[Outcome]) -> String {
    let mut text = String::from("# Native UI harness\n\n");
    let failures: Vec<&Outcome> = outcomes.iter().filter(|o| o.status != "ok").collect();
    text.push_str(&format!(
        "{} cases, {} failed.\n\n## Failures\n\n",
        outcomes.len(),
        failures.len()
    ));
    if failures.is_empty() {
        text.push_str("None.\n");
    }
    for o in &failures {
        text.push_str(&format!(
            "- `{:03}` {} — **{}**: {}\n",
            o.index,
            o.name,
            o.status,
            o.message.lines().next().unwrap_or_default()
        ));
    }
    text.push_str("\n## Cases\n\n");
    for o in outcomes {
        text.push_str(&format!("- `{:03}` {} — {}\n", o.index, o.name, o.status));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        std::iter::once("vrcx-0-native")
            .chain(list.iter().copied())
            .map(String::from)
            .collect()
    }

    #[test]
    fn parses_only_with_the_harness_flag() {
        assert!(Options::parse(args(&[])).is_none());
        assert!(Options::parse(args(&["--only", "feed"])).is_none());
        let o = Options::parse(args(&["--harness", "out", "--only", "feed", "--from", "3"]))
            .expect("options");
        assert_eq!(o.out, PathBuf::from("out"));
        assert_eq!(o.only.as_deref(), Some("feed"));
        assert_eq!(o.from, 3);
        assert!(!o.child);
        let child = Options::parse(std::iter::once("exe".to_string()).chain(o.child_args(5)))
            .expect("child");
        assert!(child.child);
        assert_eq!(child.from, 5);
        assert_eq!(child.only.as_deref(), Some("feed"));
    }

    #[test]
    fn summary_lists_failures_first() {
        let outcomes = vec![
            Outcome {
                index: 0,
                name: "route:feed".into(),
                status: "ok".into(),
                message: String::new(),
                screenshot: String::new(),
            },
            Outcome {
                index: 1,
                name: "route:search".into(),
                status: "panic".into(),
                message: "unknown colour x\nmore".into(),
                screenshot: String::new(),
            },
        ];
        let text = summary(&outcomes);
        assert!(text.contains("2 cases, 1 failed"));
        assert!(text.contains("route:search — **panic**: unknown colour x\n"));
    }
}
