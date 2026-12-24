//! Build provenance (#264). Only the source inventory is cached. The
//! factory may supply a new work order even for identical source bytes.
use crate::{bundle::sha256_hex, specgate::Lock};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path};

const SCHEMA: &str = "fastc.provenance.v1";
pub const FILE: &str = "provenance.json";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Definition {
    spec: Option<String>,
    definition_sha256: String,
}

impl Definition {
    pub(crate) fn of(f: &crate::ast::FnDecl) -> Self {
        // The formatter recovers visibility from the source layout, which
        // fn_to_source does not have. Include it explicitly here.
        let rendered = crate::fmt::fn_to_source(f);
        let declaration = if f.is_pub {
            format!("pub {rendered}")
        } else {
            rendered
        };
        Self {
            spec: f.implements.as_ref().map(|a| a.display()),
            definition_sha256: sha256_hex(declaration.as_bytes()),
        }
    }
}

pub(crate) type Inventory = BTreeMap<String, Definition>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    author: String,
    commit: String,
    definition_sha256: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    function: String,
    definition_sha256: String,
    spec: Option<String>,
    spec_version: Option<String>,
    approved_version: Option<String>,
    author: Option<String>,
    commit: Option<String>,
    bundle_sha256: Option<String>,
    previous_sha256: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: String,
    functions: Vec<Record>,
    head_sha256: String,
}

fn digest(row: &Record) -> String {
    sha256_hex(&serde_json::to_vec(row).expect("serializable record"))
}

fn optional(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

pub(crate) fn write(
    root: &Path,
    out: &Path,
    inventory: &Inventory,
    bundle: Option<String>,
) -> Result<(), String> {
    let mut changes: BTreeMap<String, Change> = match optional(&root.join("fastc-changes.json"))? {
        Some(bytes) => {
            serde_json::from_slice(&bytes).map_err(|e| format!("fastc-changes.json: {e}"))?
        }
        None => BTreeMap::new(),
    };
    let (current, approved) = if inventory.values().any(|d| d.spec.is_some()) {
        let specs = crate::specfile::SpecSet::load_detached(root).map_err(|e| e.to_string())?;
        (Some(Lock::from_specs(&specs)), Lock::read(root)?)
    } else {
        (None, None)
    };
    let mut head = sha256_hex(SCHEMA.as_bytes());
    let mut functions = Vec::new();
    for (name, def) in inventory {
        let change = changes.remove(name);
        if let Some(c) = &change {
            if c.definition_sha256 != def.definition_sha256 {
                return Err(format!("fastc-changes.json: stale definition for {name}"));
            }
            if c.author.trim().is_empty()
                || !matches!(c.commit.len(), 40 | 64)
                || !c.commit.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(format!(
                    "fastc-changes.json: expected an author and full commit ID for {name}"
                ));
            }
        }
        let version =
            |lock: &Option<Lock>| Some(lock.as_ref()?.get(def.spec.as_ref()?)?.hash.clone());
        let row = Record {
            function: name.clone(),
            definition_sha256: def.definition_sha256.clone(),
            spec: def.spec.clone(),
            spec_version: version(&current),
            approved_version: version(&approved),
            author: change.as_ref().map(|c| c.author.clone()),
            commit: change.map(|c| c.commit),
            bundle_sha256: bundle.clone(),
            previous_sha256: head,
        };
        head = digest(&row);
        functions.push(row);
    }
    if let Some(name) = changes.keys().next() {
        return Err(format!("fastc-changes.json: unknown function {name}"));
    }
    let doc = Document {
        schema: SCHEMA.into(),
        functions,
        head_sha256: head,
    };
    fs::write(out.join(FILE), encode(&doc)).map_err(|e| e.to_string())
}

fn encode(doc: &Document) -> String {
    serde_json::to_string_pretty(doc).expect("serializable provenance") + "\n"
}

fn read(path: &Path) -> Result<Option<Document>, String> {
    let Some(bytes) = optional(path)? else {
        return Ok(None);
    };
    let doc: Document =
        serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut head = sha256_hex(SCHEMA.as_bytes());
    for row in &doc.functions {
        if row.previous_sha256 != head {
            return Err(format!("broken provenance chain at {}", row.function));
        }
        head = digest(row);
    }
    if doc.schema != SCHEMA || doc.head_sha256 != head || encode(&doc).as_bytes() != bytes {
        return Err(format!(
            "invalid provenance schema, encoding or hash chain in {}",
            path.display()
        ));
    }
    Ok(Some(doc))
}

pub(crate) fn head(path: &Path) -> Result<Option<String>, String> {
    Ok(read(path)?.map(|doc| doc.head_sha256))
}

/// Check the whole chain before returning one function's JSON record.
pub fn why(path: &Path, function: &str) -> Result<String, String> {
    let doc =
        read(path)?.ok_or_else(|| format!("{} missing, run fastc build first", path.display()))?;
    let row = doc
        .functions
        .iter()
        .find(|r| r.function == function)
        .ok_or_else(|| format!("no provenance for function {function}"))?;
    Ok(serde_json::to_string_pretty(row).expect("serializable record"))
}
