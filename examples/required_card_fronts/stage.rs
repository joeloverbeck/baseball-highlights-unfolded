//! Stage private PhotoCraft exports as a new owner-local card collection.
use crate::{json::Json, sha256_hex};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
};

const CATALOG: &str = "catalog/cards.json";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// Fill the required faces without an export from the original collection.
    Probe,
    /// Require a reviewed export for every required face.
    Final,
}

/// Check every input, then publish OUTPUT whole with its `SHA256SUMS` written last.
/// Returns the SHA-256 of the written `SHA256SUMS`.
pub fn stage(
    mode: Mode,
    required: &BTreeSet<String>,
    source: &Path,
    review: &Path,
    exports: &Path,
    output: &Path,
) -> Result<String, String> {
    let sources = parse(&read(&review.join("sources.json"))?, "sources.json")?;
    let Json::Object(sheets) = &sources else {
        return Err("sources.json must map each sheet to its card mappings.".into());
    };
    let mut cards = Vec::new();
    for (sheet, mappings) in sheets {
        let Json::Array(mappings) = mappings else {
            return Err(format!(
                "sources.json must list the card mappings for {sheet}."
            ));
        };
        cards.extend(mappings);
    }
    let faces = by_identity(cards.iter().copied(), "Source mappings")?;
    check_identities("Source mappings", required, faces.identities())?;
    if cards.len() != faces.len() {
        return Err("Duplicate identity in source mappings.".into());
    }

    let available = exported_faces(exports)?;
    let expected = match mode {
        Mode::Final => required.clone(),
        Mode::Probe => required
            .iter()
            .filter(|identity| available.contains_key(*identity))
            .cloned()
            .collect(),
    };
    check_identities("PhotoCraft exports", &expected, available.keys())?;
    if available.is_empty() {
        return Err("Provide at least one PhotoCraft export.".into());
    }

    let manifest = Manifest::read(source)?;
    let catalog = manifest.original(CATALOG)?;
    let Json::Array(mut entries) = parse(&catalog, CATALOG)? else {
        return Err(format!("{CATALOG} must list the catalog entries."));
    };
    if let Some(index) = entries
        .iter()
        .position(|entry| entry.get("card_id").is_none())
    {
        return Err(format!("Catalog entry {index} lacks a card_id."));
    }
    for (identity, card) in faces.iter() {
        let card_id = field(card, "card_id", "Source mapping", identity)?;
        // A repeated card_id resolves to its last entry.
        let entry = entries
            .iter()
            .rev()
            .find(|entry| entry.get("card_id").is_some_and(|id| id.same(card_id)))
            .ok_or_else(|| {
                format!("The audited catalog has no entry for the source mapping of {identity}.")
            })?;
        let differs = ["face", "back", "sheet"]
            .iter()
            .any(|key| !same_member(card.get(key), entry.get(key)));
        if differs {
            return Err(format!(
                "Source mapping differs from the audited catalog for {identity}."
            ));
        }
    }

    let mut backs = BTreeSet::new();
    for (identity, card) in faces.iter() {
        backs.insert(path_field(card, "back", identity)?);
    }
    if backs.len() != 1 {
        return Err("The required cards must use a single shared back.".into());
    }
    let back = backs.pop_first().unwrap();
    let mut files = BTreeMap::from([
        (back.to_owned(), manifest.original(back)?),
        (CATALOG.to_owned(), catalog),
    ]);

    // Outlives the final-mode branch, because `checked` borrows its rows.
    let mut reviewed_crops = None;
    let mut checked = Faces::default();
    if mode == Mode::Final {
        let provenance = read(&review.join("provenance.json"))?;
        let reviewed_crops = reviewed_crops.insert(parse(&provenance, "provenance.json")?);
        let Some(Json::Array(rows)) = reviewed_crops.get("faces") else {
            return Err("provenance.json must list the reviewed faces.".into());
        };
        checked = by_identity(rows.iter(), "Crop provenance")?;
        check_identities("Crop provenance", required, checked.identities())?;
        if rows.len() != checked.len() {
            return Err("Duplicate identity in provenance.".into());
        }
        let mut edited: Vec<(&Json, &Json)> = Vec::new();
        for (identity, row) in checked.iter() {
            let card = faces.get(identity).unwrap();
            if !same_member(row.get("workshop_id"), card.get("card_id"))
                || !same_member(row.get("runtime_path"), card.get("face"))
            {
                return Err(format!(
                    "Crop provenance differs from source mapping for {identity}."
                ));
            }
            let card_id = card.get("card_id").unwrap();
            let bounds = field(
                row,
                "bounds_left_top_right_bottom",
                "Crop provenance",
                identity,
            )?;
            match edited.iter_mut().find(|(id, _)| id.same(card_id)) {
                Some(slot) => slot.1 = bounds,
                None => edited.push((card_id, bounds)),
            }
        }
        for entry in &mut entries {
            let id = entry.get("card_id").unwrap();
            if let Some((_, bounds)) = edited.iter().find(|(card_id, _)| card_id.same(id)) {
                let bounds = (*bounds).clone();
                entry.set("crop", bounds);
            }
        }
        let rewritten = Json::Array(entries).python_indented() + "\n";
        files.insert(CATALOG.to_owned(), rewritten.into_bytes());
        files.insert("provenance.json".to_owned(), provenance);
    }

    for (identity, card) in faces.iter() {
        let path = path_field(card, "face", identity)?;
        if files.contains_key(path) {
            return Err(format!("Duplicate runtime path for {identity}: {path}"));
        }
        let content = match available.get(identity) {
            Some(export) => {
                let content = read(export)?;
                if mode == Mode::Final {
                    let reviewed = checked.get(identity).unwrap().get("export_sha256");
                    if !reviewed.is_some_and(|digest| digest.same(&Json::Str(sha256_hex(&content))))
                    {
                        return Err(format!(
                            "Export digest differs from reviewed crop for {identity}."
                        ));
                    }
                }
                content
            }
            None => manifest.original(path)?,
        };
        files.insert(path.to_owned(), content);
    }

    publish(&files, output)
}

