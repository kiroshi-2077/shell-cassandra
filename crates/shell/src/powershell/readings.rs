// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! What one command does: the readings its program and arguments give, and
//! the elements, items and filters they are read from.

use tree_sitter::Node;

use super::blocks;
use super::dotnet::process_by_id;
use super::elements::ElementReader;
use super::params::Params;
use super::words::{attach_colon, only_child};
use super::{is_script_block, names_block, Walker, EVENTS};
use crate::launch;
use crate::powershell::kinds;
use crate::unit::{self, Arg, Listing, Stage, Unit, VariablesMark};
use crate::{Problem, Shell};

/// How a value uses `$_` (see [`Walker::item_use`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemUse {
    Absent,
    Own,
    Other,
}

impl Walker<'_> {
    /// The programs a command named `program` may run: the name itself
    /// first, then each command the line sets it to stand for, by a key of
    /// its own. A name the line sets to a command or a function body only
    /// known when it runs makes the command unknown.
    pub(super) fn readings(&mut self, program: &Arg) -> Vec<Arg> {
        let mut readings = vec![program.clone()];
        let Some(name) = program.known() else {
            return readings;
        };
        if self.split.powershell.aliases.is_empty() || self.split.powershell.aliases.exhausted() {
            return readings;
        }
        let resolved = self.split.powershell.aliases.resolve(name);
        if resolved.unknown {
            self.split.problem(Problem::Unknown);
        }
        if resolved.function {
            self.split.problem(Problem::Unknown);
        }
        for command in &resolved.commands {
            if let Some(first) = self.split.powershell.aliases.reading() {
                if first {
                    self.split.problem(Problem::Opaque);
                }
                break;
            }
            readings.push(Arg::Known(command.clone()));
        }
        readings
    }

    /// The unit `node` runs when its program is `program`; its key. `first`
    /// is false for each reading after the first, which reads again only what
    /// the program changes.
    pub(super) fn reading(
        &mut self,
        node: Node<'_>,
        stage: Option<Stage>,
        program: Arg,
        first: bool,
    ) -> Option<String> {
        let key = program
            .known()
            .map(|program| unit::key(program, Shell::PowerShell));
        let mut reader = ElementReader::new(key.as_deref(), first);
        self.read_elements(node, &mut reader);
        // `$PSDefaultParameterValues['Remove-Item:Path'] = '~'`: a parameter
        // the command does not name may come from a default value, a block
        // or a type file among them.
        if let Some(key) = key.as_deref() {
            self.give_defaults(key, &mut reader.args, &mut reader.shapes);
        }
        // Whether a `ForEach-Object` calls a method that stops a process on
        // each item (`% Kill`).
        let stops = key.as_deref().is_some_and(|key| {
            blocks::check(self.split, key, &reader.args, &reader.shapes, self.depth)
        });
        // Inside a `ForEach-Object` block, a command takes its place in the
        // pipeline the block is a stage of.
        let stage = stage.or(self.item);
        let mut unit = Unit::new(Shell::PowerShell, program, reader.args, stage);
        if reader.shapes.len() == unit.args.len() {
            unit.joined = reader.shapes.iter().map(|shape| shape.joined).collect();
        }
        if let Some(key) = key.as_deref() {
            self.env_item(key, &unit.args);
        }
        unit.acts.downloaded = reader.downloads && key.as_deref() == Some("invoke-expression");
        self.note_how_it_runs(node, key.as_deref(), &reader.shapes, &mut unit);
        let at = unit.stage;
        let scope = self.add_unit(node, key.as_deref(), unit);
        if let Some(scope) = scope {
            self.split.leave_variables(&scope);
        }
        if stops {
            // `ForEach-Object Kill` stops each process it is handed, as a
            // `Stop-Process` that is given them does.
            self.stop_unit(vec![Arg::Input], Vec::new(), Vec::new(), at);
        }
        key
    }

    /// Say how the command at `node`, a unit with `shapes` for its arguments
    /// and the program `key`, is run: by an operator, by a name only known
    /// when it runs, and what a `Stop-Process` is given.
    fn note_how_it_runs(
        &mut self,
        node: Node<'_>,
        key: Option<&str>,
        shapes: &[blocks::Shape],
        unit: &mut Unit,
    ) {
        // `& x` and `. x` run the path `x` names.
        unit.form.called = node
            .child(0)
            .is_some_and(|first| first.kind() == kinds::COMMAND_INVOKATION_OPERATOR);
        // A block or a script run by a name only known when it runs (`& $b`)
        // may move the session; one written out (`& { … }`) is read.
        unit.acts.relocates = key.is_none()
            && !node
                .child_by_field_name("command_name")
                .is_some_and(names_block);
        // The processes a `Stop-Process` is handed by a listing in its own
        // arguments: `-InputObject (Get-Process)`.
        if key == Some("stop-process") {
            if let Some(elements) = node.child_by_field_name("command_elements") {
                unit.listings = self.listings(elements);
                unit.unread_item = self.item.is_some() && self.unread_item(elements);
                unit.listed = shapes.iter().map(|shape| shape.listing).collect();
            }
        }
    }

    /// Add `unit`, the command at `node` with the program `key`, and what a
    /// `Start-Process` or an event action it holds does. The values a
    /// `Start-Process` has in its table are the started program's only:
    /// where they were noted from, for the caller to take off.
    fn add_unit(
        &mut self,
        node: Node<'_>,
        key: Option<&str>,
        mut unit: Unit,
    ) -> Option<VariablesMark> {
        // A block known only when it runs (`-Action $block`, an action given
        // by position or in a splat) is a script the guard cannot read, run
        // by the event.
        if let Some(key) = key.filter(|key| EVENTS.contains(key)) {
            if self.action_unread(node, key) {
                self.split.problem(Problem::Unknown);
            }
        }
        let scope = (key == Some("start-process")).then(|| {
            let scope = self.split.variables_mark();
            self.start_environment(node, &mut unit);
            scope
        });
        // `Start-Process -RedirectStandardOutput f` writes the program's
        // output to `f`, as a redirect does.
        if key == Some("start-process") {
            let params = Params::start_process(&unit.args);
            let files: Vec<Arg> = params
                .values(&["redirectstandardoutput", "redirectstandarderror"])
                .into_iter()
                .cloned()
                .collect();
            for file in files {
                self.split.write(Shell::PowerShell, file);
            }
        }
        launch::add(self.split, unit, self.depth);
        scope
    }

    /// Add the `Stop-Process` a method that stops a process stands for
    /// (`(Get-Process node).Kill()`, `$_.Terminate()`, `% Kill`): it is
    /// judged as one given the same processes, by its `args`, which of them
    /// hold a `Get-Process` listing (`listed`) and what the listings are.
    fn stop_unit(
        &mut self,
        args: Vec<Arg>,
        listed: Vec<bool>,
        listings: Vec<Listing>,
        stage: Option<Stage>,
    ) {
        let mut unit = Unit::new(
            Shell::PowerShell,
            Arg::Known("Stop-Process".to_string()),
            args,
            stage,
        );
        unit.listed = listed;
        unit.listings = listings;
        launch::add(self.split, unit, self.depth);
    }

    /// A call of a method that stops a process (see [`blocks::stops_process`])
    /// on the first of `children`, the object. It is judged as a
    /// `Stop-Process` of that object: the processes a `Get-Process` listing
    /// gives, the item of a `ForEach-Object` block, or a process picked by
    /// an id written out (`[Process]::GetProcessById(1234)`); an object
    /// the guard cannot trace to one of those is any process.
    pub(super) fn stop_call(&mut self, node: Node<'_>, children: &[Node<'_>]) {
        let Some(object) = children.first() else {
            return;
        };
        let text = unit::text(object, self.source);
        if object.kind() == kinds::VARIABLE && self.is_item(text) {
            self.stop_unit(vec![Arg::Input], Vec::new(), Vec::new(), self.item);
        } else if self.holds.contains(&object.id()) {
            let listings = self.listings(node);
            self.stop_unit(
                vec![Arg::Unknown(text.to_string())],
                vec![true],
                listings,
                None,
            );
        } else if let Some(id) = process_by_id(text) {
            self.stop_unit(vec![Arg::Known(id)], vec![false], Vec::new(), None);
        } else {
            self.stop_unit(
                vec![Arg::Unknown(text.to_string())],
                vec![false],
                Vec::new(),
                None,
            );
        }
    }

    /// Add what an element stands for to `args`, and one shape to `shapes` for
    /// each argument, so the two stay in step: the element's own shape goes
    /// with the first argument, and any more it stands for (the three of a
    /// `Where-Object` name filter) are plain.
    pub(super) fn push_element(
        &self,
        args: &mut Vec<Arg>,
        shapes: &mut Vec<blocks::Shape>,
        element: Node<'_>,
        program: Option<&str>,
        joined: bool,
    ) {
        // `$p = @{ Path = 'x' }; Set-Content @p`: a splat of a table the
        // line writes out binds the parameters it holds.
        if let Some(table) = self.variables.splat(element, self.source) {
            for (name, value) in table {
                args.push(Arg::Known(format!("-{name}")));
                args.push(Arg::Known(value.clone()));
                shapes.push(blocks::Shape::default());
                shapes.push(blocks::Shape::default());
            }
            return;
        }
        let made = self.element_args(element, program);
        for (at, arg) in made.into_iter().enumerate() {
            shapes.push(if at == 0 {
                self.shape(element, joined)
            } else {
                blocks::Shape::default()
            });
            args.push(arg);
        }
    }

    /// The arguments an element stands for: one, or three when it is the
    /// block of a `Where-Object` that only compares a process's name
    /// (`{ $_.ProcessName -eq 'node' }`), read as `ProcessName -eq node`.
    fn element_args(&self, element: Node<'_>, program: Option<&str>) -> Vec<Arg> {
        // A value a `Stop-Process` in a block builds on `$_`: the item, when
        // it unwraps to the item or one of the process's own members, and
        // only known when it runs for anything else.
        if program == Some("stop-process") && self.item.is_some() {
            match self.item_use(element) {
                ItemUse::Absent => {}
                ItemUse::Own => return vec![Arg::Input],
                ItemUse::Other => {
                    return vec![Arg::Unknown(unit::text(&element, self.source).to_string())]
                }
            }
        }
        if program == Some("where-object") && is_script_block(element) {
            if let Some(filter) = self.name_filter(element) {
                return filter.to_vec();
            }
        }
        // `Start-Process psql -ArgumentList @('-c', '…')`: an array of
        // strings is its items, as a comma list is.
        if program == Some("start-process") {
            let mut array = element;
            while array.kind() == kinds::UNARY_EXPRESSION && array.named_child_count() == 1 {
                match array.named_child(0) {
                    Some(inner) => array = inner,
                    None => break,
                }
            }
            if array.kind() == kinds::ARRAY_EXPRESSION {
                if let Some(items) = self.literal_array(array) {
                    return items;
                }
            }
        }
        vec![self.expr(element)]
    }

    /// The items of `@( … )` when each is a string whose value is known
    /// (`@('-c', 'SELECT 1')`); `None` for anything else in it.
    fn literal_array(&self, array: Node<'_>) -> Option<Vec<Arg>> {
        let mut items = Vec::new();
        let mut plain = true;
        unit::for_each_node(array, |node| {
            if !node.is_named() || node.id() == array.id() {
                return;
            }
            match node.kind() {
                kinds::STRING_LITERAL => items.push(self.expr(node)),
                kinds::STATEMENT_LIST
                | kinds::PIPELINE
                | kinds::PIPELINE_CHAIN
                | kinds::LOGICAL_EXPRESSION
                | kinds::BITWISE_EXPRESSION
                | kinds::COMPARISON_EXPRESSION
                | kinds::ADDITIVE_EXPRESSION
                | kinds::MULTIPLICATIVE_EXPRESSION
                | kinds::FORMAT_EXPRESSION
                | kinds::RANGE_EXPRESSION
                | kinds::ARRAY_LITERAL_EXPRESSION
                | kinds::UNARY_EXPRESSION
                | kinds::VERBATIM_STRING_CHARACTERS
                | kinds::EXPANDABLE_STRING_LITERAL => {}
                _ => plain = false,
            }
        });
        (plain && items.iter().all(|item| matches!(item, Arg::Known(_)))).then_some(items)
    }

    /// How a value uses `$_`, the item of a `ForEach-Object` block: not at
    /// all; as the item or one of the process's own members (`.Id`, `.Name`,
    /// `.ProcessName`), through any parentheses, `$( )`, `@( )`, cast or
    /// string that holds nothing else; or as anything else (`$_.Parent`,
    /// `$_ + 1`, a call), which is not the processes the pipeline hands on.
    fn item_use(&self, node: Node<'_>) -> ItemUse {
        let mut holds = false;
        unit::for_each_node(node, |inner| {
            holds |=
                inner.kind() == kinds::VARIABLE && self.is_item(unit::text(&inner, self.source));
        });
        if !holds {
            return ItemUse::Absent;
        }
        let mut node = node;
        loop {
            let mut cursor = node.walk();
            let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
            let next = match (node.kind(), children.as_slice()) {
                (kinds::VARIABLE, _) => {
                    return if self.is_item(unit::text(&node, self.source)) {
                        ItemUse::Own
                    } else {
                        ItemUse::Other
                    };
                }
                (kinds::MEMBER_ACCESS, [object, member]) => {
                    let own = object.kind() == kinds::VARIABLE
                        && self.is_item(unit::text(object, self.source))
                        && member.kind() == kinds::MEMBER_NAME
                        && ["id", "name", "processname"]
                            .iter()
                            .any(|own| unit::text(member, self.source).eq_ignore_ascii_case(own));
                    return if own { ItemUse::Own } else { ItemUse::Other };
                }
                // `"$_"` and `"$($_.Id)"`: a string that is one expansion.
                (kinds::STRING_LITERAL, [literal])
                    if literal.kind() == kinds::EXPANDABLE_STRING_LITERAL =>
                {
                    match literal
                        .named_children(&mut literal.walk())
                        .collect::<Vec<_>>()
                        .as_slice()
                    {
                        [only]
                            if only.start_byte() == literal.start_byte() + 1
                                && only.end_byte() + 1 == literal.end_byte() =>
                        {
                            *only
                        }
                        _ => return ItemUse::Other,
                    }
                }
                // `[int]$_.Id`: a cast of the value, which the grammar holds
                // in an operator's layer (`-not $_.Id` is one too, and not a
                // cast).
                (kinds::EXPRESSION_WITH_UNARY_OPERATOR, [cast])
                    if cast.kind() == kinds::CAST_EXPRESSION =>
                {
                    *cast
                }
                // `[int]$_.Id`: a cast of the value.
                (kinds::CAST_EXPRESSION, [kind, value]) if kind.kind() == kinds::TYPE_LITERAL => {
                    *value
                }
                (
                    kinds::PARENTHESIZED_EXPRESSION
                    | kinds::SUB_EXPRESSION
                    | kinds::ARRAY_EXPRESSION
                    | kinds::STATEMENT_LIST
                    | kinds::PIPELINE
                    | kinds::PIPELINE_CHAIN
                    | kinds::UNARY_EXPRESSION
                    | kinds::ARRAY_LITERAL_EXPRESSION
                    | kinds::LOGICAL_EXPRESSION
                    | kinds::BITWISE_EXPRESSION
                    | kinds::COMPARISON_EXPRESSION
                    | kinds::ADDITIVE_EXPRESSION
                    | kinds::MULTIPLICATIVE_EXPRESSION
                    | kinds::FORMAT_EXPRESSION
                    | kinds::RANGE_EXPRESSION,
                    [only],
                ) => *only,
                _ => return ItemUse::Other,
            };
            node = next;
        }
    }

    /// Whether any value given to a `Stop-Process` (`elements`, its
    /// arguments) is built on `$_` into something that is not the item.
    fn unread_item(&self, elements: Node<'_>) -> bool {
        let mut cursor = elements.walk();
        let other = elements.named_children(&mut cursor).any(|element| {
            if element.kind() == kinds::ARRAY_LITERAL_EXPRESSION {
                let mut items = element.walk();
                let other = element
                    .named_children(&mut items)
                    .any(|item| self.item_use(item) == ItemUse::Other);
                other
            } else {
                self.item_use(element) == ItemUse::Other
            }
        });
        other
    }

    /// `{ $_.Name -eq 'x' }`: the property, the operator and the value of a
    /// block that is only a comparison of a process's name, with `-eq`,
    /// `-like` or `-match` (and their case-sensitive and -insensitive
    /// spellings).
    fn name_filter(&self, block: Node<'_>) -> Option<[Arg; 3]> {
        // The block's one statement, through the grammar's layers.
        let mut node = block;
        for kind in [
            kinds::SCRIPT_BLOCK_EXPRESSION,
            kinds::SCRIPT_BLOCK,
            kinds::SCRIPT_BLOCK_BODY,
            kinds::STATEMENT_LIST,
        ] {
            while node.kind() != kind {
                node = only_child(node)?;
            }
            node = only_child(node)?;
        }
        while node.kind() != kinds::COMPARISON_EXPRESSION {
            node = only_child(node)?;
        }
        let mut cursor = node.walk();
        let parts: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        let [left, operator, right] = parts.as_slice() else {
            return None;
        };
        let operator = unit::text(operator, self.source).to_ascii_lowercase();
        if !matches!(
            operator.as_str(),
            "-eq"
                | "-ieq"
                | "-ceq"
                | "-like"
                | "-ilike"
                | "-clike"
                | "-match"
                | "-imatch"
                | "-cmatch"
        ) {
            return None;
        }
        let mut member = *left;
        while member.kind() != kinds::MEMBER_ACCESS {
            member = only_child(member)?;
        }
        let mut cursor = member.walk();
        let parts: Vec<Node<'_>> = member.named_children(&mut cursor).collect();
        let [item, property] = parts.as_slice() else {
            return None;
        };
        if item.kind() != kinds::VARIABLE
            || !matches!(
                unit::text(item, self.source).to_ascii_lowercase().as_str(),
                "$_" | "$psitem"
            )
            || property.kind() != kinds::MEMBER_NAME
        {
            return None;
        }
        let property = unit::text(property, self.source).to_ascii_lowercase();
        if !matches!(property.as_str(), "name" | "processname") {
            return None;
        }
        let mut value = *right;
        while value.kind() != kinds::STRING_LITERAL {
            value = only_child(value)?;
        }
        let Arg::Known(value) = self.expr(value) else {
            return None;
        };
        Some([
            Arg::Known(property),
            Arg::Known(operator),
            Arg::Known(value),
        ])
    }

    /// The arguments of a command as its rules read them, with no side
    /// effects.
    pub(super) fn plain_args(&self, command: Node<'_>, program: Option<&str>) -> Vec<Arg> {
        let mut args = Vec::new();
        let Some(elements) = command.child_by_field_name("command_elements") else {
            return args;
        };
        let mut cursor = elements.walk();
        for element in elements.named_children(&mut cursor) {
            match element.kind() {
                kinds::COMMAND_ARGUMENT_SEP => {
                    if unit::text(&element, self.source).contains(':') {
                        attach_colon(&mut args);
                    }
                }
                kinds::REDIRECTION | kinds::COMMENT => {}
                kinds::ARRAY_LITERAL_EXPRESSION => {
                    let mut items = element.walk();
                    for item in element.named_children(&mut items) {
                        args.extend(self.element_args(item, program));
                    }
                }
                _ => args.extend(self.element_args(element, program)),
            }
        }
        args
    }

    /// The key of a command node's program, when it is written out.
    pub(super) fn command_key(&self, command: Node<'_>) -> Option<String> {
        let name = command.child_by_field_name("command_name")?;
        let name = self.name(name);
        name.known()
            .map(|program| unit::key(program, Shell::PowerShell))
    }
}
