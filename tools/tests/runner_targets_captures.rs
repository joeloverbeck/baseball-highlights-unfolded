//! The runner-targets route's caption comparison on retained captures, for #115's
//! proof (c): each line is what `scripts/native_runner_targets.py` computes for the
//! same pair of frames, so the two outputs compare line by line.
//!
//! `RUNNER_TARGETS_EVIDENCE=DIR[:DIR…] cargo test -p baseball-tools --test
//! runner_targets_captures -- --ignored --nocapture` compares every other capture of
//! each client directory (one holding `pending.png`) with its `pending.png` and
//! prints lines starting `C `.
use baseball_tools::runner_targets::caption_kept;
use std::path::{Path, PathBuf};

fn clients(root: &Path, found: &mut Vec<PathBuf>) {
    if root.join("pending.png").is_file() {
        found.push(root.to_owned());
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.map(|entry| entry.unwrap().path()).collect();
    entries.sort();
    for entry in entries.iter().filter(|entry| entry.is_dir()) {
        clients(entry, found);
    }
}

#[test]
#[ignore = "reads retained runner-target evidence named by RUNNER_TARGETS_EVIDENCE"]
fn captions_on_retained_captures() {
    let roots = std::env::var("RUNNER_TARGETS_EVIDENCE").unwrap_or_default();
    let mut found = Vec::new();
    for root in roots.split(':').filter(|root| !root.is_empty()) {
        clients(Path::new(root), &mut found);
    }
    for client in found {
        let open = |name: &str| image::open(client.join(name)).unwrap().to_rgb8();
        let initial = open("pending.png");
        let mut names: Vec<String> = std::fs::read_dir(&client)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".png") && name != "pending.png")
            .collect();
        names.sort();
        for name in names {
            let kept = caption_kept(&open(&name), &initial);
            println!("C {} {name} kept: {kept}", client.display());
        }
    }
}
