// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! PowerShell's item cmdlets: `Remove-Item`, `New-Item`, `Copy-Item` and `Move-Item`, by the
//! parameters that name their paths.

use super::copy_tools::leaves;
use crate::detect::{hidden_matches, or_here, Checker, Pattern};
use crate::powershell::{
    Param, Params, CLEAR_CONTENT, FOREACH_OBJECT, NEW_ITEM, OUT_FILE, SET_CONTENT, TEE_OBJECT,
};
use crate::unit::{Arg, Unit};
use shell_cassandra_core::spelling::glob;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

/// Whether an argument is a splat (`@p`, `@args`): a hashtable of parameters
/// only known when it runs, which may bind any parameter, a path among them.
/// `@(...)`, `@{...}`, `@'...'` and `@"..."` are arrays, hashtables and
/// strings, not splats.
pub(super) fn is_splat(arg: &Arg) -> bool {
    matches!(arg, Arg::Unknown(text)
        if text.strip_prefix('@')
            .is_some_and(|name| name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')))
}

/// Whether any argument is a splat.
pub(crate) fn splatted(args: &[Arg]) -> bool {
    args.iter().any(is_splat)
}

/// The parameters of a cmdlet that writes into items or makes them, by its
/// key, which [`Params::cmdlet`] reads its arguments by: a prefix is looked
/// up among the cmdlet's own names (`Set-Content -Fil` is `-Filter`, as it
/// has no `-FilePath`).
pub(super) fn content_params(key: &str) -> &'static [Param] {
    match key {
        "clear-content" => &CLEAR_CONTENT,
        "out-file" => &OUT_FILE,
        "tee-object" => &TEE_OBJECT,
        "new-item" => &NEW_ITEM,
        _ => &SET_CONTENT,
    }
}

/// Each value of the parameters `names` (see [`Params::values`]), with the
/// rest of the comma list it starts (`-Path a,b`).
pub(crate) fn named_lists<'a>(unit: &'a Unit, params: &Params<'a>, names: &[&str]) -> Vec<&'a Arg> {
    params
        .values(names)
        .into_iter()
        .flat_map(|value| unit.list(value).unwrap_or_else(|| vec![value]))
        .collect()
}

/// The arguments no parameter takes, each with the rest of its list: the
/// items of a list a parameter's value starts are that parameter's. Every
/// positional when the unit does not know its lists.
pub(crate) fn free<'a>(unit: &'a Unit, params: &Params<'a>) -> Vec<&'a Arg> {
    positionals(unit, params).into_iter().flatten().collect()
}

/// The arguments no parameter takes, by position: each a list, with the rest
/// of it (see [`free`]), or each alone when the unit does not know its
/// lists.
pub(crate) fn positionals<'a>(unit: &'a Unit, params: &Params<'a>) -> Vec<Vec<&'a Arg>> {
    params
        .positional
        .iter()
        .copied()
        .filter_map(|arg| match unit.continues(arg) {
            // On a list another argument starts, with that one.
            Some(true) => None,
            Some(false) => Some(unit.list(arg).unwrap_or_else(|| vec![arg])),
            None => Some(vec![arg]),
        })
        .collect()
}

/// The items a cmdlet that takes a list of paths by its parameters `names`
/// or by its first position works on: each value given by name, with the
/// rest of its list (`Set-Content -Path src\a,~\.bashrc -Value x`), or
/// with none, the first positional and the rest of its list (`Set-Content
/// x,~\.bashrc x`). Every positional when the guard cannot tell which is
/// the path: the unit does not know its lists, or a name that is none of
/// the cmdlet's may have taken a value. A splat (`@p`) may bind the path,
/// so it is a path only known when it runs.
pub(crate) fn item_paths<'a>(unit: &'a Unit, params: &Params<'a>, names: &[&str]) -> Vec<&'a Arg> {
    let mut items = named_lists(unit, params, names);
    let mut positionals = positionals(unit, params).into_iter();
    if items.is_empty() {
        items.extend(positionals.next().unwrap_or_default());
    }
    if params.unbound || unit.joined.len() != unit.args.len() {
        items.extend(positionals.flatten());
    }
    items.extend(unit.args.iter().filter(|arg| is_splat(arg)));
    dedup(items)
}

/// The paths a `Remove-Item` given `targets` deletes, its own `-Include`
/// and `-Filter` read: a wildcard at the end of a path (`*`, `src\*`)
/// takes only what a pattern picks, so `Remove-Item * -Include *.tmp
/// -Recurse` deletes `*.tmp`, not the whole workspace. Each pattern is read
/// in the folder as a hidden listing's is (see [`hidden_matches`]), so one
/// that can match `.git`, or a name it holds when the delete recurses, still
/// takes it. A path whose last part holds no wildcard, or that ends in a
/// drive or provider (`C:*`, `FileSystem::*`), is judged as written.
pub(super) fn narrowed<'a>(
    unit: &Unit,
    params: &Params<'_>,
    targets: Vec<&'a Arg>,
) -> Vec<Cow<'a, Arg>> {
    let pattern = |filter: bool| {
        move |arg: &Arg| Pattern {
            arg: arg.clone(),
            filter,
        }
    };
    let mut patterns: Vec<Pattern> = params
        .values(&["filter"])
        .into_iter()
        .map(pattern(true))
        .collect();
    patterns.extend(
        params
            .values(&["include"])
            .into_iter()
            .flat_map(|value| unit.list(value).unwrap_or_else(|| vec![value]))
            .map(pattern(false)),
    );
    if patterns.is_empty() {
        return targets.into_iter().map(Cow::Borrowed).collect();
    }
    let recurses = params
        .named
        .iter()
        .any(|(name, _)| "recurse".starts_with(name.as_str()));
    // The wildcard paths are matched with the patterns together, each once,
    // so a long list of both is bounded as a listing's is.
    let mut seen = HashSet::new();
    let (wild, mut kept): (Vec<Arg>, Vec<Arg>) = targets
        .into_iter()
        .filter(|target| match target {
            Arg::Known(text) => seen.insert(text.as_str()),
            _ => true,
        })
        .cloned()
        .partition(|target| match target {
            Arg::Known(text) => text
                .rfind(['/', '\\', ':'])
                .map_or(Some(0), |at| {
                    (text.as_bytes().get(at) != Some(&b':')).then_some(at + 1)
                })
                .is_some_and(|last| glob::has_wildcard(&text[last..])),
            _ => false,
        });
    kept.extend(hidden_matches(&wild, &patterns, recurses));
    kept.into_iter().map(Cow::Owned).collect()
}

