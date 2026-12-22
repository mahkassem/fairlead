use std::cell::OnceCell;
use std::collections::BTreeSet;
use std::path::Path;

use fairlead_core::config;
use fairlead_core::pattern::Pattern;
use fairlead_lang::tree_sitter::Tree;

use crate::citations::Citations;
use crate::commands::Commands;
use crate::comments::Comments;
use crate::external::External;
use crate::finding::{self, Finding};
use crate::migrations::Migrations;
use crate::names::Names;
use crate::secret_paths::SecretPaths;
use crate::size::Size;

/// A file as the presets read it: its path from the project root, its text,
/// and its syntax tree, parsed at most once however many presets ask.
pub struct Source<'a> {
    pub path: &'a str,
    pub text: &'a str,
    tree: OnceCell<Option<Tree>>,
}

impl<'a> Source<'a> {
    /// A leading byte-order mark is dropped, so line 1 reads as it looks.
    pub fn new(path: &'a str, text: &'a str) -> Source<'a> {
        Source {
            path,
            text: text.strip_prefix('\u{feff}').unwrap_or(text),
            tree: OnceCell::new(),
        }
    }

    /// None for a file that isn't JavaScript or TypeScript.
    pub fn tree(&self) -> Option<&Tree> {
        self.tree
            .get_or_init(|| fairlead_lang::extract::parse(self.path, self.text.as_bytes()))
            .as_ref()
    }
}

/// A family of rules configured together, such as `[guard.comments]`.
pub trait Preset: Send + Sync {
    /// Its `[guard.*]` table, as the config names it.
    fn table(&self) -> &'static str;
    /// The rule ids it reports that count against the baseline.
    fn ratcheted(&self) -> Vec<&'static str>;
    fn applies(&self, path: &str) -> bool;
    fn check(&self, source: &Source<'_>) -> Vec<Finding>;
}

/// Files a preset reads: any of `files`, none of `exclude`.
#[derive(Debug)]
pub(crate) struct Scope {
    files: Vec<Pattern>,
    exclude: Vec<Pattern>,
}

pub(crate) fn compile(globs: &[String]) -> Result<Vec<Pattern>, String> {
    globs.iter().map(|g| Pattern::new(g)).collect()
}

impl Scope {
    pub(crate) fn new(files: &[String], exclude: &[String]) -> Result<Scope, String> {
        Ok(Scope {
            files: compile(files)?,
            exclude: compile(exclude)?,
        })
    }

    pub(crate) fn contains(&self, path: &str) -> bool {
        self.files.iter().any(|p| p.is_match(path))
            && !self.exclude.iter().any(|p| p.is_match(path))
    }
}

/// Whether a path is a source file, told by not being a document, data or
/// configuration, so a language Fairlead doesn't parse counts too.
fn holds_code(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => !matches!(
            ext.to_ascii_lowercase().as_str(),
            "md" | "txt" | "json" | "jsonc" | "toml" | "yml" | "yaml" | "lock" | "xml" | "ini"
        ),
        _ => false,
    }
}

/// Every configured rule. A preset that isn't configured adds nothing.
/// Per-file presets run through `lint`; the rules that read the whole tree
/// or its history, and the external commands, are run by each stage.
pub struct Guard {
    presets: Vec<Box<dyn Preset>>,
    exclude: Vec<Pattern>,
    cite: std::collections::BTreeMap<String, String>,
    pub migrations: Option<Migrations>,
    pub commands: Commands,
    pub external: Vec<External>,
    /// `[guard.paths]`, read by the commit and check stages only.
    pub paths: Option<SecretPaths>,
    /// The paths rule is on only by default, which alone isn't a rule set.
    paths_built_in: bool,
}

