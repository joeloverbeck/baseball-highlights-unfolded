//! Owner-local tools for a private PhotoCraft crop batch. `scripts/stage-card-crops`
//! and `scripts/record-photocraft-build` run them; see docs/foundation/content.md.
mod json;
mod record;
mod stage;

use baseball_highlights_unfolded::{GloveReview, assets::Collection};
use stage::Mode;
use std::{collections::BTreeSet, env, ffi::OsString, path::PathBuf, process::ExitCode};

const USAGE: &str = "\
usage: stage-card-crops {probe,final} SOURCE REVIEW EXPORTS OUTPUT
       record-photocraft-build OUTPUT [--executable COMMAND]

stage    Stage private PhotoCraft exports for the current desktop game.
  SOURCE   Audited original owner-local collection
  REVIEW   Directory with sources.json and reviewed provenance
  EXPORTS  Directory with PNGs named by printed card ID
  OUTPUT   New owner-local collection directory
  Prints the SHA-256 of the written SHA256SUMS.

record   Record the PhotoCraft executable used by a private crop batch.
  OUTPUT                Build record beside the private crop provenance
  --executable COMMAND  Executable used for the MCP batch (default photocraft-cli)
  Prints the resolved executable.";

enum Failure {
    Usage(String),
    Refused(String),
}

fn main() -> ExitCode {
    match run(env::args_os().skip(1).collect()) {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(Failure::Usage(message)) => {
            eprintln!("{message}\n\n{USAGE}");
            ExitCode::from(2)
        }
        Err(Failure::Refused(message)) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<OsString>) -> Result<String, Failure> {
    let usage = |message: &str| Failure::Usage(message.to_owned());
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        return Ok(USAGE.to_owned());
    }
    let (command, rest) = args
        .split_first()
        .ok_or_else(|| usage("Choose stage or record."))?;
    match command.to_str() {
        Some("stage") => {
            let [mode, source, review, exports, output] = rest else {
                return Err(usage(
                    "stage takes a mode, SOURCE, REVIEW, EXPORTS and OUTPUT.",
                ));
            };
            let mode = match mode.to_str() {
                Some("probe") => Mode::Probe,
                Some("final") => Mode::Final,
                _ => return Err(usage("Choose the probe or final mode.")),
            };
            let [source, review, exports, output] =
                [source, review, exports, output].map(PathBuf::from);
            let required = required_faces(&source).map_err(Failure::Refused)?;
            stage::stage(mode, &required, &source, &review, &exports, &output)
                .map_err(Failure::Refused)
        }
        Some("record") => {
            let mut output = None;
            let mut executable = "photocraft-cli".to_owned();
            let mut rest = rest.iter();
            while let Some(arg) = rest.next() {
                let arg = arg
                    .to_str()
                    .ok_or_else(|| usage("Arguments must be UTF-8."))?;
                if arg == "--executable" {
                    let value = rest.next().and_then(|value| value.to_str());
                    executable = value
                        .ok_or_else(|| usage("--executable needs a command."))?
                        .into();
                } else if let Some(value) = arg.strip_prefix("--executable=") {
                    executable = value.into();
                } else if output.is_none() && !arg.starts_with('-') {
                    output = Some(PathBuf::from(arg));
                } else {
                    return Err(usage(&format!("Unexpected argument {arg}.")));
                }
            }
            let output = output.ok_or_else(|| usage("record takes OUTPUT."))?;
            record::record(&output, &executable, env::var_os("PATH"))
                .map(|executable| executable.display().to_string())
                .map_err(Failure::Refused)
        }
        _ => Err(usage("Choose stage or record.")),
    }
}

/// Lowercase hexadecimal SHA-256, as `SHA256SUMS` and the review records write it.
fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

/// The printed card IDs whose fronts the Expert series and the Maris glove review load.
fn required_faces(source: &std::path::Path) -> Result<BTreeSet<String>, String> {
    let collection = Collection::open(source)?;
    Ok(collection
        .expert_series_faces()?
        .into_keys()
        .chain(
            collection
                .glove_review_faces(GloveReview::Maris)?
                .into_keys(),
        )
        .map(|face| face.to_string())
        .collect())
}
