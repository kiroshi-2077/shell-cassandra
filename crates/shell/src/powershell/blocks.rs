// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Script blocks a cmdlet runs: one written out where it stands is read by
//! the walk; one that comes from anywhere else (`$b`, `(Get-Block)`,
//! `[scriptblock]::Create($code)`) is code the guard does not read.

use std::iter::Peekable;

use tree_sitter::Node;

use crate::powershell::kinds;
use crate::unit::{self, Arg, Split};
use crate::{Problem, Shell};

mod hooks;
mod tables;

pub(super) use self::hooks::{
    any_argument, assigned_member, assigned_target, called, first_argument, first_string, hook,
    hook_call, hook_link, plain_text, sets_hook,
};
use self::tables::{Cmdlet, Positional, Properties, CMDLETS, PLAIN_MEMBERS, PROPERTIES};
pub(super) use self::tables::{HOOKS, SHARED_VALUES, WRAPPERS};

/// What the grammar says of an argument, beside its value: the walk flattens
/// a comma list into one argument each, and a block or a splat is told by
/// its node, not by its text.
#[derive(Clone, Copy, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate fact the grammar tells of the argument; none combine into a state"
)]
pub(super) struct Shape {
    /// A script block written out.
    pub block: bool,
    /// A splat (`@p`): any parameters at all.
    pub splat: bool,
    /// Not the first of a comma list (`-ArgumentList $x, $y`: `$y`), so it
    /// belongs to what the list belongs to.
    pub joined: bool,
    /// Holds a `Get-Process` listing, which the rules for stopping processes
    /// judge (`Stop-Process -Id (Get-Process node).Id`).
    pub listing: bool,
    /// Cannot be a script block only known when it runs: text, a number, a
    /// word, a block written out, a table of them, or a variable the line
    /// sets to one (see [`super::variables::Variables::inert`]).
    pub plain: bool,
}

/// An argument and its shape.
struct Item<'a> {
    arg: &'a Arg,
    shape: Shape,
}

/// Whether an expression (an assigned value, a method's argument) is a script
/// block written out, however many nodes the grammar wraps it in.
pub(super) fn written(node: Node<'_>) -> bool {
    super::is_script_block(unwrap(node))
}

