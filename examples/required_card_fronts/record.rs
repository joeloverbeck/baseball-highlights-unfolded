//! Record the PhotoCraft executable used by a private crop batch.
use crate::{json::Json, sha256_hex};
use std::{
    ffi::OsString,
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// Write OUTPUT with the resolved executable, its `--version` and its SHA-256.
/// An existing OUTPUT is accepted only when it records the same build.
/// `search` is the PATH to look `command` up in. Returns the resolved executable.
pub fn record(output: &Path, command: &str, search: Option<OsString>) -> Result<PathBuf, String> {
    let found = which(command, search)
        .ok_or_else(|| format!("Could not find the PhotoCraft executable {command}."))?;
    let executable = found
        .canonicalize()
        .map_err(|error| format!("Could not resolve {}: {error}", found.display()))?;
    let before = digest(&executable)?;
    let run = Command::new(&executable)
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("Could not run {}: {error}", executable.display()))?;
    if !run.status.success() {
        return Err(format!(
            "{} --version failed: {}",
            executable.display(),
            run.status
        ));
    }
    let version = String::from_utf8(run.stdout).map_err(|_| {
        format!(
            "{} --version printed text that is not UTF-8.",
            executable.display()
        )
    })?;
    if digest(&executable)? != before {
        return Err(format!(
            "PhotoCraft executable changed while recording its build: {}",
            executable.display()
        ));
    }
    let path = executable
        .to_str()
        .ok_or_else(|| format!("{} is not a UTF-8 path.", executable.display()))?;
    let record = Json::Object(vec![
        ("executable".into(), Json::Str(path.into())),
        ("version".into(), Json::Str(version_line(&version))),
        ("executable_sha256".into(), Json::Str(before)),
    ])
    .python_indented()
        + "\n";

    let unwritten = |error| format!("Could not write {}: {error}", output.display());
    match OpenOptions::new().write(true).create_new(true).open(output) {
        Ok(mut file) => file.write_all(record.as_bytes()).map_err(unwritten)?,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            let existing = fs::read(output)
                .map_err(|error| format!("Could not read {}: {error}", output.display()))?;
            if existing != record.as_bytes() {
                return Err(format!(
                    "{} already records a different build. Use a new batch record.",
                    output.display()
                ));
            }
        }
        Err(error) => return Err(unwritten(error)),
    }
    Ok(executable)
}

/// The `--version` output with every line ending read as `\n` and surrounding
/// whitespace removed, including the separators U+001C to U+001F.
fn version_line(output: &str) -> String {
    output
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .trim_matches(|character: char| {
            character.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&character)
        })
        .to_owned()
}

fn digest(executable: &Path) -> Result<String, String> {
    fs::read(executable)
        .map(|bytes| sha256_hex(&bytes))
        .map_err(|error| format!("Could not read {}: {error}", executable.display()))
}

/// `command` as `shutil.which` finds it: a path when it names a directory,
/// otherwise the first executable file of that name on `search`.
fn which(command: &str, search: Option<OsString>) -> Option<PathBuf> {
    let executable = |path: &Path| {
        fs::metadata(path)
            .is_ok_and(|metadata| !metadata.is_dir() && metadata.permissions().mode() & 0o111 != 0)
    };
    if command.contains('/') {
        let path = PathBuf::from(command);
        return executable(&path).then_some(path);
    }
    // An unset PATH searches the default directories; an empty one searches nothing.
    let search = search.unwrap_or_else(|| "/bin:/usr/bin".into());
    if search.is_empty() {
        return None;
    }
    std::env::split_paths(&search)
        .map(|directory| directory.join(command))
        .find(|path| executable(path))
}

