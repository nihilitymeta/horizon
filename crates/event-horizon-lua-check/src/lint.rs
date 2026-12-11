//! The lint pass: each script is parsed (full_moon, Luau syntax) and linted with selene's default
//! lints. The mod API's globals come from its type definitions (`api_std`): `horizon` has the API's
//! members as fields, so a misspelt member is an `incorrect_standard_library_use` error. Selene's own
//! lint levels are kept: a lint that is a warning in selene is a warning here.
//!
//! A mod's entries run in one environment, in manifest order (`[lua] entries`), so a global an
//! entry sets at its top level is there for the entries after it. A name declared `local` in an
//! entry is not shared: the host keeps chunk locals private. [`shared_globals`] gives each entry
//! those globals, and the ones it sets for a later entry, as globals of any kind: reading them is
//! not `undefined_variable`, and setting them is not `unscoped_variables`. Function bodies in an
//! earlier entry may also name a later entry's globals (handlers run after every entry has loaded);
//! that is an approximation — a function called while an earlier entry is still loading can be
//! treated as knowing a later global. A global read at an entry's top level, before the entry that
//! sets it, stays an error.

use std::collections::BTreeSet;

use full_moon::ast::{Ast, FunctionBody, Prefix, Stmt, Var};
use full_moon::visitors::Visitor;
use selene_lib::lints::Severity;
use selene_lib::standard_library::{Field, FieldKind, StandardLibrary};
use selene_lib::{Checker, CheckerConfig};

use crate::api_std;
use crate::emit::TYPES;
use crate::finding::{Finding, Level, line_col};

pub struct Linter {
    std: StandardLibrary,
    checker: Checker<serde_json::Value>,
}

impl Linter {
    pub fn new() -> Result<Linter, String> {
        let mut std =
            StandardLibrary::from_name("luau").ok_or("selene has no Luau standard library")?;
        std.extend(api_std::from_types(TYPES));
        let checker = checker(std.clone())?;
        Ok(Linter { std, checker })
    }

    /// Lints a parsed script. A lint that selene sets to allow is not reported.
    pub fn lint(&self, file: &str, text: &str, ast: &Ast) -> Vec<Finding> {
        findings(&self.checker, file, text, ast)
    }

    /// [`Linter::lint`] with `shared` (from [`shared_globals`]) as globals of any kind.
    pub fn lint_sharing(
        &self,
        file: &str,
        text: &str,
        ast: &Ast,
        shared: &BTreeSet<String>,
    ) -> Result<Vec<Finding>, String> {
        if shared.is_empty() {
            return Ok(self.lint(file, text, ast));
        }
        let mut std = self.std.clone();
        // `any`, as a plain global in `api_std.rs`: the entry may set it, call it and index it.
        // Keep names the Luau / mod API std already defines (for example `horizon`), so a shared
        // name does not wipe typed members and hide `incorrect_standard_library_use`.
        for name in shared {
            std.globals
                .entry(name.clone())
                .or_insert_with(|| Field::from_field_kind(FieldKind::Any));
        }
        Ok(findings(&checker(std)?, file, text, ast))
    }
}

fn checker(std: StandardLibrary) -> Result<Checker<serde_json::Value>, String> {
    Checker::new(CheckerConfig::default(), std)
        .map_err(|error| format!("selene's configuration: {error}"))
}

fn findings(
    checker: &Checker<serde_json::Value>,
    file: &str,
    text: &str,
    ast: &Ast,
) -> Vec<Finding> {
    checker
        .test_on(ast)
        .into_iter()
        .filter_map(|found| {
            let level = match found.severity {
                Severity::Error => Level::Error,
                Severity::Warning => Level::Warning,
                Severity::Allow => return None,
            };
            let (line, column) = line_col(text, found.diagnostic.primary_label.range.0 as usize);
            Some(Finding::at(
                file,
                line,
                column,
                level,
                format!("{} ({})", found.diagnostic.message, found.diagnostic.code),
            ))
        })
        .collect()
}

/// For each entry (in manifest order; `None` for one that did not parse), the globals it shares
/// with the others:
///
/// - those an earlier entry sets at its top level;
/// - those it sets at its top level that another entry names where it may: a later entry
///   anywhere, an earlier one inside function bodies;
/// - those a later entry sets at its top level that it names only inside function bodies. A
///   function body runs when it is called, which for a handler is after every entry has run; a
///   name read at an entry's top level runs as the entry loads, before the later entry sets it.
pub fn shared_globals(entries: &[Option<&Ast>]) -> Vec<BTreeSet<String>> {
    let set: Vec<BTreeSet<String>> = entries
        .iter()
        .map(|ast| ast.map(top_level_globals).unwrap_or_default())
        .collect();
    let named: Vec<Names> = entries
        .iter()
        .map(|ast| {
            let mut names = Names::default();
            if let Some(ast) = ast {
                names.visit_ast(ast);
            }
            names
        })
        .collect();
    (0..entries.len())
        .map(|i| {
            let earlier = set[..i].iter().flatten();
            let own = set[i].iter().filter(|name| {
                let earlier = named[..i].iter().any(|n| n.in_functions_only(name));
                earlier || named[i + 1..].iter().any(|n| n.names(name))
            });
            let later = set[i + 1..]
                .iter()
                .flatten()
                .filter(|name| named[i].in_functions_only(name));
            earlier.chain(own).chain(later).cloned().collect()
        })
        .collect()
}