/// What an expression holds inside the nodes the grammar wraps it in, each
/// with one child.
pub(super) fn unwrap(node: Node<'_>) -> Node<'_> {
    let mut node = node;
    while WRAPPERS.contains(&node.kind()) && node.named_child_count() == 1 {
        match node.named_child(0) {
            Some(only) => node = only,
            None => break,
        }
    }
    node
}

/// The name of a parameter (`-Action`, `-Action:`), in lower case.
fn parameter(arg: &Arg) -> Option<String> {
    let name = arg.known()?.strip_prefix('-')?;
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        .then(|| name.trim_end_matches(':').to_ascii_lowercase())
}

/// Whether `name` is a parameter in `fulls`, as PowerShell takes a prefix.
fn names(name: &str, fulls: &[&str]) -> bool {
    fulls.iter().any(|full| full.starts_with(name))
}

/// A cmdlet's block that is not written out is code the guard does not read,
/// and so is what a splat may hold. True when it is a `ForEach-Object` that
/// calls a method which stops a process on each item (`% Kill`), which the
/// caller judges as the `Stop-Process` it stands for.
pub(super) fn check(
    split: &mut Split,
    key: &str,
    args: &[Arg],
    shapes: &[Shape],
    depth: usize,
) -> bool {
    if let Some(table) = PROPERTIES.iter().find(|table| table.names.contains(&key)) {
        properties(split, table, args, shapes);
        return false;
    }
    if matches!(key, "update-typedata" | "update-formatdata") {
        type_files(split, args, shapes);
    }
    if matches!(key, "add-member" | "update-typedata") {
        script_members(split, key, args, shapes);
        return false;
    }
    let Some(cmdlet) = CMDLETS.iter().find(|cmdlet| cmdlet.name == key) else {
        return false;
    };
    let mut stops = false;
    let items: Vec<Item<'_>> = args
        .iter()
        .zip(shapes)
        .map(|(arg, shape)| Item { arg, shape: *shape })
        .collect();
    let mut given = Given::read(key, cmdlet, &items);
    given.written_out |= given.positional.iter().any(|item| item.shape.block);
    // `ForEach-Object` calls a member when it is given `-MemberName` or a
    // word first (a string never converts to a block): what comes after is
    // the member's arguments, not blocks.
    let first_word = given
        .positional
        .first()
        .filter(|item| !item.shape.block && item.arg.known().is_some())
        .copied();
    let member_call =
        key == "foreach-object" && (!given.members.is_empty() || first_word.is_some());
    given.unread |= given.positional_unread(cmdlet, &items, member_call);
    if member_call {
        given.take_member_call(first_word);
        stops = member_names(split, &given.members, &given.arguments, depth);
    }
    // A splat holds parameters the line does not write out: a block, or one
    // more than the one written. The cmdlets that run one block only are
    // safe beside a block written out.
    let splat = items.iter().any(|item| item.shape.splat);
    if splat && !(cmdlet.lone && given.written_out) {
        given.unread = true;
    }
    given.report(split, cmdlet, splat);
    stops
}

/// What the arguments of a cmdlet that runs script blocks give it.
#[derive(Default)]
struct Given<'i, 'a> {
    /// Something that may be a block only known when it runs.
    unread: bool,
    /// A script file only known when it runs (`-FilePath $f`).
    file_unread: bool,
    /// A block written out is among the arguments.
    written_out: bool,
    /// How many parameters that take a block were named.
    named_blocks: usize,
    /// The names of the parameters that hold a place by name.
    bound: Vec<String>,
    positional: Vec<&'i Item<'a>>,
    /// What `ForEach-Object` is given as a member name by `-MemberName`.
    members: Vec<&'a Arg>,
    /// The arguments it is given for the member by `-ArgumentList`.
    arguments: Vec<&'i Item<'a>>,
}

impl<'i, 'a> Given<'i, 'a> {
    /// Sort the arguments of `cmdlet`, named by `key`, into what they bind.
    fn read(key: &str, cmdlet: &Cmdlet, items: &'i [Item<'a>]) -> Self {
        let mut given = Self::default();
        let mut iter = items.iter().peekable();
        while let Some(item) = iter.next() {
            if item.shape.splat {
                continue;
            }
            let Some(name) = parameter(item.arg) else {
                given.positional.push(item);
                continue;
            };
            let colon = item.arg.known().is_some_and(|text| text.ends_with(':'));
            if names(&name, cmdlet.blocks) {
                given.block_parameter(name, &mut iter);
            } else if colon
                || ((names(&name, cmdlet.values) || names(&name, &SHARED_VALUES))
                    && iter
                        .peek()
                        .is_some_and(|next| parameter(next.arg).is_none()))
            {
                given.value_parameter(key, name, &mut iter);
            }
        }
        given
    }

    /// A parameter that takes a block, and its value.
    fn block_parameter(
        &mut self,
        name: String,
        iter: &mut Peekable<std::slice::Iter<'i, Item<'a>>>,
    ) {
        self.named_blocks += 1;
        self.bound.push(name);
        if let Some(value) = iter.next() {
            self.unread |= !value.shape.block;
            self.written_out |= value.shape.block;
            // A list of blocks (`-Process { 1 }, { 2 }`) is all blocks.
            while let Some(more) = iter.next_if(|next| next.shape.joined) {
                self.unread |= !more.shape.block;
            }
        }
    }

    /// A parameter that takes a value that is not a block, and its value.
    ///
    /// A parameter written with a colon (`-Confirm:$false`) takes the
    /// argument after it, whatever its name.
    fn value_parameter(
        &mut self,
        key: &str,
        name: String,
        iter: &mut Peekable<std::slice::Iter<'i, Item<'a>>>,
    ) {
        let for_each = key == "foreach-object";
        let list = for_each && (names(&name, &["argumentlist"]) || names(&name, &["args"]));
        let member = for_each && names(&name, &["membername"]);
        let file = matches!(
            key,
            "invoke-command" | "start-job" | "start-threadjob" | "register-scheduledjob"
        ) && names(&name, &["filepath", "literalpath"]);
        // A parameter that holds a place by position (`-Name`) leaves
        // the next place to the arguments that follow.
        self.bound.push(name);
        if let Some(value) = iter.next() {
            if file && value.arg.known().is_none() {
                self.file_unread = true;
            }
            if member {
                self.members.push(value.arg);
            }
            if list {
                self.arguments.push(value);
            }
        }
        // A list belongs to the parameter: `-ArgumentList $x, $y`.
        while let Some(more) = iter.next_if(|next| next.shape.joined) {
            if list {
                self.arguments.push(more);
            }
        }
    }

    /// Whether the arguments by position may hold a block only known when it
    /// runs, as the cmdlet takes them.
    fn positional_unread(&self, cmdlet: &Cmdlet, items: &[Item<'_>], member_call: bool) -> bool {
        let loose = |item: &&Item<'_>| item.arg.known().is_none() && !item.shape.block;
        let positional = &self.positional;
        match cmdlet.positional {
            Some(Positional::Every) if member_call => false,
            Some(Positional::Every) => positional.iter().any(loose),
            Some(Positional::One) if !cmdlet.slots.is_empty() => {
                let free = cmdlet.slots.iter().enumerate().filter(|(_, slot)| {
                    !self
                        .bound
                        .iter()
                        .any(|name| slot.iter().any(|full| full.starts_with(name.as_str())))
                });
                positional.iter().zip(free).any(|(item, (index, slot))| {
                    // A place for a name (`Register-ScheduledJob`'s) holds no block.
                    if !slot.iter().any(|full| cmdlet.blocks.contains(full)) {
                        false
                    } else if index == 0 {
                        loose(item)
                    } else {
                        !item.shape.block
                    }
                })
            }
            Some(Positional::One) => {
                self.named_blocks == 0
                    && !positional.iter().any(|item| item.shape.block)
                    && positional.iter().any(loose)
            }
            Some(Positional::First) => {
                let property = items
                    .iter()
                    .filter_map(|item| parameter(item.arg))
                    .any(|name| names(&name, &["property"]));
                self.named_blocks == 0 && !property && positional.first().is_some_and(loose)
            }
            None => false,
        }
    }

    /// The member a `ForEach-Object` calls, and its arguments: the first
    /// word and the rest by position, or what `-MemberName` left.
    fn take_member_call(&mut self, first_word: Option<&'i Item<'a>>) {
        if self.members.is_empty() {
            if let Some(word) = first_word {
                self.members.push(word.arg);
                self.arguments.extend(self.positional.iter().skip(1));
            }
        } else {
            self.arguments.extend(self.positional.iter());
        }
    }

    /// Say what the arguments leave unknown.
    fn report(&self, split: &mut Split, cmdlet: &Cmdlet, splat: bool) {
        if self.unread {
            split.problem(Problem::Unknown);
        }
        // Given no block, no argument where one goes and nothing in its
        // place, the block can only come from `$PSDefaultParameterValues`,
        // set anywhere in the session.
        if let Some(instead) = cmdlet.instead {
            if self.named_blocks == 0
                && !splat
                && self.positional.is_empty()
                && !self.bound.iter().any(|name| names(name, instead))
            {
                split.problem(Problem::Unknown);
            }
        }
        if self.file_unread {
            split.problem(Problem::Unknown);
        }
    }
}

/// A property given to `Sort-Object`, `Select-Object` and the like, by name
/// or by position, is a name, or a block it runs on each item, written out or
/// in a calculated property (`@{e={ … }}`). One that may be a block only
/// known when it runs (`Sort-Object $b`, `@{e=$b}`, a splat) is unknown.
fn properties(split: &mut Split, table: &Properties, args: &[Arg], shapes: &[Shape]) {
    let mut unread = false;
    // Whether the arguments by position have reached past the first, and
    // its list.
    let mut past = false;
    let mut first = true;
    let mut iter = args.iter().zip(shapes).peekable();
    while let Some((arg, shape)) = iter.next() {
        if shape.splat {
            unread = true;
            continue;
        }
        let Some(name) = parameter(arg) else {
            past |= !first;
            first = false;
            let checked = table.positional && !past;
            unread |= checked && !shape.plain;
            for more in rest_of_list(&mut iter, arg) {
                unread |= checked && !more.plain;
            }
            continue;
        };
        let colon = arg.known().is_some_and(|text| text.ends_with(':'));
        let takes = names(&name, table.properties);
        if takes
            || colon
            || ((names(&name, table.values) || names(&name, &SHARED_VALUES))
                && iter
                    .peek()
                    .is_some_and(|(next, _)| parameter(next).is_none()))
        {
            if let Some((value, shape)) = iter.next() {
                unread |= takes && !shape.plain;
                for more in rest_of_list(&mut iter, value) {
                    unread |= takes && !more.plain;
                }
            }
        }
    }
    if unread {
        split.problem(Problem::Unknown);
    }
}

/// The rest of a list an argument starts: the arguments the walk joins to it
/// (`Name, Length`), and the one after a word the grammar reads with its
/// comma (`Name, @{e=$b}`, where `Name,` is one word).
fn rest_of_list<'a, I>(iter: &mut Peekable<I>, first: &'a Arg) -> Vec<&'a Shape>
where
    I: Iterator<Item = (&'a Arg, &'a Shape)>,
{
    let mut rest = Vec::new();
    let mut last = first;
    loop {
        let goes_on = last.known().is_some_and(|text| text.ends_with(','));
        let next = iter.next_if(|(_, next)| next.joined).or_else(|| {
            goes_on
                .then(|| iter.next_if(|(next, _)| parameter(next).is_none()))
                .flatten()
        });
        let Some((arg, shape)) = next else {
            return rest;
        };
        rest.push(shape);
        last = arg;
    }
}

