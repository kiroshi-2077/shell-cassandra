// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What a listing hands on: `Get-ChildItem`, `Get-Item` and the other PowerShell
//! stages that list files, and the hidden files and patterns they match.

use std::collections::HashMap;

use super::Checker;
use crate::launch::find_targets;
use crate::powershell::Params;
use crate::unit::{operands, plain, Arg, Between, Split, Unit};
use crate::{path, Shell};
use shell_cassandra_core::spelling::glob;
use shell_cassandra_core::Flavour;

/// The parameters of a listing stage: `Get-ChildItem` has switch aliases that
/// a prefix of a value parameter would take the folder for.
fn read_listing(unit: &Unit) -> Params<'_> {
    match unit.key().as_deref() {
        Some("get-childitem") => Params::read_listing(&unit.args),
        Some("get-item") => Params::read_item_listing(&unit.args),
        _ => Params::read(&unit.args),
    }
}

/// Whether a PowerShell listing is `-Force` or `-Hidden` (`-ah`), or has an
/// `-Attributes` value that may name hidden files (any it cannot read does),
/// which hands on the hidden files and folders (`.git`) as well.
pub(super) fn lists_hidden(unit: &Unit) -> bool {
    if unit.shell != Shell::PowerShell
        || !matches!(unit.key().as_deref(), Some("get-childitem" | "get-item"))
    {
        return false;
    }
    let params = read_listing(unit);
    // The rest of a list (`-Attributes Directory,Hidden`) is a positional.
    let list_holds = |arg: &Arg| arg.known().is_none_or(holds_hidden);
    params.named.iter().any(|(name, value)| {
        (name.len() > 1 && "force".starts_with(name.as_str()))
            || "hidden".starts_with(name.as_str())
            || name == "ah"
            || ("attributes".starts_with(name.as_str())
                && (value.is_none_or(list_holds)
                    || params.positional.iter().any(|arg| list_holds(arg))))
    })
}

/// Whether an `-Attributes` value (`Hidden`, `h`, `!Directory+Hidden`,
/// `Directory,Hidden`) has a term that begins like `Hidden`, in any case.
fn holds_hidden(text: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|term| term.starts_with(['h', 'H']))
}

/// `name` inside the folder a listing of `text` hands on: the folder's last
/// part, a wildcard or not, is read as the folder itself.
fn inside(text: &str, name: &str) -> String {
    let last = text.rfind(['/', '\\']).map_or(0, |at| at + 1);
    let folder = if glob::has_wildcard(&text[last..]) {
        &text[..last]
    } else {
        text
    };
    let separator = if folder.is_empty() || folder.ends_with(['/', '\\']) {
        ""
    } else {
        "/"
    };
    format!("{folder}{separator}{name}")
}

/// A pattern a hidden listing is filtered by, and whether it is a `-Filter`
/// value, which Windows PowerShell hands to the file system's own matching.
pub(super) struct Pattern {
    pub(super) arg: Arg,
    pub(super) filter: bool,
}

/// The hidden files a `-Force` or `-Hidden` listing with a filter hands on:
/// each pattern as written, and `.git` itself when the pattern can match it
/// (`*`, `.g*`, `.git`). A `-Filter` is matched by the file system against
/// the 8.3 short name too, so one that can match `GIT~1` (`g*`, `*~1`,
/// `?????`) hands on `.git` as well; `-Include` is matched against the long
/// name only. When the listing recurses, the folders below are searched too,
/// so `.git` is handed on when a pattern can match one of the names it holds:
/// a top-level entry or a well-known file (`config` finds `.git\config`), a
/// well-known folder (`pack`, `heads`, `tags`, `remotes`, `origin`), or an
/// object by the shape of its name (`??` finds a loose object's folder, `1*` a
/// loose object or a pack). A pattern that is not known hands on every hidden
/// folder. What the pattern keeps that is not hidden is judged as
/// written, so `*.tmp` stays the files of the folder.
pub(super) fn hidden_matches(places: &[Arg], patterns: &[Pattern], recurses: bool) -> Vec<Arg> {
    let mut found = Vec::new();
    if patterns.is_empty() {
        return found;
    }
    // Every place is matched with every pattern, and each path is resolved:
    // a long list of both is not read, and is handed on as unknown.
    if places.len().saturating_mul(patterns.len()) > MAX_HIDDEN_MATCHES {
        return vec![Arg::Unknown("<hidden listing>".to_string())];
    }
    for place in places {
        let Arg::Known(folder) = place else {
            continue;
        };
        for pattern in patterns {
            match &pattern.arg {
                Arg::Known(text) => {
                    // The resolver reads a wildcard with a `~` (`*~1`) as
                    // possibly a short name, which `-Include` never matches.
                    let written = if pattern.filter {
                        text.clone()
                    } else {
                        long_names_only(text)
                    };
                    found.push(Arg::Known(inside(folder, &written)));
                    // A `-Filter` is the file system's own matching: cmd's
                    // wildcards, the short name and all. `-Include` is
                    // PowerShell's, against the long name.
                    let names_git = if pattern.filter {
                        glob::can_match_git_folder(text)
                    } else {
                        glob::matches(text, ".git", Flavour::Windows, true)
                    };
                    let reaches_below = recurses
                        && if pattern.filter {
                            glob::can_match_git_entry(text, Flavour::Windows)
                        } else {
                            glob::can_match_git_entry_powershell(text)
                        };
                    if names_git || reaches_below {
                        found.push(Arg::Known(inside(folder, ".git")));
                    }
                }
                other => {
                    found.push(other.clone());
                    if recurses {
                        found.push(Arg::Known(inside(folder, ".*")));
                    }
                }
            }
        }
    }
    found
}

