//! Finding, reading and merging the config layers. Layers merge as plain
//! values: maps merge by key, lists append unless written as
//! `{ replace = [...] }`, and anything else is overridden. Each layer is also
//! checked on its own, so an error names the file it came from. An
//! environment named by `FAIRLEAD_ENV` adds its own shared and local files.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::{validate, Config, Problem};

pub const PROJECT_NAMES: [&str; 3] = ["fairlead.toml", "fairlead.yaml", "fairlead.yml"];
pub const LOCAL_NAMES: [&str; 3] = [
    "fairlead.local.toml",
    "fairlead.local.yaml",
    "fairlead.local.yml",
];
const ENV_PREFIX: &str = "FAIRLEAD_";
const ENV_SEPARATOR: &str = "__";
/// Names the environment whose files layer over the project's.
pub const ENV_NAME: &str = "FAIRLEAD_ENV";
const EXTENSIONS: [&str; 3] = ["toml", "yaml", "yml"];

#[derive(Debug, Clone, Default)]
pub struct LoadOptions {
    /// `key=value` pairs from `--set`, applied last.
    pub sets: Vec<String>,
    /// Environment variables to read `FAIRLEAD_*` layers from.
    pub env: Vec<(String, String)>,
    /// In CI the local file is ignored.
    pub ci: bool,
}

impl LoadOptions {
    pub fn from_process(sets: Vec<String>) -> Self {
        let env: Vec<(String, String)> = std::env::vars().collect();
        let ci = env
            .iter()
            .any(|(k, v)| k == "CI" && !matches!(v.as_str(), "" | "0" | "false"));
        LoadOptions { sets, env, ci }
    }
}

#[derive(Debug)]
pub struct Loaded {
    pub config: Config,
    /// The layer that set each value, by dotted key.
    pub origins: BTreeMap<String, String>,
    /// The merged config as a plain value, for display.
    pub value: Value,
    /// Files read, project first.
    pub files: Vec<PathBuf>,
    /// The directory holding the project file, or the start directory if none.
    pub root: PathBuf,
    /// The workspace file layered under the project's, if any.
    pub workspace: Option<PathBuf>,
    /// Semantic problems that don't stop loading.
    pub problems: Vec<Problem>,
    /// Settings that are valid but can't be what the author meant.
    pub warnings: Vec<Problem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConfigError {
    /// The file or layer the error came from.
    pub source: String,
    /// The dotted key, when the error is about one.
    pub key: Option<String>,
    pub message: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.key {
            Some(key) if !key.is_empty() && key != "." => {
                write!(f, "{}: {}: {}", self.source, key, self.message)
            }
            _ => write!(f, "{}: {}", self.source, self.message),
        }
    }
}

impl std::error::Error for ConfigError {}

pub(super) fn error(source: &str, key: Option<String>, message: impl Into<String>) -> ConfigError {
    ConfigError {
        source: source.to_string(),
        key,
        message: message.into(),
    }
}