/// `Add-Member` and `Update-TypeData` add a member to objects, and a script
/// member (`ScriptMethod`, `ScriptProperty`) runs its value as a block
/// whenever it is used: a value that is not a block written out, a member
/// type only known when it runs, a splat, and `Update-TypeData -TypeData`
/// (objects that may hold script members) are unknown.
fn script_members(split: &mut Split, key: &str, args: &[Arg], shapes: &[Shape]) {
    let mut members = Members::read(key == "add-member", args, shapes);
    members.by_position();
    if members.unread || (members.is_script() && members.values.iter().any(|value| !value.block)) {
        split.problem(Problem::Unknown);
    }
}

/// The parameters of `Add-Member` that take a value the guard does not read.
const ADD_MEMBER_OTHERS: [&str; 3] = ["name", "typename", "inputobject"];

/// The parameters of `Update-TypeData` that take a value the guard does not
/// read.
const UPDATE_TYPEDATA_OTHERS: [&str; 15] = [
    "typename",
    "membername",
    "typeconverter",
    "typeadapter",
    "defaultdisplayproperty",
    "defaultdisplaypropertyset",
    "defaultkeypropertyset",
    "serializationmethod",
    "serializationdepth",
    "targettypeforserialization",
    "inheritpropertyserializationset",
    "stringserializationsource",
    "propertyserializationset",
    "appendpath",
    "prependpath",
];