/// Write the collection beside OUTPUT, `SHA256SUMS` last, then rename it into
/// place only if OUTPUT still does not exist.
fn publish(files: &BTreeMap<String, Vec<u8>>, output: &Path) -> Result<String, String> {
    if fs::symlink_metadata(output).is_ok() {
        return Err(format!(
            "{} already exists. Choose a new collection directory.",
            output.display()
        ));
    }
    let parent = match output.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let temporary = tempfile::Builder::new()
        .prefix(".stage-card-crops-")
        .tempdir_in(parent)
        .map_err(|error| format!("Could not stage beside {}: {error}", output.display()))?;
    // The temporary directory is private; create the published one as `mkdir` would.
    let staging = temporary.path().join("collection");
    let written = |path: &Path, error| format!("Could not write {}: {error}", path.display());
    fs::create_dir(&staging).map_err(|error| written(&staging, error))?;
    let mut sums = String::new();
    for (relative, content) in files {
        let path = unfolded_assets::relative_path(relative)
            .map(|relative| staging.join(relative))
            .map_err(|error| format!("Refused runtime path {relative}: {error}"))?;
        fs::create_dir_all(path.parent().unwrap()).map_err(|error| written(&path, error))?;
        fs::write(&path, content).map_err(|error| written(&path, error))?;
        sums.push_str(&format!("{}  {relative}\n", sha256_hex(content)));
    }
    let manifest = staging.join("SHA256SUMS");
    fs::write(&manifest, &sums).map_err(|error| written(&manifest, error))?;
    unfolded_assets::publish_directory(&staging, output).map_err(|error| error.to_string())?;
    Ok(sha256_hex(sums.as_bytes()))
}

struct Manifest<'a> {
    source: &'a Path,
    digests: HashMap<String, String>,
}