/// `items` without one given twice (the same argument, not the same text).
pub(super) fn dedup(items: Vec<&Arg>) -> Vec<&Arg> {
    let mut seen: HashSet<*const Arg> = HashSet::with_capacity(items.len());
    items
        .into_iter()
        .filter(|item| seen.insert(std::ptr::from_ref(*item)))
        .collect()
}

/// The path of the item `New-Item -Path PATH -Name NAME` makes: `PATH\NAME`,
/// only known when either is.
/// The most text the items `New-Item` makes, each path with its name, are
/// read for: the length of a line.
pub(super) const MAX_ITEM_TEXT: usize = 64 * 1024;

/// The one name a `[string]` parameter is given by `value`: the value, or
/// the items of the list it starts joined by a space, as PowerShell makes a
/// list into text (`-Name a,b` is `a b`); only known when it runs when an
/// item is.
pub(super) fn one_name(unit: &Unit, value: &Arg) -> Arg {
    match unit.list(value) {
        Some(items) if items.len() > 1 => {
            let known: Option<Vec<&str>> = items.iter().map(|item| item.known()).collect();
            let text = items
                .iter()
                .map(|item| item.text())
                .collect::<Vec<_>>()
                .join(" ");
            if known.is_some() {
                Arg::Known(text)
            } else {
                Arg::Unknown(text)
            }
        }
        _ => value.clone(),
    }
}

pub(super) fn item_path(path: &Arg, name: &Arg) -> Arg {
    match (path, name) {
        (Arg::Known(path), Arg::Known(name)) => {
            Arg::Known(format!("{}/{name}", path.trim_end_matches(['/', '\\'])))
        }
        (Arg::Known(path), Arg::Null) => Arg::Known(path.clone()),
        (path, name) => Arg::Unknown(format!("{}/{}", path.text(), name.text())),
    }
}