/// The type of a member an argument gives.
enum MemberType {
    /// Only known when the line runs.
    OnlyKnownWhenRun,
    /// A name, in lower case.
    Named(String),
}

impl MemberType {
    fn of(arg: &Arg) -> Self {
        arg.known().map_or(Self::OnlyKnownWhenRun, |text| {
            Self::Named(text.to_ascii_lowercase())
        })
    }
}

/// What the arguments of `Add-Member` or `Update-TypeData` give a member.
struct Members<'a> {
    /// Whether the cmdlet is `Add-Member`, not `Update-TypeData`.
    add: bool,
    /// The member type, when one was given.
    member_type: Option<MemberType>,
    note: bool,
    unread: bool,
    values: Vec<&'a Shape>,
    bound: Vec<&'static str>,
    positional: Vec<(&'a Arg, &'a Shape)>,
}

impl<'a> Members<'a> {
    /// Sort the arguments into what they name and what they leave to their
    /// position.
    fn read(add: bool, args: &'a [Arg], shapes: &'a [Shape]) -> Self {
        let mut members = Self {
            add,
            member_type: None,
            note: false,
            unread: false,
            values: Vec::new(),
            bound: Vec::new(),
            positional: Vec::new(),
        };
        let others: &[&str] = if add {
            &ADD_MEMBER_OTHERS
        } else {
            &UPDATE_TYPEDATA_OTHERS
        };
        let mut iter = args.iter().zip(shapes).peekable();
        while let Some((arg, shape)) = iter.next() {
            if shape.splat {
                members.unread = true;
                continue;
            }
            let Some(name) = parameter(arg) else {
                members.positional.push((arg, shape));
                continue;
            };
            if !members.named(&name, others, &mut iter) {
                continue;
            }
            while iter.next_if(|(_, next)| next.joined).is_some() {}
        }
        members
    }