/// The nearest directory holding a project file, walking up from `start`
/// and stopping at the repository root (the first directory with `.git`),
/// so a config outside the repository is never read. Two project files in
/// one directory is an error.
pub fn find_config(start: &Path) -> Result<Option<PathBuf>, ConfigError> {
    for dir in start.ancestors() {
        let found: Vec<PathBuf> = PROJECT_NAMES
            .iter()
            .map(|n| dir.join(n))
            .filter(|p| p.is_file())
            .collect();
        match found.len() {
            0 if dir.join(".git").exists() => return Ok(None),
            0 => continue,
            1 => return Ok(found.into_iter().next()),
            _ => {
                let names: Vec<String> = found.iter().map(|p| file_name(p)).collect();
                return Err(error(
                    &dir.display().to_string(),
                    None,
                    format!("more than one config file: {}", names.join(", ")),
                ));
            }
        }
    }
    Ok(None)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Which part of a loaded config is validated.
#[derive(Clone, Copy)]
enum Scope {
    All,
    Guard,
}

pub fn load(start: &Path, opts: &LoadOptions) -> Result<Loaded, ConfigError> {
    load_scoped(start, opts, Scope::All)
}

/// The config with only the version floor and `[guard]` validated. The write
/// hook reads nothing else and runs inside `guard.budget_ms` on every edit, so
/// compiling every graph edge and quarantine pattern there spent most of the
/// budget, and a problem in either turned the guard off (#268).
pub fn load_guard(start: &Path, opts: &LoadOptions) -> Result<Loaded, ConfigError> {
    load_scoped(start, opts, Scope::Guard)
}

fn load_scoped(start: &Path, opts: &LoadOptions, scope: Scope) -> Result<Loaded, ConfigError> {
    let project = find_config(start)?;
    let repo = super::workspace::git_root(start);
    if let (Some(file), None) = (&project, &repo) {
        if let Some(ws) = super::workspace::read(file)? {
            return Err(error(
                &file.display().to_string(),
                None,
                format!(
                    "this folder is a workspace of {} repositories ({}): run the command inside one of them, or `fairlead plan` here to plan them all",
                    ws.repos.len(),
                    ws.names()
                ),
            ));
        }
    }
    let workspace = match (&repo, opts.ci) {
        (Some(repo), false) => super::workspace::enclosing(repo)?.map(|w| w.file),
        _ => None,
    };
    let root = project
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| start.to_path_buf());
    load_from(project, root, opts, workspace, scope)
}

/// One named config file over the defaults, with `sets` over it and no
/// local file or environment layer: a config kept outside the repository
/// it describes, such as a benchmark's.
pub fn load_file(path: &Path, sets: &[String]) -> Result<Loaded, ConfigError> {
    let root = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let opts = LoadOptions {
        sets: sets.to_vec(),
        env: Vec::new(),
        ci: true,
    };
    load_from(Some(path.to_path_buf()), root, &opts, None, Scope::All)
}

fn load_from(
    project: Option<PathBuf>,
    root: PathBuf,
    opts: &LoadOptions,
    workspace: Option<PathBuf>,
    scope: Scope,
) -> Result<Loaded, ConfigError> {
    let mut layers: Vec<(String, Value)> = Vec::new();
    let mut files = Vec::new();
    // The workspace file goes under the repository's, without the table
    // that only it may declare.
    if let Some(path) = &workspace {
        let mut value = read_file(path)?;
        if let Some(table) = value.as_object_mut() {
            table.remove("workspace");
        }
        layers.push((format!("workspace {}", path.display()), value));
    }
    let environment = environment(opts)?;
    let mut read = |path: PathBuf| -> Result<(), ConfigError> {
        layers.push((file_name(&path), read_file(&path)?));
        files.push(path);
        Ok(())
    };
    if let Some(path) = project {
        read(path)?;
    }
    let shared = match &environment {
        Some(name) => one_of(&root, &format!("fairlead.{name}"), "environment")?,
        None => None,
    };
    let local = match (&environment, opts.ci) {
        (Some(name), false) => one_of(&root, &format!("fairlead.{name}.local"), "environment")?,
        _ => None,
    };
    if let (Some(name), None, None) = (&environment, &shared, &local) {
        let personal = if opts.ci {
            String::new()
        } else {
            format!(" or fairlead.{name}.local.toml")
        };
        return Err(error(
            ENV_NAME,
            None,
            format!("no fairlead.{name}.toml{personal} next to the project file"),
        ));
    }
    if let Some(path) = shared {
        read(path)?;
    }
    if !opts.ci {
        if let Some(path) = local_file(&root)? {
            read(path)?;
        }
    }
    if let Some(path) = local {
        read(path)?;
    }
    // Packs go under every file, so a project's own rules and barriers
    // come after them and `{ replace = [...] }` can drop a pack's.
    let packs = super::packs::layers(&layers, &root)?;
    layers.splice(0..0, packs);
    let mut env: Vec<&(String, String)> = opts.env.iter().collect();
    env.sort();
    for (name, raw) in env {
        if let Some(key) = env_key(name) {
            layers.push((format!("env {name}"), nested(&key, parse_scalar(raw))));
        }
    }
    for set in &opts.sets {
        let (key, raw) = set
            .split_once('=')
            .ok_or_else(|| error("--set", None, format!("expected key=value, got `{set}`")))?;
        layers.push((
            "--set".to_string(),
            nested(key.trim(), parse_scalar(raw.trim())),
        ));
    }
    if let Some((label, _)) = layers
        .iter()
        .find(|(label, v)| !label.starts_with("workspace ") && v.get("workspace").is_some())
    {
        return Err(error(
            label,
            Some("workspace".into()),
            "only a workspace file, in the folder above its repositories, declares `[workspace]`",
        ));
    }
    for (label, value) in &layers {
        typed(label, value.clone()).map_err(|e| later_floor(label, value).unwrap_or(e))?;
    }
    let mut merged = serde_json::to_value(Config::default()).expect("defaults serialize");
    let mut origins = BTreeMap::new();
    record(&merged, "", "default", &mut origins);
    let mut warnings = Vec::new();
    for (label, value) in layers {
        empty_appends(&merged, &value, &label, "", &mut warnings);
        merge(&mut merged, value, &label, "", &mut origins);
    }
    let config = typed("merged config", merged.clone())?;
    collected_needs(&config, &mut warnings);
    let problems = match scope {
        Scope::All => validate(&config),
        Scope::Guard => super::validate::validate_guard(&config),
    };
    Ok(Loaded {
        config,
        origins,
        value: merged,
        files,
        root,
        workspace,
        problems,
        warnings,
    })
}

