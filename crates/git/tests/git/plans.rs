//! What every operation asks git, whatever git answers (S3): each run is `git -C <root>` with
//! the fixed prefix; a person's path reaches git only after `--`, as itself while nothing is
//! hidden and as `:(literal)<path>` with pathspec magic on otherwise; every operation ends, in a
//! bounded number of runs; and the batches cover the paths in order, each under its budget.

use localixd_contracts::ext::files::Root;
use localixd_contracts::ext::git::{BranchName, CommitMessage, LogLimit, LogSkip};
use localixd_git::{
    Answer, BATCH_BYTES, Branches, Checkout, Commit, Diff, Discard, Exit, GitError, GitPath, Hide,
    Log, Op, Pathspecs, Plan, Stage, Status, Step, Unstage, batches,
};
use proptest::prelude::*;

use super::support::entry;

const ROOT: &str = "/work/repo";
const TOP: &str = "/work/repo\n";

/// One answer of a scripted git.
fn answer() -> impl Strategy<Value = Answer> {
    let exit = prop_oneof![
        Just(Exit::Code(0)),
        Just(Exit::Code(1)),
        Just(Exit::Code(128)),
        Just(Exit::Stopped)
    ];
    let out = prop::sample::select(vec!["", TOP, "-p0\0:(glob)*\0", "abc123\n", "x\0y\0"]);
    let err = prop::sample::select(vec![
        "",
        "fatal: not a git repository (or any of the parent directories): .git",
        "error: Your local changes would be overwritten by checkout:\n\ta.txt\nAborting",
    ]);
    (exit, out, err, any::<bool>()).prop_map(|(exit, out, err, cut)| Answer {
        exit,
        out: out.as_bytes().to_vec(),
        err: err.as_bytes().to_vec(),
        cut,
    })
}

/// The paths a person names: some look like options, globs or pathspec magic.
fn person_paths() -> Vec<GitPath> {
    ["-p0", ":(glob)*", "*.txt", "dir/a b.txt"]
        .iter()
        .map(|path| GitPath::from(&entry(path)))
        .chain([GitPath::root()])
        .collect()
}

/// What every plan must say, given the person's paths it may name.
fn holds(plan: &Plan, named: &[&str]) -> Result<(), TestCaseError> {
    let args: Vec<&str> = plan.args().collect();
    prop_assert_eq!(
        &args[..5],
        &[
            "-C",
            ROOT,
            "-c",
            "core.quotepath=false",
            "--no-optional-locks"
        ]
    );
    let dashes = args.iter().position(|arg| *arg == "--");
    for (at, arg) in args.iter().enumerate().skip(5) {
        let person = named
            .iter()
            .any(|path| arg == path || arg.strip_prefix(":(literal)") == Some(*path));
        if person {
            prop_assert!(
                dashes.is_some_and(|dashes| at > dashes),
                "{arg} before --: {args:?}"
            );
        }
        if named.contains(arg) {
            prop_assert_eq!(
                plan_reading(plan),
                "1",
                "a raw path only with literal paths: {:?}",
                args
            );
        }
        if arg.starts_with(":(") && dashes.is_some_and(|dashes| at > dashes) && !named.contains(arg)
        {
            prop_assert_eq!(
                plan_reading(plan),
                "0",
                "magic only with magic on: {:?}",
                args
            );
        }
    }
    prop_assert!(plan.limit() > 0 && !plan.deadline().is_zero());
    Ok(())
}

fn plan_reading(plan: &Plan) -> String {
    let base = Vec::new();
    plan.environment(&base)
        .find(|(name, _)| *name == "GIT_LITERAL_PATHSPECS")
        .map_or_else(String::new, |(_, value)| {
            value.to_string_lossy().into_owned()
        })
}

