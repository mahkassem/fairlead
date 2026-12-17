//! `doctor`'s lines on config that no longer fits the repository it sits in,
//! such as one copied from a sibling and left (#276): a floor older than a key
//! the config uses, and an environment layer that no workflow selects.

use std::path::Path;

use fairlead_core::config::Loaded;
use regex::Regex;

pub fn lines(loaded: &Loaded) -> String {
    let mut out = String::new();
    if let Some((pin, want, key)) = crate::migrate_cmd::floor_behind(loaded) {
        out.push_str(&format!(
            "warning: the config's floor `fairlead = \"{pin}\"` is older than `{key}`, which {want} added, so an older binary misreads it instead of asking for {want}; `fairlead migrate --write` raises it\n"
        ));
    }
    if !loaded.files.is_empty() {
        for name in unselected(&loaded.root) {
            out.push_str(&format!(
                "note: {name} applies only where FAIRLEAD_ENV selects it, and no workflow under .github/ does\n"
            ));
        }
    }
    out
}

/// The environment layers beside the project file that nothing under
/// `.github/` selects, by `FAIRLEAD_ENV` or `--env`. Without workflows there is
/// no CI to miss them, so nothing is reported.
fn unselected(root: &Path) -> Vec<String> {
    let workflows = root.join(".github/workflows");
    if !workflows.is_dir() {
        return Vec::new();
    }
    let ci = yaml_under(&root.join(".github"));
    layers(root)
        .into_iter()
        .filter(|(_, env)| !selects(&ci, env))
        .map(|(file, _)| file)
        .collect()
}

/// `fairlead.<env>.toml` and its YAML forms, as (file name, env); the local
/// files are personal and never meant for CI.
fn layers(root: &Path) -> Vec<(String, String)> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut found: Vec<(String, String)> = entries
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().into_owned();
            let stem = ["toml", "yaml", "yml"]
                .iter()
                .find_map(|ext| file.strip_suffix(&format!(".{ext}")))?;
            let env = stem.strip_prefix("fairlead.")?;
            let named = !env.is_empty()
                && env != "local"
                && !env.ends_with(".local")
                && env
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            named.then(|| (file.clone(), env.to_string()))
        })
        .collect();
    found.sort();
    found
}

fn selects(text: &str, env: &str) -> bool {
    let env = regex::escape(env);
    let by_var = format!(r#"FAIRLEAD_ENV["']?\s*[:=]\s*["']?{env}["']?(\s|$)"#);
    let by_flag = format!(r#"--env[=\s]+["']?{env}["']?(\s|$)"#);
    [by_var, by_flag]
        .iter()
        .any(|p| Regex::new(&format!("(?m){p}")).is_ok_and(|r| r.is_match(text)))
}

/// Every workflow and action file under `.github/`, joined.
fn yaml_under(dir: &Path) -> String {
    let mut text = String::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return text;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            text.push_str(&yaml_under(&path));
        } else if path.extension().is_some_and(|e| e == "yml" || e == "yaml") {
            text.push_str(&std::fs::read_to_string(&path).unwrap_or_default());
            text.push('\n');
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::selects;

    #[test]
    fn a_layer_is_selected_by_the_variable_or_the_flag_and_by_nothing_else() {
        assert!(selects("env:\n  FAIRLEAD_ENV: e2e\n", "e2e"));
        assert!(selects("run: FAIRLEAD_ENV=e2e bunx fairlead done\n", "e2e"));
        assert!(selects("run: bunx fairlead plan --env e2e\n", "e2e"));
        assert!(selects("run: bunx fairlead plan --env=\"e2e\"\n", "e2e"));
        assert!(!selects("env:\n  FAIRLEAD_ENV: e2e-full\n", "e2e"));
        assert!(!selects("# FAIRLEAD_ENV is unset here\n", "e2e"));
    }
}