#[cfg(test)]
mod tests {
    use super::record;
    use crate::sha256_hex;
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        path::Path,
        sync::{Mutex, MutexGuard},
    };

    /// One test at a time writes and runs a script. A process forked by another
    /// test thread while a script is still open for writing would make running it
    /// fail with "Text file busy".
    fn serial() -> MutexGuard<'static, ()> {
        static SCRIPTS: Mutex<()> = Mutex::new(());
        SCRIPTS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn script(directory: &Path, name: &str, body: &str) -> String {
        let path = directory.join(name);
        let text = format!("#!/bin/sh\n{body}\n");
        fs::write(&path, &text).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        text
    }

    #[test]
    fn records_the_resolved_build_and_accepts_the_same_record_again() {
        let _serial = serial();
        let directory = tempfile::tempdir().unwrap();
        let bin = directory.path().join("bin");
        fs::create_dir(&bin).unwrap();
        let text = script(&bin, "photocraft-cli", "echo '  PhotoCraft 1.2.3 '");
        let output = directory.path().join("photocraft.json");

        let executable = record(&output, "photocraft-cli", Some(bin.clone().into())).unwrap();
        let resolved = bin.join("photocraft-cli").canonicalize().unwrap();
        assert_eq!(executable, resolved);
        let expected = format!(
            "{{\n  \"executable\": \"{}\",\n  \"version\": \"PhotoCraft 1.2.3\",\n  \"executable_sha256\": \"{}\"\n}}\n",
            resolved.display(),
            sha256_hex(text.as_bytes()),
        );
        assert_eq!(fs::read_to_string(&output).unwrap(), expected);

        assert_eq!(
            record(&output, "photocraft-cli", Some(bin.into())).unwrap(),
            resolved
        );
        assert_eq!(fs::read_to_string(&output).unwrap(), expected);
    }

    #[test]
    fn refuses_an_existing_record_of_a_different_build() {
        let _serial = serial();
        let directory = tempfile::tempdir().unwrap();
        script(
            directory.path(),
            "photocraft-cli",
            "echo 'PhotoCraft 1.2.4'",
        );
        let output = directory.path().join("photocraft.json");
        fs::write(&output, "{\n  \"version\": \"PhotoCraft 1.2.3\"\n}\n").unwrap();

        let command = directory.path().join("photocraft-cli");
        let error = record(&output, command.to_str().unwrap(), None).unwrap_err();
        assert!(
            error.contains("already records a different build. Use a new batch record."),
            "{error:?}"
        );
        assert_eq!(
            fs::read_to_string(&output).unwrap(),
            "{\n  \"version\": \"PhotoCraft 1.2.3\"\n}\n"
        );
    }

    #[test]
    fn records_the_version_as_python_read_and_stripped_it() {
        let _serial = serial();
        let directory = tempfile::tempdir().unwrap();
        script(
            directory.path(),
            "photocraft-cli",
            r"printf '\034 PhotoCraft\r2 \r\n'",
        );
        let output = directory.path().join("photocraft.json");
        record(&output, "photocraft-cli", Some(directory.path().into())).unwrap();
        // Python's check_output(text=True).strip() gave "PhotoCraft\n2".
        let text = fs::read_to_string(&output).unwrap();
        assert!(
            text.contains("  \"version\": \"PhotoCraft\\n2\",\n"),
            "{text}"
        );
    }

    #[test]
    fn refuses_a_missing_executable() {
        let _serial = serial();
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("photocraft.json");
        let error = record(&output, "photocraft-cli", Some(directory.path().into())).unwrap_err();
        assert_eq!(
            error,
            "Could not find the PhotoCraft executable photocraft-cli."
        );
        assert!(!output.exists());
    }

    #[test]
    fn refuses_an_executable_that_changes_while_it_is_recorded() {
        let _serial = serial();
        let directory = tempfile::tempdir().unwrap();
        script(
            directory.path(),
            "photocraft-cli",
            "echo '# rebuilt' >> \"$0\"\necho 'PhotoCraft 1.2.3'",
        );
        let output = directory.path().join("photocraft.json");
        let error = record(&output, "photocraft-cli", Some(directory.path().into())).unwrap_err();
        assert!(
            error.contains("PhotoCraft executable changed while recording its build"),
            "{error:?}"
        );
        assert!(!output.exists());
    }
}