/// Whether a PowerShell cmdlet given no path works on its pipeline input.
pub(super) fn from_pipe(unit: &Unit) -> bool {
    unit.stage.is_some_and(|stage| stage.index > 0)
}

/// The operands of a `Copy-Item` or `Move-Item`, the paths its parameters
/// name, and the readings of its positions.
#[derive(Clone, Copy)]
struct Readings<'a> {
    operands: &'a [&'a Arg],
    paths: &'a [&'a Arg],
    positions: &'a [Vec<&'a Arg>],
}

impl Checker<'_> {
    /// `Copy-Item` and `Move-Item`. `-Path` is position 0 and `-Destination`
    /// position 1. A comma list of sources is flattened into the arguments,
    /// so an operand after the first destination may be one more source:
    /// each is read as the destination in turn, with the rest as sources,
    /// and a risky reading wins.
    ///
    /// The work is linear in the operands, not in the readings: readings
    /// whose destinations are spelt the same have the same sources, so each
    /// is read once; the names of the sources are taken once each; and the
    /// files moved are every operand. What is left is each destination with
    /// each name: a line that gives more than [`MAX_ITEM_PAIRS`] of those is
    /// unreadable.
    pub(super) fn copy_item(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let params = Params::read(args);
        // A list is one argument, the items of one position (`Copy-Item
        // a.dll,b.dll` copies both, to no destination).
        let paths = named_lists(unit, &params, &["path", "literalpath"]);
        let positions = positionals(unit, &params);
        let recursive = key == "copy-item"
            && params
                .named
                .iter()
                .any(|(name, _)| "recurse".starts_with(name.as_str()));
        let mut operands = paths.clone();
        operands.extend(positions.iter().flatten().copied());
        let here = Arg::Known(".".to_string());
        // With no destination, by name or by position, the item goes to the
        // folder the line is in (`Copy-Item C:\x\a.txt`); a splat may hold
        // one.
        let taken = usize::from(paths.is_empty());
        let alone = positions.len() <= taken
            && !splatted(args)
            && (!operands.is_empty() || from_pipe(unit));
        let destination = params
            .values(&["destination"])
            .first()
            .copied()
            .or_else(|| alone.then_some(&here));
        // A splat (`@p`) with no `-Destination` named may bind it: it is
        // judged as a place too, beside a destination that is known
        // (`Copy-Item @p src\a`, where `@p` may be the `-Destination` and
        // `src\a` the `-Path`).
        if destination.is_none() && splatted(args) {
            for splat in params
                .positional
                .iter()
                .copied()
                .filter(|arg| is_splat(arg))
            {
                self.write(shell, unit.dir.as_deref(), splat);
            }
        }
        if let Some(destination) = destination {
            // What the pipeline hands it is a source too.
            if operands.is_empty() && from_pipe(unit) {
                operands.push(&Arg::Input);
            }
            if key == "move-item" {
                let moved: Vec<&Arg> = operands
                    .iter()
                    .copied()
                    .filter(|source| **source != Arg::Input)
                    .collect();
                self.moved_items(unit, &params, &moved);
            }
            let leaves = leaves(unit, &operands);
            // A `$null` destination is no destination: the item goes to the
            // folder the line is in.
            let destination = or_here(destination);
            self.copy_to(shell, unit.dir.as_deref(), &leaves, &destination, recursive);
            return;
        }
        let readings = Readings {
            operands: &operands,
            paths: &paths,
            positions: &positions,
        };
        self.copy_item_unsure(unit, key, &params, &readings, recursive);
    }

    /// A copy with no destination to tell apart from its sources: each operand
    /// may be the destination, or a source, of some reading.
    fn copy_item_unsure(
        &mut self,
        unit: &Unit,
        key: &str,
        params: &Params<'_>,
        readings: &Readings<'_>,
        recursive: bool,
    ) {
        let Readings {
            operands,
            paths,
            positions,
        } = *readings;
        let shell = unit.shell;
        // The operands that are sources whatever the reading: the paths
        // named, or the first position.
        let first = if paths.is_empty() {
            positions.first().map_or(1, Vec::len)
        } else {
            paths.len()
        };
        if key == "move-item" {
            // Each operand is a source of some reading when there are two
            // readings or more, and with one, all but its destination are.
            let moved: Vec<&Arg> = match operands.len().saturating_sub(first) {
                0 => Vec::new(),
                1 => operands[..operands.len() - 1].to_vec(),
                _ => operands.to_vec(),
            };
            let moved: Vec<&Arg> = moved
                .into_iter()
                .filter(|source| **source != Arg::Input)
                .collect();
            self.moved_items(unit, params, &moved);
        }
        // The names each operand lands at, and how many operands give each.
        let own: Vec<Vec<String>> = operands
            .iter()
            .map(|operand| leaves(unit, &[operand]))
            .collect();
        let mut given: HashMap<&str, usize> = HashMap::new();
        let mut order: Vec<&str> = Vec::new();
        for leaf in own.iter().flatten() {
            let count = given.entry(leaf.as_str()).or_insert(0);
            if *count == 0 {
                order.push(leaf.as_str());
            }
            *count += 1;
        }
        let total: usize = own.iter().map(Vec::len).sum();
        let mut read: HashSet<&Arg> = HashSet::new();
        let destinations = (first..operands.len()).filter(|at| read.insert(operands[*at]));
        let destinations: Vec<usize> = destinations.collect();
        if destinations.len().saturating_mul(order.len()) > MAX_ITEM_PAIRS {
            self.flags.opaque = true;
            return;
        }
        for at in destinations {
            // The sources are every operand but this one: its own names
            // count only where another operand gives them too.
            let mine = &own[at];
            let leaves: Vec<&str> = order
                .iter()
                .copied()
                .filter(|leaf| {
                    let theirs = mine.iter().filter(|own| own.as_str() == *leaf).count();
                    given.get(leaf).copied().unwrap_or(0) > theirs
                })
                .collect();
            let several = total - mine.len() > 1;
            let destination = or_here(operands[at]);
            self.copy_into(
                shell,
                unit.dir.as_deref(),
                (&leaves, several),
                &destination,
                recursive,
            );
        }
    }

    /// A method of a file that `ForEach-Object` calls on each item it is
    /// handed, by name (`% CopyTo C:\x`, `-MemberName Open`): `CopyTo` and
    /// `MoveTo` write to the file their first argument names, and `Open` and
    /// `OpenWrite` may write each item, which is judged where it lands, as a
    /// write cmdlet given no path is. `Delete` and `MoveTo` are judged where
    /// the member is read.
    pub(super) fn file_method(&mut self, unit: &Unit) {
        let params = Params::cmdlet(&unit.args, &FOREACH_OBJECT);
        let mut words = params.positional.iter().copied();
        let named = params.values(&["membername"]);
        let Some(method) = named.first().copied().or_else(|| words.next()) else {
            return;
        };
        let Some(method) = method.known() else {
            return;
        };
        let mut arguments = params.values(&["argumentlist"]);
        arguments.extend(words);
        match method.to_ascii_lowercase().as_str() {
            "copyto" | "moveto" => {
                if let Some(file) = arguments.first() {
                    self.write(unit.shell, unit.dir.as_deref(), file);
                }
            }
            "open" | "openwrite" => {
                for item in self.listed_paths(unit, Vec::new()) {
                    self.write(unit.shell, unit.dir.as_deref(), &item);
                }
            }
            _ => {}
        }
    }

    /// What `Move-Item` moves away: `moved`, or with none, what the stage
    /// before lists.
    fn moved_items(&mut self, unit: &Unit, params: &Params<'_>, moved: &[&Arg]) {
        let piped = if moved.is_empty() {
            self.items(unit, params)
        } else {
            Vec::new()
        };
        let mut moved = moved.to_vec();
        moved.extend(piped.iter());
        self.move_from(unit, &moved);
    }
}

/// The most pairs of a destination and a name that a `Copy-Item` or
/// `Move-Item` is read for (see [`Checker::copy_item`]): 64 different paths,
/// each the destination of the 63 others. A real comma list of sources gives
/// a few; a line that names thousands of different ones is noise, and
/// reading each with each would take seconds. A copy that does not know
/// which of its operands is the destination (`aws s3 cp --zz a --zz b x y`,
/// where each may have taken the next word) is read for the same pairs of
/// the different words that may be one and the names of its files.
pub(crate) const MAX_ITEM_PAIRS: usize = 64 * 64;