/// The globals a script sets at its top level: `name = ...` and `function name() ... end`.
/// Assignments to names already declared `local` (or `local function`) in this chunk are not
/// globals: those stay private to the entry, as they do in the host.
fn top_level_globals(ast: &Ast) -> BTreeSet<String> {
    let mut locals = BTreeSet::new();
    let mut names = BTreeSet::new();
    for stmt in ast.nodes().stmts() {
        match stmt {
            Stmt::LocalAssignment(local) => {
                for name in local.names() {
                    locals.insert(name.token().to_string());
                }
            }
            Stmt::LocalFunction(function) => {
                locals.insert(function.name().token().to_string());
            }
            Stmt::Assignment(assignment) => {
                for var in assignment.variables() {
                    if let Var::Name(name) = var {
                        let name = name.token().to_string();
                        if !locals.contains(&name) {
                            names.insert(name);
                        }
                    }
                }
            }
            Stmt::FunctionDeclaration(function) => {
                let name = function.name();
                if name.method_name().is_none() && name.names().len() == 1 {
                    let first = name.names().iter().next().expect("one name");
                    let name = first.token().to_string();
                    if !locals.contains(&name) {
                        names.insert(name);
                    }
                }
            }
            _ => {}
        }
    }
    names
}

/// Every plain name a script reads or sets (`name`, `name.field`, `name(...)`), split by where:
/// at its top level, or inside a function body.
#[derive(Default)]
struct Names {
    top: BTreeSet<String>,
    inner: BTreeSet<String>,
    depth: usize,
}

impl Names {
    fn names(&self, name: &str) -> bool {
        self.top.contains(name) || self.inner.contains(name)
    }

    fn in_functions_only(&self, name: &str) -> bool {
        self.inner.contains(name) && !self.top.contains(name)
    }

    fn add(&mut self, name: String) {
        if self.depth == 0 {
            self.top.insert(name);
        } else {
            self.inner.insert(name);
        }
    }
}

impl Visitor for Names {
    fn visit_function_body(&mut self, _body: &FunctionBody) {
        self.depth += 1;
    }

    fn visit_function_body_end(&mut self, _body: &FunctionBody) {
        self.depth -= 1;
    }

    fn visit_var(&mut self, var: &Var) {
        if let Var::Name(name) = var {
            self.add(name.token().to_string());
        }
    }

    fn visit_prefix(&mut self, prefix: &Prefix) {
        if let Prefix::Name(name) = prefix {
            self.add(name.token().to_string());
        }
    }
}

