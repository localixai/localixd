//! The results of a run as they are kept (D8: `benches/results/`): the machine and the versions
//! beside the figures, as JSON, and the same as a Markdown table to read.

use crate::Plan;
use crate::gate::Verdict;
use crate::stats::Figure;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::process::Command;

/// Each metric's figure.
pub(crate) type Figures = BTreeMap<String, Figure>;

/// What a metric is, in words, with the plan's sizes.
pub(crate) fn label(metric: &str, plan: &Plan) -> String {
    let (held, mb) = (plan.held, plan.history_bytes / 1_000_000);
    let idle = plan.idle.as_secs();
    match metric {
        "idle_rss_mb" => "(1) resident memory at rest after the start, MiB".to_owned(),
        "held_rss_mb" => format!("(1) resident memory, {held} sessions of {mb} MB held, MiB"),
        "start_cold_ms" => "(2) spawn to the `initialize` answer, cold, ms".to_owned(),
        "start_warm_ms" => "(2) spawn to the `initialize` answer, warm, ms".to_owned(),
        "prompt_p50_ms" => "(3) a prompt's round trip, p50, ms".to_owned(),
        "prompt_p99_ms" => "(3) a prompt's round trip, p99, ms".to_owned(),
        "tail_open_p50_ms" => format!("(4) a {mb} MB session opened from its tail, p50, ms"),
        "tail_open_max_ms" => format!("(4) a {mb} MB session opened from its tail, slowest, ms"),
        "list_first_read_ms" => format!("(5) the harness's {} sessions read, ms", plan.listed),
        "list_all_p50_ms" => format!("(5) `session/list` of all {} sessions, ms", plan.listed),
        "binary_mib" => "(6) the executable, MiB".to_owned(),
        "binary_gz_mib" => "(6) the executable gzipped (-9), MiB".to_owned(),
        "idle_cpu_ms" => format!("(7) CPU in {idle} s at rest after the start, ms"),
        "held_cpu_ms" => format!("(7) CPU in {idle} s at rest, {held} sessions held, ms"),
        "idle_messages" => format!("messages sent in {idle} s at rest"),
        "held_messages" => format!("messages sent in {idle} s at rest, sessions held"),
        other => other.to_owned(),
    }
}

/// What a command prints, trimmed, or `unknown`.
pub(crate) fn said(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map_or_else(
            || "unknown".to_owned(),
            |out| String::from_utf8_lossy(&out.stdout).trim().to_owned(),
        )
}

/// The machine the figures were taken on.
pub(crate) fn machine() -> Value {
    let sysctl = |name: &str| said("sysctl", &["-n", name]);
    let memory: u64 = sysctl("hw.memsize").parse().unwrap_or(0);
    json!({
        "cpu": sysctl("machdep.cpu.brand_string"),
        "cores": sysctl("hw.ncpu"),
        "memoryGiB": memory >> 30,
        "os": format!("{} {}", said("sw_vers", &["-productName"]), said("sw_vers", &["-productVersion"])),
        "kernel": said("uname", &["-sr"]),
    })
}

/// The whole results file.
pub(crate) fn results(
    figures: &Figures,
    verdicts: &[Verdict],
    head: Map<String, Value>,
    plan: &Plan,
) -> Value {
    let mut out = head;
    let shown: Map<String, Value> = figures
        .iter()
        .map(|(metric, figure)| {
            let mut shown = figure.to_json();
            shown["label"] = Value::from(label(metric, plan));
            (metric.clone(), shown)
        })
        .collect();
    out.insert("figures".to_owned(), Value::Object(shown));
    let gate: Vec<Value> = verdicts.iter().map(Verdict::to_json).collect();
    out.insert("gate".to_owned(), Value::from(gate));
    out.insert(
        "pass".to_owned(),
        Value::from(verdicts.iter().all(|verdict| verdict.pass)),
    );
    Value::Object(out)
}

/// The results as Markdown: the head, the table and the gate.
pub(crate) fn markdown(results: &Value) -> String {
    let mut text = String::with_capacity(8192);
    let _ = writeln!(text, "# localixd: the bench ({})\n", results["at"]);
    for key in ["machine", "versions", "plan"] {
        let _ = writeln!(text, "- {key}: `{}`", results[key]);
    }
    if let Some(note) = results["note"].as_str() {
        let _ = writeln!(text, "- note: {note}");
    }
    text.push_str("\nEach figure is the median of the runs, the lowest and highest beside it.\n\n");
    text.push_str(
        "| Measure | Median (lowest-highest) | Most | Gate |\n| --- | --- | --- | --- |\n",
    );
    let gate: BTreeMap<&str, (&Value, bool)> = results["gate"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|verdict| {
            let pass = verdict["pass"].as_bool()?;
            Some((verdict["metric"].as_str()?, (&verdict["limit"], pass)))
        })
        .collect();
    if let Some(figures) = results["figures"].as_object() {
        for (metric, figure) in figures {
            let (most, verdict) = gate.get(metric.as_str()).map_or_else(
                || (String::new(), ""),
                |(limit, pass)| (limit.to_string(), if *pass { "pass" } else { "FAIL" }),
            );
            let _ = writeln!(
                text,
                "| {} | {} | {most} | {verdict} |",
                figure["label"].as_str().unwrap_or(metric),
                spread(figure),
            );
        }
    }
    let verdict = if results["pass"] == true {
        "pass"
    } else {
        "FAIL"
    };
    let _ = writeln!(
        text,
        "\nGate (`benches/compare-budgets.json`): {verdict}.\n"
    );
    for verdict in results["gate"].as_array().into_iter().flatten() {
        let _ = writeln!(text, "- `{}`: {}", verdict["metric"], verdict["why"]);
    }
    text
}

/// `median (min-max)` of a figure.
fn spread(figure: &Value) -> String {
    format!("{} ({}-{})", figure["median"], figure["min"], figure["max"])
}