impl<'a> Manifest<'a> {
    fn read(source: &'a Path) -> Result<Self, String> {
        let bytes = read_source(source, "SHA256SUMS")?;
        let text = String::from_utf8(bytes).map_err(|_| "SHA256SUMS is not UTF-8.".to_owned())?;
        let mut digests = HashMap::new();
        for line in text.lines() {
            let (digest, path) = line
                .split_once("  ")
                .ok_or_else(|| format!("SHA256SUMS has a line without a digest: {line}"))?;
            digests.insert(path.to_owned(), digest.to_owned());
        }
        Ok(Self { source, digests })
    }

    /// A source file whose SHA-256 matches the source `SHA256SUMS`.
    fn original(&self, path: &str) -> Result<Vec<u8>, String> {
        let expected = self
            .digests
            .get(path)
            .ok_or_else(|| format!("Source SHA256SUMS does not list {path}."))?;
        let content = read_source(self.source, path)?;
        if sha256_hex(&content) != *expected {
            return Err(format!("Source digest differs for {path}"));
        }
        Ok(content)
    }
}

/// Rows keyed by their `identity`. A repeated identity keeps its first position
/// and its last row.
#[derive(Default)]
struct Faces<'a> {
    order: Vec<&'a str>,
    rows: HashMap<&'a str, &'a Json>,
}

impl<'a> Faces<'a> {
    fn len(&self) -> usize {
        self.order.len()
    }

    fn identities(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.order.iter().copied()
    }

    fn get(&self, identity: &str) -> Option<&'a Json> {
        self.rows.get(identity).copied()
    }

    fn iter(&self) -> impl Iterator<Item = (&'a str, &'a Json)> + '_ {
        self.order
            .iter()
            .map(|identity| (*identity, self.rows[identity]))
    }
}

fn by_identity<'a>(rows: impl Iterator<Item = &'a Json>, label: &str) -> Result<Faces<'a>, String> {
    let mut faces = Faces::default();
    for row in rows {
        let identity = row
            .get("identity")
            .and_then(Json::as_str)
            .ok_or_else(|| format!("{label} has a row without a text identity."))?;
        if faces.rows.insert(identity, row).is_none() {
            faces.order.push(identity);
        }
    }
    Ok(faces)
}

fn check_identities(
    label: &str,
    expected: &BTreeSet<String>,
    actual: impl IntoIterator<Item = impl AsRef<str>>,
) -> Result<(), String> {
    let actual: BTreeSet<String> = actual
        .into_iter()
        .map(|id| id.as_ref().to_owned())
        .collect();
    let list = |names: Vec<&String>| match names.is_empty() {
        true => "none".to_owned(),
        false => names
            .iter()
            .map(|name| name.as_str())
            .collect::<Vec<_>>()
            .join(", "),
    };
    let missing: Vec<_> = expected.difference(&actual).collect();
    let extra: Vec<_> = actual.difference(expected).collect();
    if missing.is_empty() && extra.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{label} — missing: {}; extra: {}",
        list(missing),
        list(extra)
    ))
}

/// PNG files in EXPORTS by printed card ID.
fn exported_faces(exports: &Path) -> Result<BTreeMap<String, PathBuf>, String> {
    let unreadable = |error| {
        format!(
            "Could not read the exports directory {}: {error}",
            exports.display()
        )
    };
    let mut available = BTreeMap::new();
    for entry in fs::read_dir(exports).map_err(unreadable)? {
        let path = entry.map_err(unreadable)?.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if let Some(stem) = name.strip_suffix(".png")
            && path.is_file()
        {
            // A file named only ".png" keeps its whole name.
            let stem = if stem.is_empty() { name } else { stem };
            available.insert(stem.to_owned(), path.clone());
        }
    }
    Ok(available)
}

fn field<'a>(row: &'a Json, key: &str, label: &str, identity: &str) -> Result<&'a Json, String> {
    row.get(key)
        .ok_or_else(|| format!("{label} for {identity} lacks {key}."))
}