/// Drives `step` with `answers` (cycled), checking each plan; the number of runs it took.
fn drive<O: Op>(
    mut step: Step<O>,
    answers: &[Answer],
    named: &[&str],
) -> Result<(usize, Option<GitError>), TestCaseError> {
    let mut runs = 0;
    loop {
        match step {
            Step::Run(plan, op) => {
                holds(&plan, named)?;
                let answer = answers[runs % answers.len()].clone();
                runs += 1;
                prop_assert!(runs <= 32, "an operation that does not end");
                step = op.ran(answer);
            }
            Step::Done(result) => return Ok((runs, result.err())),
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    #[test]
    fn every_operation_asks_only_what_it_may_and_ends(answers in prop::collection::vec(answer(), 1..12), hidden in any::<bool>()) {
        let root = Root::try_from(ROOT.to_owned()).unwrap();
        let hide = if hidden { Hide::new(["/work/repo/.localixd/daemon.db".to_owned()]) } else { Hide::nothing() };
        let paths = person_paths();
        let named: Vec<&str> = paths.iter().map(GitPath::as_str).collect();
        let message = CommitMessage::try_from("-m --amend".to_owned()).unwrap();
        let branch = BranchName::try_from("feature".to_owned()).unwrap();
        drive(Status::start(&root, &hide), &answers, &named)?;
        drive(Diff::start(&root, &entry("-p0"), false, &hide), &answers, &named)?;
        drive(Diff::start(&root, &entry(":(glob)*"), true, &hide), &answers, &named)?;
        drive(Branches::start(&root), &answers, &named)?;
        drive(Log::start(&root, LogSkip::new(3).unwrap(), LogLimit::new(7).unwrap()), &answers, &named)?;
        drive(Stage::start(&root, &paths, &hide), &answers, &named)?;
        drive(Unstage::start(&root, &paths, &hide), &answers, &named)?;
        drive(Commit::start(&root, &message), &answers, &named)?;
        drive(Checkout::start(&root, &branch), &answers, &named)?;
        drive(Discard::start(&root, &paths, &hide), &answers, &named)?;
    }

    #[test]
    fn batches_cover_the_paths_in_order_each_within_its_budget(lengths in prop::collection::vec(1..40_000_usize, 0..20)) {
        let paths: Vec<String> = lengths.iter().enumerate().map(|(n, len)| format!("{n}{}", "x".repeat(*len))).collect();
        let runs = batches(paths.iter().map(String::as_str));
        let flat: Vec<&str> = runs.iter().flatten().copied().collect();
        prop_assert_eq!(flat, paths.iter().map(String::as_str).collect::<Vec<_>>());
        for run in &runs {
            prop_assert!(!run.is_empty());
            let size: usize = run.iter().map(|path| path.len() + 1).sum();
            // Over the budget only as one path that is longer than it alone.
            prop_assert!(size <= BATCH_BYTES + 1 || run.len() == 1, "{size}");
        }
    }
}

#[test]
fn nothing_hidden_asks_for_no_top_and_reads_paths_literally() {
    let root = Root::try_from(ROOT.to_owned()).unwrap();
    let Step::Run(plan, _) = Stage::start(&root, &person_paths(), &Hide::nothing()) else {
        panic!("stage runs git");
    };
    let args: Vec<&str> = plan.args().collect();
    assert_eq!(
        &args[5..],
        [
            "add",
            "-A",
            "--",
            "-p0",
            ":(glob)*",
            "*.txt",
            "dir/a b.txt",
            "."
        ]
    );
    assert_eq!(plan_reading(&plan), "1");
    let hide = Hide::new(["/work/repo/.localixd/daemon.db".to_owned()]);
    let Step::Run(locate, stage) = Stage::start(&root, &person_paths(), &hide) else {
        panic!("stage asks for the top");
    };
    assert_eq!(
        locate.args().skip(5).collect::<Vec<_>>(),
        ["rev-parse", "--show-toplevel"]
    );
    let top = Answer {
        exit: Exit::Code(0),
        out: TOP.as_bytes().to_vec(),
        err: Vec::new(),
        cut: false,
    };
    let Step::Run(plan, _) = stage.ran(top) else {
        panic!("then it stages")
    };
    let args: Vec<&str> = plan.args().skip(5).collect();
    assert_eq!(args[..4], ["add", "-A", "--", ":(literal)-p0"]);
    assert_eq!(
        args.last(),
        Some(&":(exclude,literal)/work/repo/.localixd/daemon.db")
    );
    assert_eq!(plan_reading(&plan), "0");
    let _: Pathspecs = Pathspecs::Magic;
}

#[test]
fn the_environment_drops_every_git_variable_and_the_locale() {
    let base: Vec<(std::ffi::OsString, std::ffi::OsString)> = [
        ("PATH", "/bin"),
        ("GIT_DIR", "/elsewhere"),
        ("GIT_WORK_TREE", "/elsewhere"),
        ("LC_ALL", "fr_FR"),
        ("HOME", "/home/p"),
    ]
    .iter()
    .map(|(name, value)| ((*name).into(), (*value).into()))
    .collect();
    let root = Root::try_from(ROOT.to_owned()).unwrap();
    let Step::Run(plan, _) = Branches::start(&root) else {
        panic!()
    };
    let env: Vec<(String, String)> = plan
        .environment(&base)
        .map(|(name, value)| {
            (
                name.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        })
        .collect();
    // An environment is a set of names: their order means nothing, but a name twice would let the
    // later one win, so each is given once.
    let mut names: Vec<&str> = env.iter().map(|(name, _)| name.as_str()).collect();
    names.sort_unstable();
    let count = names.len();
    names.dedup();
    assert_eq!(names.len(), count, "a variable given twice: {env:?}");
    let mut got = env;
    got.sort();
    let mut want = [
        ("PATH", "/bin"),
        ("HOME", "/home/p"),
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GIT_OPTIONAL_LOCKS", "0"),
        ("GIT_LITERAL_PATHSPECS", "1"),
        ("LC_ALL", "C"),
    ]
    .map(|(name, value)| (name.to_owned(), value.to_owned()));
    want.sort();
    assert_eq!(got, want);
}