impl Guard {
    /// `root` is the project root, which `citations.headings_in` is read from.
    pub fn new(config: &config::Guard, root: &Path) -> Result<Guard, String> {
        let mut presets: Vec<Box<dyn Preset>> = Vec::new();
        if let Some(size) = &config.size {
            presets.push(Box::new(Size::new(size)?));
        }
        if let Some(comments) = &config.comments {
            presets.push(Box::new(Comments::new(comments)?));
        }
        if let Some(names) = &config.test_names {
            presets.push(Box::new(Names::new(names)?));
        }
        if let Some(citations) = &config.citations {
            presets.push(Box::new(Citations::new(citations, root)?));
        }
        Ok(Guard {
            presets,
            exclude: compile(config.exclude.items())?,
            cite: config.cite.clone(),
            migrations: config
                .migrations
                .as_ref()
                .map(Migrations::new)
                .transpose()?,
            commands: Commands::new(config.commands.items())?,
            external: config.external.items().iter().map(External::new).collect(),
            paths: config
                .paths
                .rules()
                .map(|p| SecretPaths::new(&p))
                .transpose()?,
            paths_built_in: config.paths.built_in(),
        })
    }

    /// No rule the project configured; the built-in paths rule doesn't count.
    pub fn is_empty(&self) -> bool {
        self.presets.is_empty()
            && self.migrations.is_none()
            && self.commands.is_empty()
            && self.external.is_empty()
            && (self.paths.is_none() || self.paths_built_in)
    }

    /// Whether `guard.exclude` keeps every rule from this path.
    pub fn excluded(&self, path: &str) -> bool {
        self.exclude.iter().any(|p| p.is_match(path))
    }

    /// Appends each rule's `cite` note to its findings' messages.
    pub fn cite(&self, found: &mut [Finding]) {
        for f in found {
            if let Some(note) = self.cite.get(f.rule) {
                f.message = format!("{} ({note})", f.message);
            }
        }
    }

    /// Whether any preset reads this path.
    pub fn reads(&self, path: &str) -> bool {
        !self.exclude.iter().any(|p| p.is_match(path))
            && self.presets.iter().any(|r| r.applies(path))
    }

