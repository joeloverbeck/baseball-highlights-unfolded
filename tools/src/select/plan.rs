//! Explicit selector matching and pre-execution selection plan rendering (#214).
use super::analyse::{SelectedTest, SelectionReport, Target, TestEntry};
use anyhow::{Result, bail};
use std::collections::BTreeMap;

/// Focused scope disclosure shown before and after every focused run.
pub const FOCUSED_SCOPE_DISCLOSURE: &str = "Scope: focused results cover ONLY the named tests \
    above and do not discharge full hosted CI (`scripts/check`) or equipped-machine native \
    delivery obligations.";

/// How the selection plan was constructed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanMode {
    ChangedSince {
        base: String,
        working_tree_dirty: bool,
    },
    Selectors {
        selectors: Vec<String>,
        exact: bool,
    },
}

/// Matches explicit selectors against the discovered workspace test catalog.
///
/// Every selector is validated independently: if any selector matches zero runnable
/// tests (including misspelled selectors or selectors matching only `#[ignore]` tests),
/// this fails before execution.
pub fn select_by_filters(
    entries: &[TestEntry],
    selectors: &[String],
    exact: bool,
) -> Result<SelectionReport> {
    if selectors.is_empty() {
        bail!("--select requires at least one selector.");
    }

    let mut chosen: BTreeMap<(Target, String), Vec<String>> = BTreeMap::new();
    for selector in selectors {
        if selector.is_empty() {
            bail!("Empty test selector is not allowed.");
        }
        let mut matched_runnable = false;
        let mut matched_ignored = Vec::new();
        for entry in entries {
            let qualified = format!("{}::{}", entry.target, entry.name);
            let matches = if exact {
                entry.name == *selector || qualified == *selector
            } else {
                entry.name.contains(selector.as_str()) || qualified.contains(selector.as_str())
            };
            if !matches {
                continue;
            }
            if entry.ignored {
                matched_ignored.push(qualified);
            } else {
                matched_runnable = true;
                chosen
                    .entry((entry.target.clone(), entry.name.clone()))
                    .or_default()
                    .push(selector.clone());
            }
        }
        if !matched_runnable {
            if !matched_ignored.is_empty() {
                bail!(
                    "Selector '{selector}' matched only ignored test(s) ({}), which ordinary \
                     CPU-only scripts/check does not run.",
                    matched_ignored.join(", ")
                );
            }
            let kind = if exact { "exact selector" } else { "selector" };
            bail!("No runnable test matches {kind} '{selector}'.");
        }
    }

    let run = chosen
        .into_iter()
        .map(|((target, name), matched_by)| SelectedTest {
            target,
            name,
            reason: format!(
                "matched selector {}",
                matched_by
                    .iter()
                    .map(|s| format!("`{s}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        })
        .collect();

    Ok(SelectionReport {
        run,
        ..SelectionReport::default()
    })
}

/// Renders the human-readable pre-execution explanation of what will run, why each test
/// was selected, what remains uncertain or outside test sources, and the focused scope
/// disclosure.
pub fn render_plan(report: &SelectionReport, mode: &PlanMode) -> String {
    let mut out = String::new();
    match mode {
        PlanMode::ChangedSince {
            base,
            working_tree_dirty,
        } => {
            let tree = if *working_tree_dirty {
                "working tree modified"
            } else {
                "working tree clean"
            };
            out.push_str(&format!("Selection plan (changed since {base}, {tree}):\n"));
        }
        PlanMode::Selectors { selectors, exact } => {
            let mode_note = if *exact { " (exact)" } else { "" };
            out.push_str(&format!(
                "Selection plan (focused selectors: {}{mode_note}):\n",
                selectors.join(", ")
            ));
        }
    }

    let count = report.run.len();
    let unit = if count == 1 { "test" } else { "tests" };
    out.push_str(&format!("Selected tests ({count} runnable {unit}):\n"));
    if report.run.is_empty() {
        out.push_str("  (none)\n");
    } else {
        for s in &report.run {
            out.push_str(&format!(
                "  {:<28} {}  ({})\n",
                s.target.to_string(),
                s.name,
                s.reason
            ));
        }
    }

    if !report.ignored.is_empty() {
        out.push_str(
            "Ignored tests changed (not run by CPU-only scripts/check; run with their ignored \
             command):\n",
        );
        for s in &report.ignored {
            out.push_str(&format!(
                "  {:<28} {}  ({})\n",
                s.target.to_string(),
                s.name,
                s.reason
            ));
        }
    }

    if !report.uncertain.is_empty() {
        out.push_str("Uncertain changes (affected tests may not be listed):\n");
        for line in &report.uncertain {
            out.push_str(&format!("  {line}\n"));
        }
    }

    if !report.other.is_empty() {
        out.push_str(
            "Changed outside test sources (affected tests are not inferred from non-test/game \
             code; run --select or full scripts/check):\n",
        );
        for path in &report.other {
            out.push_str(&format!("  {path}\n"));
        }
    }

    out.push_str(FOCUSED_SCOPE_DISCLOSURE);
    out.push('\n');
    out
}