/// The environment `FAIRLEAD_ENV` names, if any: lowercase letters, digits
/// and dashes, so it can only name a file beside the project file.
fn environment(opts: &LoadOptions) -> Result<Option<String>, ConfigError> {
    let Some((_, name)) = opts
        .env
        .iter()
        .find(|(k, v)| k == ENV_NAME && !v.is_empty())
    else {
        return Ok(None);
    };
    let valid = name
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-')
        && name != "local";
    if !valid {
        return Err(error(
            ENV_NAME,
            None,
            format!("`{name}` isn't an environment name: lowercase letters, digits and dashes, and not `local`"),
        ));
    }
    Ok(Some(name.clone()))
}

/// `<stem>.toml`, `.yaml` or `.yml` in `root`; two of them is an error.
fn one_of(root: &Path, stem: &str, what: &str) -> Result<Option<PathBuf>, ConfigError> {
    let found: Vec<PathBuf> = EXTENSIONS
        .iter()
        .map(|ext| root.join(format!("{stem}.{ext}")))
        .filter(|p| p.is_file())
        .collect();
    if found.len() > 1 {
        let names: Vec<String> = found.iter().map(|p| file_name(p)).collect();
        return Err(error(
            &root.display().to_string(),
            None,
            format!("more than one {what} config file: {}", names.join(", ")),
        ));
    }
    Ok(found.into_iter().next())
}

fn local_file(root: &Path) -> Result<Option<PathBuf>, ConfigError> {
    one_of(root, "fairlead.local", "local")
}

/// One config file as written, before it's merged or typed.
pub fn read_layer(path: &Path) -> Result<Value, ConfigError> {
    read_file(path)
}

fn read_file(path: &Path) -> Result<Value, ConfigError> {
    let label = file_name(path);
    let text = std::fs::read_to_string(path).map_err(|e| error(&label, None, e.to_string()))?;
    let value: Value = if label.ends_with(".toml") {
        toml::from_str(&text).map_err(|e| error(&label, None, e.to_string().trim().to_string()))?
    } else {
        serde_saphyr::from_str(&text)
            .map_err(|e| error(&label, None, e.to_string().trim().to_string()))?
    };
    Ok(match value {
        Value::Null => Value::Object(Map::new()),
        other => other,
    })
}

/// A layer written for a later Fairlead can hold keys this binary doesn't
/// know, and its `fairlead` floor is the answer that says what to do.
fn later_floor(label: &str, value: &Value) -> Option<ConfigError> {
    let pin = value.get("fairlead")?.as_str()?;
    super::validate::needs_later(pin)?.then(|| {
        error(
            label,
            Some("fairlead".into()),
            super::validate::needs_later_message(pin),
        )
    })
}