    /// The `[guard.*]` tables whose rules read this path, in config order;
    /// the commit and check stages' migrations included.
    pub fn tables_for(&self, path: &str) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = Vec::new();
        if !self.exclude.iter().any(|p| p.is_match(path)) {
            out.extend(
                self.presets
                    .iter()
                    .filter(|r| r.applies(path))
                    .map(|r| r.table()),
            );
        }
        if self.migrations.as_ref().is_some_and(|m| m.covers(path)) {
            out.push("migrations");
        }
        out
    }

    /// The `[guard.*]` tables whose `files` match nothing `tracked` holds, so
    /// their rules check nothing; `guard.exclude` leaves files out on purpose,
    /// so it isn't counted. None while no file holds code yet, as in a
    /// new repository whose rules came first.
    pub fn unmatched(&self, tracked: &[String]) -> Vec<&'static str> {
        if !tracked.iter().any(|p| holds_code(p)) {
            return Vec::new();
        }
        self.presets
            .iter()
            .filter(|r| !tracked.iter().any(|p| r.applies(p)))
            .map(|r| r.table())
            .collect()
    }

    pub fn ratcheted(&self) -> BTreeSet<&'static str> {
        let external = self.external.iter().filter(|e| e.ratchet).map(|e| e.id);
        let paths = self
            .paths
            .as_ref()
            .filter(|p| p.ratchet == Some(true))
            .map(|_| crate::secret_paths::RULE);
        self.presets
            .iter()
            .flat_map(|p| p.ratcheted())
            .chain(external)
            .chain(paths)
            .collect()
    }

    /// Every finding in one file, in reading order.
    pub fn lint(&self, source: &Source<'_>) -> Vec<Finding> {
        if !self.reads(source.path) {
            return Vec::new();
        }
        let mut found: Vec<Finding> = self
            .presets
            .iter()
            .filter(|p| p.applies(source.path))
            .flat_map(|p| p.check(source))
            .collect();
        self.cite(&mut found);
        finding::sort(&mut found);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(file_lines: Option<u32>, ratchet: bool) -> config::Guard {
        config::Guard {
            size: Some(config::SizeRules {
                files: vec!["src/**".to_string()].into(),
                exclude: vec!["src/gen/**".to_string()].into(),
                file_lines,
                ratchet,
                ..config::SizeRules::default()
            }),
            ..config::Guard::default()
        }
    }

    #[test]
    fn a_preset_that_is_not_configured_adds_nothing() {
        let guard = Guard::new(&config::Guard::default(), Path::new(".")).unwrap();
        assert!(
            guard.is_empty(),
            "the built-in paths rule alone is no rule set"
        );
        assert!(guard.paths.is_some());
        let off = config::Guard {
            paths: config::PathsSetting::Switch(false),
            ..config::Guard::default()
        };
        assert!(Guard::new(&off, Path::new(".")).unwrap().paths.is_none());
        let strict = config::Guard {
            paths: config::PathsSetting::Rules(config::SecretPaths {
                ratchet: Some(true),
                ..config::SecretPaths::default()
            }),
            ..config::Guard::default()
        };
        let strict = Guard::new(&strict, Path::new(".")).unwrap();
        assert!(!strict.is_empty() && strict.ratcheted().contains("secret-path"));
    }

    #[test]
    fn a_preset_reads_only_its_files_and_never_an_excluded_one() {
        let mut config = size(Some(1), true);
        config.exclude = vec!["src/vendor/**".to_string()].into();
        let guard = Guard::new(&config, Path::new(".")).unwrap();
        assert!(guard.reads("src/a.ts"));
        assert!(!guard.reads("lib/a.ts"));
        assert!(!guard.reads("src/gen/a.ts"));
        assert!(!guard.reads("src/vendor/a.ts"));
        assert!(guard
            .lint(&Source::new("src/vendor/a.ts", "a\nb\n"))
            .is_empty());
    }

    #[test]
    fn a_rule_whose_files_match_nothing_is_named_once_there_is_code() {
        let guard = Guard::new(&size(Some(1), true), Path::new(".")).unwrap();
        let unmatched = |paths: &[&str]| {
            guard.unmatched(&paths.iter().map(|p| p.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(unmatched(&["lib/a.ts", "README.md"]), ["size"]);
        assert_eq!(unmatched(&["src/gen/a.ts"]), ["size"], "excluded is unread");
        assert!(unmatched(&["src/a.ts"]).is_empty());
        assert!(unmatched(&["README.md", "package.json", ".gitignore", "LICENSE"]).is_empty());
    }

    #[test]
    fn ratchet_is_the_presets_choice() {
        let ratcheted = Guard::new(&size(Some(1), true), Path::new("."))
            .unwrap()
            .ratcheted();
        assert!(ratcheted.contains("file-length") && ratcheted.contains("function-length"));
        assert!(Guard::new(&size(Some(1), false), Path::new("."))
            .unwrap()
            .ratcheted()
            .is_empty());
    }

    #[test]
    fn a_cite_is_appended_to_its_rules_messages() {
        let mut config = size(Some(1), true);
        config
            .cite
            .insert("file-length".into(), "guide, section 6".into());
        let found = Guard::new(&config, Path::new("."))
            .unwrap()
            .lint(&Source::new("src/a.ts", "a\nb\n"));
        assert_eq!(
            found[0].message,
            "file is 2 lines, over 1 (guide, section 6)"
        );
    }

    #[test]
    fn a_byte_order_mark_does_not_hide_a_header_comment() {
        assert_eq!(Source::new("a.ts", "\u{feff}// a\n").text, "// a\n");
    }

    #[test]
    fn the_tree_is_parsed_only_for_javascript_and_typescript() {
        assert!(Source::new("a.ts", "const a = 1\n").tree().is_some());
        assert!(Source::new("a.sql", "select 1;\n").tree().is_none());
    }
}