    /// Take the parameter `name` and its value, and say whether it is one the
    /// cmdlet knows.
    fn named(
        &mut self,
        name: &str,
        others: &[&str],
        iter: &mut Peekable<impl Iterator<Item = (&'a Arg, &'a Shape)>>,
    ) -> bool {
        if names(name, &["membertype"]) || name == "type" {
            self.bound.push("membertype");
            if let Some((value, _)) = iter.next() {
                self.member_type = Some(MemberType::of(value));
            }
        } else if names(name, &["value", "secondvalue"]) {
            self.bound.push(if names(name, &["value"]) {
                "value"
            } else {
                "secondvalue"
            });
            if let Some((_, value)) = iter.next() {
                self.values.push(value);
            }
        } else if self.add
            && names(
                name,
                &[
                    "notepropertyname",
                    "notepropertyvalue",
                    "notepropertymembers",
                ],
            )
        {
            self.note = true;
            iter.next();
        } else if !self.add && names(name, &["typedata"]) {
            self.unread = true;
            iter.next();
        } else if names(name, others) || names(name, &SHARED_VALUES) {
            if names(name, &["name"]) {
                self.bound.push("name");
            }
            if iter
                .peek()
                .is_some_and(|(next, _)| parameter(next).is_none())
            {
                iter.next();
            }
        } else {
            return false;
        }
        true
    }

    /// `Add-Member` takes its type, name, value and second value by
    /// position, in that order, past the ones given by name.
    fn by_position(&mut self) {
        if !self.add || self.note {
            return;
        }
        let slots = ["membertype", "name", "value", "secondvalue"]
            .into_iter()
            .filter(|slot| !self.bound.contains(slot));
        for ((arg, shape), slot) in self.positional.iter().zip(slots) {
            match slot {
                "membertype" => {
                    self.member_type = Some(MemberType::of(arg));
                }
                "value" | "secondvalue" => self.values.push(shape),
                _ => {}
            }
        }
    }

    /// Whether the member type is one that runs its value as a script.
    fn is_script(&self) -> bool {
        match &self.member_type {
            None => false,
            Some(MemberType::OnlyKnownWhenRun) => true,
            Some(MemberType::Named(kind)) => !PLAIN_MEMBERS.contains(&kind.as_str()),
        }
    }
}

/// The parameters of `Update-TypeData` and `Update-FormatData` that take no
/// value: a word after one is given by position.
const TYPE_FILE_SWITCHES: [&str; 9] = [
    "force", "whatif", "wi", "confirm", "cf", "verbose", "vb", "debug", "db",
];

/// `Update-TypeData` and `Update-FormatData` load a type or format file
/// (`-AppendPath`, its aliases `-Path` and `-PSPath`, `-PrependPath`, or
/// first by position, a default parameter value among them): its script
/// members and blocks run later, whenever an object of the type is used or
/// formatted, and the guard does not read the file. A file given by any of
/// them, and a splat, which may give one, are unknown. Without a file they
/// load again the files the session already has, or add the members the
/// line writes out (see [`script_members`]).
fn type_files(split: &mut Split, args: &[Arg], shapes: &[Shape]) {
    let mut file = false;
    let mut iter = args.iter().zip(shapes).peekable();
    while let Some((arg, shape)) = iter.next() {
        let Some(name) = parameter(arg).filter(|_| !shape.splat) else {
            file = true;
            continue;
        };
        // `-Path` and `-PSPath` are aliases of `-AppendPath`, matched
        // whole.
        if names(&name, &["appendpath", "prependpath"])
            || matches!(name.as_str(), "path" | "pspath")
        {
            file = true;
        } else if !names(&name, &TYPE_FILE_SWITCHES)
            && iter
                .peek()
                .is_some_and(|(next, _)| parameter(next).is_none())
        {
            iter.next();
        }
        while iter.next_if(|(_, next)| next.joined).is_some() {}
    }
    if file {
        split.problem(Problem::Unknown);
    }
}