fn typed(label: &str, value: Value) -> Result<Config, ConfigError> {
    serde_path_to_error::deserialize(value).map_err(|e| {
        let key = e.path().to_string();
        error(label, Some(key), e.into_inner().to_string())
    })
}

/// `FAIRLEAD_TESTS__UNREACHED` is `tests.unreached`. A name without the
/// separator isn't config, which leaves room for other variables.
fn env_key(name: &str) -> Option<String> {
    let rest = name.strip_prefix(ENV_PREFIX)?;
    if !rest.contains(ENV_SEPARATOR) {
        return None;
    }
    Some(
        rest.split(ENV_SEPARATOR)
            .map(str::to_ascii_lowercase)
            .collect::<Vec<_>>()
            .join("."),
    )
}

/// A TOML literal when it parses as one (`true`, `3`, `["a"]`,
/// `{ replace = ["a"] }`), else a string; a date stays a string.
fn parse_scalar(raw: &str) -> Value {
    toml::from_str::<toml::Table>(&format!("v = {raw}"))
        .ok()
        .and_then(|t| t.get("v").cloned())
        .filter(|v| !matches!(v, toml::Value::Datetime(_)))
        .and_then(|v| serde_json::to_value(v).ok())
        .unwrap_or_else(|| Value::String(raw.to_string()))
}

fn nested(key: &str, value: Value) -> Value {
    key.rsplit('.').fold(value, |inner, part| {
        let mut map = Map::new();
        map.insert(part.to_string(), inner);
        Value::Object(map)
    })
}

fn join(prefix: &str, key: &str) -> String {
    if prefix.is_empty() {
        key.to_string()
    } else {
        format!("{prefix}.{key}")
    }
}

fn replacement(value: &Value) -> Option<&Vec<Value>> {
    match value {
        Value::Object(map) if map.len() == 1 => map.get("replace").and_then(Value::as_array),
        _ => None,
    }
}

/// Where the merge check collects what an unmet need leaves out, the need's
/// `proved_in` no longer decides anything, though it reads as if it did.
fn collected_needs(config: &Config, out: &mut Vec<Problem>) {
    if !config.ci.settle {
        return;
    }
    for (at, need) in config.needs.items().iter().enumerate() {
        if need.proved_in.is_some() {
            out.push(Problem {
                key: format!("needs[{at}].proved_in"),
                message: format!(
                    "`ci.settle` is on, so the merge check collects what need `{}` leaves out and `proved_in` no longer lets the gate pass; it can be removed",
                    need.id
                ),
            });
        }
    }
}

/// Lists append across layers, so `[]` over a list that already has items
/// changes nothing, though it reads as "clear it".
fn empty_appends(base: &Value, over: &Value, label: &str, path: &str, out: &mut Vec<Problem>) {
    if replacement(over).is_some() {
        return;
    }
    match (base, over) {
        (Value::Object(base_map), Value::Object(over_map)) => {
            for (key, value) in over_map {
                if let Some(inherited) = base_map.get(key) {
                    empty_appends(inherited, value, label, &join(path, key), out);
                }
            }
        }
        (Value::Array(inherited), Value::Array(items))
            if items.is_empty() && !inherited.is_empty() =>
        {
            out.push(Problem {
                key: path.to_string(),
                message: format!(
                    "`[]` in {label} appends nothing, so the {} inherited item(s) stay; `{{ replace = [] }}` clears the list",
                    inherited.len()
                ),
            });
        }
        _ => {}
    }
}