/// Parses a script with Luau syntax. A syntax error is a finding at the place full_moon names.
pub fn parse(file: &str, text: &str) -> Result<Ast, Vec<Finding>> {
    full_moon::parse(text).map_err(|errors| {
        errors
            .iter()
            .map(|error| {
                let start = match error {
                    full_moon::Error::AstError(found) => found.range().0,
                    full_moon::Error::TokenizerError(found) => found.range().0,
                };
                Finding::at(
                    file,
                    start.line(),
                    start.character(),
                    Level::Error,
                    format!("syntax error: {}", error.error_message()),
                )
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lint_text(text: &str) -> Vec<Finding> {
        let linter = Linter::new().expect("selene's standard library");
        let ast = parse("main.luau", text).expect("the script parses");
        linter.lint("main.luau", text, &ast)
    }

    #[test]
    fn a_call_into_the_mod_api_is_not_an_undefined_variable() {
        assert!(
            lint_text("horizon.on(\"server_tick\", function() end)\nhorizon.log(\"hi\")\n")
                .iter()
                .all(|f| !f.text.contains("undefined_variable"))
        );
    }

    #[test]
    fn a_misspelt_member_of_the_mod_api_is_an_error_naming_it() {
        let found = lint_text("horizon.on_ticks(\"server_tick\", function() end)\n");
        let misspelt: Vec<&Finding> = found
            .iter()
            .filter(|f| f.text.contains("on_ticks"))
            .collect();
        assert_eq!(misspelt.len(), 1, "{found:?}");
        assert_eq!(misspelt[0].level, Level::Error);
        assert_eq!((misspelt[0].line, misspelt[0].column), (1, 1));
    }

    #[test]
    fn the_real_members_of_the_mod_api_are_not_reported() {
        let found = lint_text(
            "local function f()\n\thorizon.log(\"hi\")\n\tlocal _s = horizon.setting(\"k\")\n\tlocal _b = horizon.block\n\tlocal _n = horizon.none\nend\nhorizon.on(\"server_tick\", f)\n",
        );
        assert!(
            found.iter().all(|f| !f.text.contains("standard_library")),
            "{found:?}"
        );
        assert!(
            found.iter().all(|f| !f.text.contains("undefined_variable")),
            "{found:?}"
        );
    }

    /// Lints `entries` as one mod's entries, in this order.
    fn lint_entries(entries: &[&str]) -> Vec<Vec<Finding>> {
        let linter = Linter::new().expect("selene's standard library");
        let asts: Vec<Ast> = entries
            .iter()
            .map(|text| parse("entry.luau", text).expect("the script parses"))
            .collect();
        let shared = shared_globals(&asts.iter().map(Some).collect::<Vec<_>>());
        entries
            .iter()
            .zip(&asts)
            .zip(&shared)
            .map(|((text, ast), shared)| {
                linter
                    .lint_sharing("entry.luau", text, ast, shared)
                    .expect("selene's configuration")
            })
            .collect()
    }

    fn codes(found: &[Finding]) -> Vec<&str> {
        found
            .iter()
            .filter_map(|f| f.text.rsplit_once(" (").map(|(_, code)| code))
            .collect()
    }

    #[test]
    fn a_global_an_entry_sets_for_a_later_entry_is_shared() {
        let found = lint_entries(&[
            "Lib = {}\nfunction greet()\n\treturn 1\nend\n",
            "Lib.x = greet()\nprint(Lib.x)\n",
        ]);
        assert_eq!(codes(&found[0]), Vec::<&str>::new(), "{found:?}");
        assert_eq!(codes(&found[1]), Vec::<&str>::new(), "{found:?}");
    }

    #[test]
    fn a_function_body_may_name_a_global_a_later_entry_sets() {
        let found = lint_entries(&[
            "horizon.on(\"server_tick\", function()\n\tLater.tick()\nend)\n",
            "Later = {}\nfunction Later.tick() end\n",
        ]);
        assert_eq!(codes(&found[0]), Vec::<&str>::new(), "{found:?}");
        assert_eq!(codes(&found[1]), Vec::<&str>::new(), "{found:?}");
    }

    #[test]
    fn a_global_read_before_the_entry_that_sets_it_is_still_an_error() {
        let found = lint_entries(&["print(Later)\n", "Later = 1\n"]);
        assert!(
            found[0]
                .iter()
                .any(|f| f.level == Level::Error && f.text.contains("undefined_variable")),
            "{found:?}"
        );
    }

    #[test]
    fn a_local_assignment_is_not_shared_with_later_entries() {
        let found = lint_entries(&[
            "local Cache\nCache = {}\n",
            "horizon.on(\"server_tick\", function()\n\tCache.tick()\nend)\n",
        ]);
        assert!(
            found[1]
                .iter()
                .any(|f| f.level == Level::Error && f.text.contains("undefined_variable")),
            "{found:?}"
        );
    }

    #[test]
    fn a_shared_name_does_not_replace_the_mod_api_global() {
        // An earlier entry that assigns `horizon` must not wipe the typed API table, or a
        // misspelt member would stop being `incorrect_standard_library_use`.
        let found = lint_entries(&[
            "horizon = 1\n",
            "horizon.on_ticks(\"server_tick\", function() end)\n",
        ]);
        assert!(
            found[1]
                .iter()
                .any(|f| f.level == Level::Error && f.text.contains("on_ticks")),
            "{found:?}"
        );
    }

    #[test]
    fn an_undefined_plain_global_is_an_error() {
        let found = lint_text("foo()\n");
        assert!(
            found
                .iter()
                .any(|f| f.level == Level::Error && f.text.contains("undefined_variable")),
            "{found:?}"
        );
    }

    #[test]
    fn an_unused_local_is_a_warning_at_its_line() {
        let found = lint_text("local ok = 1\nlocal unused = 2\nprint(ok)\n");
        let unused: Vec<&Finding> = found
            .iter()
            .filter(|f| f.text.ends_with("(unused_variable)"))
            .collect();
        assert_eq!(unused.len(), 1, "{found:?}");
        assert_eq!(unused[0].level, Level::Warning);
        assert_eq!((unused[0].line, unused[0].column), (2, 7));
    }

    #[test]
    fn a_syntax_error_names_its_line() {
        let errors = parse("main.luau", "local x = 1\nlocal = 2\n").unwrap_err();
        assert!(!errors.is_empty());
        assert!(
            errors
                .iter()
                .all(|f| f.level == Level::Error && f.line == 2)
        );
    }
}