/// An `-Include` pattern written so the resolver reads it against long names
/// only: each `~` of a wildcard is put in a class (`*~1` is `*[~]1`), so it is
/// no longer a pattern for an 8.3 short name (`GIT~1`), which `-Include` is
/// never matched against. It picks the same long names. A text with no
/// wildcard, or with a class of its own (a `~` there is a member, and is not
/// to be put in another class), is as written.
fn long_names_only(text: &str) -> String {
    if glob::has_wildcard(text) && !text.contains('[') {
        text.replace('~', "[~]")
    } else {
        text.to_string()
    }
}

/// The most places times patterns a hidden listing is matched for; more is not
/// read, as every pair is a path to resolve.
const MAX_HIDDEN_MATCHES: usize = 256;

/// The paths a listing stage hands on.
pub(super) fn listed(unit: &Unit) -> Option<Vec<Arg>> {
    if unit.key()?.as_str() == "find" && unit.shell == Shell::Posix {
        return Some(find_targets(&unit.args));
    }
    // What a hidden listing's filter may name, and whether it recurses.
    let mut patterns: Vec<Pattern> = Vec::new();
    let mut recurses = false;
    let (mut places, filtered): (Vec<Arg>, bool) = match unit.key()?.as_str() {
        "ls" if unit.shell != Shell::PowerShell => (
            operands(&unit.args, &[]).into_iter().cloned().collect(),
            false,
        ),
        "dir" if unit.shell == Shell::Cmd => {
            (plain(&unit.args).into_iter().cloned().collect(), false)
        }
        "get-childitem" | "get-item" => {
            let params = read_listing(unit);
            let mut places: Vec<Arg> = params
                .values(&["path", "literalpath"])
                .into_iter()
                .cloned()
                .collect();
            let has_path = !places.is_empty();
            places.extend(params.positional.iter().map(|arg| (*arg).clone()));
            let include = params.values(&["include"]);
            let pattern = |filter: bool| {
                move |arg: &Arg| Pattern {
                    arg: arg.clone(),
                    filter,
                }
            };
            patterns.extend(params.values(&["filter"]).into_iter().map(pattern(true)));
            patterns.extend(include.iter().copied().map(pattern(false)));
            let mut filtered = !patterns.is_empty();
            if lists_hidden(unit) {
                // `-Include a,b` and `-Attributes Directory,Hidden` leave
                // `b` among the positionals: it is not known to be a place,
                // so the folder listed is a place too, and what is left of
                // an `-Include` list is a pattern as well.
                let list = !include.is_empty()
                    || params
                        .named
                        .iter()
                        .any(|(name, _)| "attributes".starts_with(name.as_str()));
                if list && !has_path && !params.positional.is_empty() {
                    places.push(Arg::Known(".".to_string()));
                }
                if !include.is_empty() {
                    patterns.extend(params.positional.iter().copied().map(pattern(false)));
                }
            } else {
                // A listing that hands on no hidden file keeps its reading:
                // a filter or `-Exclude` narrows it to files inside the
                // folder, which `found_by` reads.
                patterns.clear();
                filtered |= !params.values(&["exclude"]).is_empty();
            }
            recurses = params.named.iter().any(|(name, _)| {
                "recurse".starts_with(name.as_str())
                    || "depth".starts_with(name.as_str())
                    || name == "s"
            });
            (places, filtered)
        }
        _ => return None,
    };
    if places.is_empty() {
        places.push(Arg::Known(".".to_string()));
    }
    let extra = hidden_matches(&places, &patterns, recurses);
    let whole = unit.key()?.as_str() != "get-item";
    let mut found = found_by(
        places,
        path::Found {
            filtered,
            recurses,
            whole,
        },
    );
    found.extend(extra);
    Some(found)
}