fn merge(
    base: &mut Value,
    over: Value,
    label: &str,
    path: &str,
    origins: &mut BTreeMap<String, String>,
) {
    if let Some(items) = replacement(&over) {
        *base = Value::Array(items.clone());
        origins.retain(|k, _| k != path && !k.starts_with(&format!("{path}.")));
        origins.insert(path.to_string(), label.to_string());
        return;
    }
    match (base, over) {
        (Value::Object(base_map), Value::Object(over_map)) => {
            for (key, value) in over_map {
                let child = join(path, &key);
                let slot = base_map.entry(key).or_insert(Value::Null);
                merge(slot, value, label, &child, origins);
            }
        }
        (Value::Array(base_items), Value::Array(over_items)) => {
            if !over_items.is_empty() {
                base_items.extend(over_items);
                let before = origins.get(path).cloned();
                let joined = match before {
                    Some(b) if b != label => format!("{b} + {label}"),
                    _ => label.to_string(),
                };
                origins.insert(path.to_string(), joined);
            }
        }
        (slot, value) => {
            origins.retain(|k, _| k != path && !k.starts_with(&format!("{path}.")));
            record(&value, path, label, origins);
            *slot = value;
        }
    }
}

fn record(value: &Value, path: &str, label: &str, origins: &mut BTreeMap<String, String>) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            for (key, child) in map {
                record(child, &join(path, key), label, origins);
            }
        }
        _ => {
            origins.insert(path.to_string(), label.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_layer_for_a_later_version_names_the_version_before_its_unknown_keys() {
        let later = json!({"fairlead": "99.0", "insights": {"dir": "x"}});
        let err = typed("fairlead.toml", later.clone())
            .map_err(|e| later_floor("fairlead.toml", &later).unwrap_or(e))
            .unwrap_err();
        assert_eq!(err.key.as_deref(), Some("fairlead"));
        assert!(
            err.message
                .starts_with("this config needs Fairlead 99.0 or later"),
            "{err}"
        );

        let current = json!({"fairlead": "0.1", "insights": {"dir": "x"}});
        assert!(later_floor("fairlead.toml", &current).is_none());
        let err = typed("fairlead.toml", current).unwrap_err();
        assert!(err.message.contains("unknown field `insights`"), "{err}");
        assert!(later_floor("fairlead.toml", &json!({"insights": {}})).is_none());
    }

    #[test]
    fn env_names_map_to_dotted_keys_and_others_are_ignored() {
        assert_eq!(
            env_key("FAIRLEAD_TESTS__UNREACHED").as_deref(),
            Some("tests.unreached")
        );
        assert_eq!(
            env_key("FAIRLEAD_PLAN__RUN_ALL").as_deref(),
            Some("plan.run_all")
        );
        assert_eq!(env_key("FAIRLEAD_BYPASS"), None);
        assert_eq!(env_key("OTHER__THING"), None);
    }

    #[test]
    fn scalars_parse_as_toml_literals_or_fall_back_to_strings() {
        assert_eq!(parse_scalar("true"), json!(true));
        assert_eq!(parse_scalar("30"), json!(30));
        assert_eq!(parse_scalar("[\"a\", \"b\"]"), json!(["a", "b"]));
        assert_eq!(parse_scalar("all"), json!("all"));
        assert_eq!(parse_scalar("2024-01-01"), json!("2024-01-01"));
    }

    #[test]
    fn lists_append_and_replace_replaces() {
        let mut origins = BTreeMap::new();
        let mut base = json!({ "plan": { "run_all": ["a"] } });
        record(&base, "", "default", &mut origins);
        merge(
            &mut base,
            json!({ "plan": { "run_all": ["b"] } }),
            "one",
            "",
            &mut origins,
        );
        assert_eq!(base, json!({ "plan": { "run_all": ["a", "b"] } }));
        assert_eq!(origins["plan.run_all"], "default + one");
        merge(
            &mut base,
            json!({ "plan": { "run_all": { "replace": ["c"] } } }),
            "two",
            "",
            &mut origins,
        );
        assert_eq!(base, json!({ "plan": { "run_all": ["c"] } }));
        assert_eq!(origins["plan.run_all"], "two");
    }

    #[test]
    fn scalars_override_and_record_their_layer() {
        let mut origins = BTreeMap::new();
        let mut base = json!({ "tests": { "unreached": "module" } });
        record(&base, "", "default", &mut origins);
        merge(
            &mut base,
            json!({ "tests": { "unreached": "all" } }),
            "--set",
            "",
            &mut origins,
        );
        assert_eq!(base["tests"]["unreached"], "all");
        assert_eq!(origins["tests.unreached"], "--set");
    }
}