fn path_field<'a>(card: &'a Json, key: &str, identity: &str) -> Result<&'a str, String> {
    field(card, key, "Source mapping", identity)?
        .as_str()
        .ok_or_else(|| format!("Source mapping for {identity} gives a {key} that is not a path."))
}

/// Whether both members are present and equal.
fn same_member(left: Option<&Json>, right: Option<&Json>) -> bool {
    matches!((left, right), (Some(left), Some(right)) if left.same(right))
}

/// A regular file inside the source collection, reached through no symbolic link.
fn read_source(source: &Path, relative: &str) -> Result<Vec<u8>, String> {
    let path = unfolded_assets::regular_file(source, relative)
        .map_err(|error| format!("Could not read the source file {relative}: {error}"))?;
    read(&path)
}

fn parse(bytes: &[u8], name: &str) -> Result<Json, String> {
    Json::parse(bytes).map_err(|error| format!("{name}: {error}"))
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| format!("Could not read {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::{Mode, stage};
    use crate::sha256_hex;
    use serde_json::{Value, json};
    use std::{collections::BTreeMap, fs, path::Path};
    use tempfile::TempDir;

    const BACK: &str = "images/card-backs/back.jpg";
    const FACE_2311: &str = "images/cards/card-2311.png";
    const FACE_1801: &str = "images/cards/card-1801.png";
    const SHEET_23: &str = "images/sheets/sheet-23.jpg";
    const SHEET_18: &str = "images/sheets/sheet-18.jpg";

    /// A synthetic owner-local collection, its review directory and exports.
    struct Collection {
        required: Vec<&'static str>,
        catalog: String,
        originals: BTreeMap<String, Vec<u8>>,
        /// Written after `SHA256SUMS`, so its digest no longer matches.
        tampered: Option<(&'static str, &'static [u8])>,
        sources: Value,
        provenance: Value,
        exports: BTreeMap<String, Vec<u8>>,
        directory: TempDir,
    }

    fn card(identity: &str, card_id: u32, face: &str, sheet: &str) -> Value {
        json!({"identity": identity, "card_id": card_id, "face": face, "back": BACK, "sheet": sheet})
    }

    fn reviewed(identity: &str, card_id: u32, face: &str, export: &[u8]) -> Value {
        json!({
            "identity": identity, "workshop_id": card_id, "runtime_path": face,
            "bounds_left_top_right_bottom": [5, 6, 70, 80],
            "export_sha256": sha256_hex(export),
        })
    }

    impl Collection {
        fn new() -> Self {
            // Compact, with members out of alphabetical order, a non-ASCII value and
            // one entry without a crop, so restaging must rewrite the catalog as Python did.
            let catalog = format!(
                concat!(
                    r#"[{{"card_id": 2311, "name": "Zoë – 🎉", "back": "{back}", "sheet": "{s23}", "#,
                    r#""face": "{f2311}", "crop": [0, 0, 10, 10], "grid": [7, 4]}}, "#,
                    r#"{{"card_id": 1801, "back": "{back}", "sheet": "{s18}", "face": "{f1801}"}}, "#,
                    r#"{{"card_id": 9999, "back": "{back}", "sheet": "{s18}", "face": "x.png", "crop": [1, 2, 3, 4]}}]"#
                ),
                back = BACK,
                s23 = SHEET_23,
                s18 = SHEET_18,
                f2311 = FACE_2311,
                f1801 = FACE_1801,
            );
            let originals = BTreeMap::from([
                (BACK.to_owned(), b"original back".to_vec()),
                (FACE_2311.to_owned(), b"original 2311".to_vec()),
                (FACE_1801.to_owned(), b"original 1801".to_vec()),
            ]);
            Self {
                required: vec!["FA-061", "ST-001"],
                catalog,
                originals,
                tampered: None,
                sources: json!({
                    SHEET_23: [card("FA-061", 2311, FACE_2311, SHEET_23)],
                    SHEET_18: [card("ST-001", 1801, FACE_1801, SHEET_18)],
                }),
                provenance: json!({"tool": "PhotoCraft", "faces": [
                    reviewed("FA-061", 2311, FACE_2311, b"crop FA-061"),
                    reviewed("ST-001", 1801, FACE_1801, b"crop ST-001"),
                ]}),
                exports: BTreeMap::from([
                    ("FA-061".to_owned(), b"crop FA-061".to_vec()),
                    ("ST-001".to_owned(), b"crop ST-001".to_vec()),
                ]),
                directory: tempfile::tempdir().unwrap(),
            }
        }

        fn output(&self) -> std::path::PathBuf {
            self.directory.path().join("output")
        }

        fn stage(&self, mode: Mode) -> Result<String, String> {
            let root = self.directory.path();
            let mut source = self.originals.clone();
            source.insert(
                "catalog/cards.json".into(),
                self.catalog.clone().into_bytes(),
            );
            let sums: String = source
                .iter()
                .map(|(path, bytes)| format!("{}  {path}\n", sha256_hex(bytes)))
                .collect();
            source.insert("SHA256SUMS".into(), sums.into_bytes());
            if let Some((path, bytes)) = self.tampered {
                source.insert(path.into(), bytes.to_vec());
            }
            write_tree(&root.join("source"), &source);
            write_tree(
                &root.join("review"),
                &BTreeMap::from([
                    (
                        "sources.json".into(),
                        serde_json::to_vec(&self.sources).unwrap(),
                    ),
                    ("provenance.json".into(), self.provenance_bytes()),
                ]),
            );
            let exports = self
                .exports
                .iter()
                .map(|(identity, bytes)| (format!("{identity}.png"), bytes.clone()))
                .collect();
            write_tree(&root.join("exports"), &exports);
            fs::create_dir_all(root.join("exports")).unwrap();
            fs::write(root.join("exports/notes.txt"), "not an export").unwrap();
            let required = self.required.iter().map(|id| id.to_string()).collect();
            stage(
                mode,
                &required,
                &root.join("source"),
                &root.join("review"),
                &root.join("exports"),
                &self.output(),
            )
        }

        fn provenance_bytes(&self) -> Vec<u8> {
            serde_json::to_vec_pretty(&self.provenance).unwrap()
        }

        fn refuses(&self, mode: Mode, message: &str) {
            let error = self.stage(mode).unwrap_err();
            assert!(error.contains(message), "{error:?} lacks {message:?}");
            assert!(!self.output().exists(), "a refused staging wrote OUTPUT");
        }
    }

    fn write_tree(root: &Path, files: &BTreeMap<String, Vec<u8>>) {
        for (relative, bytes) in files {
            let path = root.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
    }

    fn read_tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
        let mut files = BTreeMap::new();
        let mut pending = vec![root.to_owned()];
        while let Some(directory) = pending.pop() {
            for entry in fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    let relative = path
                        .strip_prefix(root)
                        .unwrap()
                        .to_str()
                        .unwrap()
                        .to_owned();
                    files.insert(relative, fs::read(&path).unwrap());
                }
            }
        }
        files
    }

    /// The manifest the staged files should have, in path order, and its digest.
    fn expected_sums(files: &BTreeMap<String, Vec<u8>>) -> (String, String) {
        let sums: String = files
            .iter()
            .map(|(path, bytes)| format!("{}  {path}\n", sha256_hex(bytes)))
            .collect();
        let digest = sha256_hex(sums.as_bytes());
        (sums, digest)
    }

    #[test]
    fn final_stages_every_reviewed_export_with_the_edited_catalog_and_provenance() {
        let collection = Collection::new();
        let digest = collection.stage(Mode::Final).unwrap();

        // Written as Python's json.dumps(entries, indent=2) wrote it.
        let catalog = concat!(
            "[\n",
            "  {\n",
            "    \"card_id\": 2311,\n",
            "    \"name\": \"Zo\\u00eb \\u2013 \\ud83c\\udf89\",\n",
            "    \"back\": \"images/card-backs/back.jpg\",\n",
            "    \"sheet\": \"images/sheets/sheet-23.jpg\",\n",
            "    \"face\": \"images/cards/card-2311.png\",\n",
            "    \"crop\": [\n      5,\n      6,\n      70,\n      80\n    ],\n",
            "    \"grid\": [\n      7,\n      4\n    ]\n",
            "  },\n",
            "  {\n",
            "    \"card_id\": 1801,\n",
            "    \"back\": \"images/card-backs/back.jpg\",\n",
            "    \"sheet\": \"images/sheets/sheet-18.jpg\",\n",
            "    \"face\": \"images/cards/card-1801.png\",\n",
            "    \"crop\": [\n      5,\n      6,\n      70,\n      80\n    ]\n",
            "  },\n",
            "  {\n",
            "    \"card_id\": 9999,\n",
            "    \"back\": \"images/card-backs/back.jpg\",\n",
            "    \"sheet\": \"images/sheets/sheet-18.jpg\",\n",
            "    \"face\": \"x.png\",\n",
            "    \"crop\": [\n      1,\n      2,\n      3,\n      4\n    ]\n",
            "  }\n",
            "]\n",
        );
        let mut expected = BTreeMap::from([
            ("catalog/cards.json".to_owned(), catalog.as_bytes().to_vec()),
            (BACK.to_owned(), b"original back".to_vec()),
            (FACE_2311.to_owned(), b"crop FA-061".to_vec()),
            (FACE_1801.to_owned(), b"crop ST-001".to_vec()),
            ("provenance.json".to_owned(), collection.provenance_bytes()),
        ]);
        let (sums, sums_digest) = expected_sums(&expected);
        expected.insert("SHA256SUMS".to_owned(), sums.into_bytes());
        assert_eq!(read_tree(&collection.output()), expected);
        assert_eq!(digest, sums_digest);
    }

    #[test]
    fn probe_fills_faces_without_an_export_from_the_original_collection() {
        let mut collection = Collection::new();
        collection.exports.remove("ST-001");
        let digest = collection.stage(Mode::Probe).unwrap();

        let mut expected = BTreeMap::from([
            (
                "catalog/cards.json".to_owned(),
                collection.catalog.clone().into_bytes(),
            ),
            (BACK.to_owned(), b"original back".to_vec()),
            (FACE_2311.to_owned(), b"crop FA-061".to_vec()),
            (FACE_1801.to_owned(), b"original 1801".to_vec()),
        ]);
        let (sums, sums_digest) = expected_sums(&expected);
        expected.insert("SHA256SUMS".to_owned(), sums.into_bytes());
        assert_eq!(read_tree(&collection.output()), expected);
        assert_eq!(digest, sums_digest);
    }

    #[test]
    fn refuses_source_mappings_with_missing_or_extra_identities() {
        let mut collection = Collection::new();
        collection.sources[SHEET_18] = json!([]);
        collection.refuses(
            Mode::Final,
            "Source mappings — missing: ST-001; extra: none",
        );

        let mut collection = Collection::new();
        collection.sources[SHEET_18]
            .as_array_mut()
            .unwrap()
            .push(card("ST-099", 1801, FACE_1801, SHEET_18));
        collection.refuses(
            Mode::Final,
            "Source mappings — missing: none; extra: ST-099",
        );
    }

    #[test]
    fn refuses_a_duplicate_identity_in_source_mappings() {
        let mut collection = Collection::new();
        collection.sources[SHEET_23]
            .as_array_mut()
            .unwrap()
            .push(card("ST-001", 1801, FACE_1801, SHEET_18));
        collection.refuses(Mode::Final, "Duplicate identity in source mappings.");
    }

    #[test]
    fn refuses_exports_with_missing_or_extra_identities() {
        let mut collection = Collection::new();
        collection.exports.remove("ST-001");
        collection.refuses(
            Mode::Final,
            "PhotoCraft exports — missing: ST-001; extra: none",
        );

        let mut collection = Collection::new();
        collection
            .exports
            .insert("ST-099".into(), b"stray".to_vec());
        collection.refuses(
            Mode::Probe,
            "PhotoCraft exports — missing: none; extra: ST-099",
        );
    }

    #[test]
    fn refuses_no_exports() {
        let mut collection = Collection::new();
        collection.exports.clear();
        collection.refuses(Mode::Probe, "Provide at least one PhotoCraft export.");
    }

    #[test]
    fn refuses_a_source_digest_that_differs_from_sha256sums() {
        let mut collection = Collection::new();
        collection.tampered = Some((BACK, b"edited back"));
        collection.refuses(
            Mode::Final,
            "Source digest differs for images/card-backs/back.jpg",
        );
    }

    #[test]
    fn refuses_a_source_mapping_that_differs_from_the_audited_catalog() {
        let mut collection = Collection::new();
        collection.sources[SHEET_23][0]["sheet"] = json!(SHEET_18);
        collection.refuses(
            Mode::Final,
            "Source mapping differs from the audited catalog for FA-061.",
        );
    }

    #[test]
    fn refuses_more_than_one_card_back() {
        let mut collection = Collection::new();
        let other = "images/card-backs/other.jpg";
        collection.catalog = collection.catalog.replacen(BACK, other, 1);
        collection
            .originals
            .insert(other.into(), b"other back".to_vec());
        collection.sources[SHEET_23][0]["back"] = json!(other);
        collection.refuses(
            Mode::Final,
            "The required cards must use a single shared back.",
        );
    }

    #[test]
    fn refuses_provenance_with_missing_or_extra_identities() {
        let mut collection = Collection::new();
        collection.provenance["faces"].as_array_mut().unwrap().pop();
        collection.refuses(
            Mode::Final,
            "Crop provenance — missing: ST-001; extra: none",
        );

        let mut collection = Collection::new();
        let stray = reviewed("ST-099", 1801, FACE_1801, b"stray");
        collection.provenance["faces"]
            .as_array_mut()
            .unwrap()
            .push(stray);
        collection.refuses(
            Mode::Final,
            "Crop provenance — missing: none; extra: ST-099",
        );
    }

    #[test]
    fn refuses_a_duplicate_identity_in_provenance() {
        let mut collection = Collection::new();
        let repeated = collection.provenance["faces"][0].clone();
        collection.provenance["faces"]
            .as_array_mut()
            .unwrap()
            .push(repeated);
        collection.refuses(Mode::Final, "Duplicate identity in provenance.");
    }

    #[test]
    fn refuses_a_duplicate_runtime_path() {
        let mut collection = Collection::new();
        collection.sources[SHEET_18][0] = card("ST-001", 2311, FACE_2311, SHEET_23);
        collection.exports.remove("ST-001");
        // sources.json lists sheet 18 first, so FA-061 is the second face with that path.
        collection.refuses(
            Mode::Probe,
            "Duplicate runtime path for FA-061: images/cards/card-2311.png",
        );
    }

    #[test]
    fn refuses_an_export_digest_that_differs_from_the_reviewed_crop() {
        let mut collection = Collection::new();
        collection
            .exports
            .insert("FA-061".into(), b"recropped".to_vec());
        collection.refuses(
            Mode::Final,
            "Export digest differs from reviewed crop for FA-061.",
        );
    }

    #[test]
    fn refuses_an_output_that_already_exists_and_leaves_it_untouched() {
        let collection = Collection::new();
        fs::create_dir(collection.output()).unwrap();
        fs::write(collection.output().join("kept.txt"), "kept").unwrap();
        let error = collection.stage(Mode::Final).unwrap_err();
        assert!(error.contains("already exists"), "{error:?}");
        assert_eq!(
            read_tree(&collection.output()),
            BTreeMap::from([("kept.txt".to_owned(), b"kept".to_vec())])
        );
    }
}