/// Whether the stage at `index` of `pipeline` is one PowerShell command that
/// hands on only some of the objects it is handed, unchanged:
/// `Where-Object`, `Sort-Object`, a `Select-Object` that only picks (see
/// [`Between::select`]) and `Get-Unique` (see [`Checker::source_stage`]).
pub(super) fn passes_on(
    split: &Split,
    stages: &HashMap<(usize, usize), Vec<usize>>,
    pipeline: usize,
    index: usize,
) -> bool {
    let Some([only]) = stages.get(&(pipeline, index)).map(Vec::as_slice) else {
        return false;
    };
    let Some(unit) = split.output.units.get(*only) else {
        return false;
    };
    if unit.shell != Shell::PowerShell {
        return false;
    }
    match unit.key().as_deref() {
        Some("where-object" | "sort-object" | "sort" | "get-unique" | "gu") => true,
        Some("select-object" | "select") => Between::select(&unit.args) == Between::Narrows,
        _ => false,
    }
}

/// What a listing of `places` finds, as paths the resolver reads.
fn found_by(places: Vec<Arg>, found: path::Found) -> Vec<Arg> {
    places
        .into_iter()
        .flat_map(|place| match place {
            Arg::Known(text) => path::listed(&text, found)
                .into_iter()
                .map(Arg::Known)
                .collect(),
            other => vec![other],
        })
        .collect()
}

impl Checker<'_> {
    /// The items a PowerShell item cmdlet works on: its `-Path` or
    /// `-LiteralPath`, else its first positional argument, else what the
    /// stage before it lists; `$_` in a `ForEach-Object` block is that too.
    /// A listing that takes in the whole workspace hands on what is inside
    /// it, so those are not the workspace itself.
    pub(super) fn items(&self, unit: &Unit, params: &Params<'_>) -> Vec<Arg> {
        let mut paths = params.values(&["path", "literalpath"]);
        if paths.is_empty() {
            paths.extend(params.positional.first().copied());
        }
        self.listed_paths(unit, paths)
    }

    /// The items a PowerShell item cmdlet that takes a list of paths acts on
    /// (`Clear-Item`, `Set-Item`): every `-Path` and
    /// `-LiteralPath` value and every positional, as `Remove-Item` reads
    /// them; with none, what the stage before it lists (or `$_` in a
    /// `ForEach-Object` block). A positional may be the
    /// rest of a list (`-Path a,b`, `a, b`) or an item that a parameter the
    /// guard reads as a switch (`-n`) or `--` pushed out of the first place,
    /// so each is judged; a value or a new name that is a place of its own
    /// (`Set-Item src\a HKLM:\x`) makes the cmdlet fail,
    /// so judging it costs only commands that do nothing.
    pub(super) fn list_items(&self, unit: &Unit, params: &Params<'_>) -> Vec<Arg> {
        let mut paths = params.values(&["path", "literalpath"]);
        paths.extend(params.positional.iter().copied());
        self.listed_paths(unit, paths)
    }

    pub(super) fn listed_paths(&self, unit: &Unit, paths: Vec<&Arg>) -> Vec<Arg> {
        if paths.is_empty() && unit.stage.is_some_and(|stage| stage.index > 0) {
            return self.listed_items(unit, &Arg::Input);
        }
        paths
            .into_iter()
            .flat_map(|arg| self.listed_items(unit, arg))
            .collect()
    }

    /// `arg`, or the places the stage before lists when it is the pipeline's input.
    fn listed_items(&self, unit: &Unit, arg: &Arg) -> Vec<Arg> {
        if *arg != Arg::Input {
            return vec![arg.clone()];
        }
        self.expand(unit, arg).0
    }
}