/// A member name `ForEach-Object` is given (`% Invoke`, `-MemberName Delete`)
/// is a property or a method it calls on each item, with `arguments`: a
/// method that runs code or deletes is as risky as `.Invoke()` and
/// `.Delete()` written out, and so are the ones that build code from text
/// and the hooks set by name. True when one of them stops a process
/// ([`stops_process`]), which is left to the caller to judge by the items.
fn member_names(
    split: &mut Split,
    members: &[&Arg],
    arguments: &[&Item<'_>],
    depth: usize,
) -> bool {
    let mut stops = false;
    for name in members.iter().map(|arg| arg.known()) {
        let Some(name) = name else {
            // A name only known when it runs may be any method.
            split.problem(Problem::Unknown);
            continue;
        };
        let name = bare(name);
        if stops_process(&name) {
            stops = true;
            continue;
        }
        if matches!(
            name.as_str(),
            "newscriptblock" | "invokescript" | "expandstring"
        ) {
            split.problem(Problem::Unknown);
            // The text, when written out, is read as the call path reads it.
            for argument in arguments {
                let text = match argument.arg {
                    Arg::Known(text) | Arg::Template { text, .. } => text,
                    Arg::Unknown(_) | Arg::Input | Arg::Null => continue,
                };
                unit::script(split, text, Shell::PowerShell, depth + 1);
            }
            continue;
        }
        // A hook is set by its `set_` method, or by its property given one
        // argument; the block must be written out.
        let (hook, sets) = match name.strip_prefix("set_") {
            Some(property) => (HOOKS.contains(&property), true),
            None => (HOOKS.contains(&name.as_str()), !arguments.is_empty()),
        };
        if hook {
            if sets && !arguments.first().is_some_and(|first| first.shape.block) {
                split.problem(Problem::Unknown);
            }
            continue;
        }
        if super::has_dotnet_effect(&name, "", false) {
            split.problem(Problem::Unknown);
        }
    }
    stops
}

/// Whether a method (lower case) stops the process it is called on:
/// `Kill`, `Terminate` (WMI's) and `CloseMainWindow`, which asks a process
/// to close. A call of one is judged as the `Stop-Process` of its object.
pub(super) fn stops_process(method: &str) -> bool {
    matches!(method, "kill" | "terminate" | "closemainwindow")
}

/// The parameters a default value may be given for (`'*:Encoding'`) that
/// never take a script block: the common ones, and the ones of everyday
/// cmdlets that take text, a number or a switch. Any other may be a
/// parameter of some command that runs a block.
const PLAIN_DEFAULTS: [&str; 24] = [
    "encoding",
    "force",
    "confirm",
    "whatif",
    "verbose",
    "debug",
    "erroraction",
    "warningaction",
    "informationaction",
    "progressaction",
    "noclobber",
    "append",
    "depth",
    "width",
    "autosize",
    "wrap",
    "recurse",
    "nonewline",
    "usebasicparsing",
    "timeoutsec",
    "skipcertificatecheck",
    "noprofile",
    "computername",
    "credential",
];

/// Whether a key of `$PSDefaultParameterValues`, written out
/// (`'*:Encoding'`, `'Out-File:Width'`), names a parameter of
/// [`PLAIN_DEFAULTS`] with no wildcard in it, for any command.
pub(super) fn plain_default(key: Node<'_>, source: &str) -> bool {
    let Some(text) = plain_text(unwrap(key), source) else {
        return false;
    };
    text.rsplit_once(':').is_some_and(|(_, parameter)| {
        !parameter.contains(['*', '?', '[', ']']) && PLAIN_DEFAULTS.contains(&parameter.trim())
    })
}

/// The item an assignment to an item sets (`$x['key'] = …`): its index.
pub(super) fn assigned_key(left: Node<'_>) -> Option<Node<'_>> {
    let mut left = left;
    if left.kind() == kinds::LEFT_ASSIGNMENT_EXPRESSION {
        left = left.named_child(0)?;
    }
    let left = unwrap(left);
    if left.kind() != kinds::ELEMENT_ACCESS {
        return None;
    }
    left.named_child(1)
}

/// A member name without the quotes it was written in, in lower case.
pub(super) fn bare(name: &str) -> String {
    name.trim_matches(['\'', '"']).to_ascii_lowercase()
}
