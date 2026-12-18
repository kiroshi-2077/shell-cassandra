// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The walk over the syntax tree and the statements it meets.

use tree_sitter::Node;

use crate::analysis::{path, shorten};
use crate::lang::scripting::ScriptReader;
use crate::parse::{self, Ancestor, Arg};
use crate::{Act, Language};

use super::tables::{HANDLE_METHODS, POSIX_PURE, SIGNAL_WORDS, SPEC_METHODS};
use super::values::is_plain_string;
use super::Reader;

impl<'s> Reader<'s, '_> {
    /// Note what the walk needs ahead of it: the subs the code declares, and
    /// whether it can make a call the reader does not name (`AUTOLOAD`).
    pub(super) fn prepare(&mut self, root: Node<'_>) {
        let mut names = Vec::new();
        parse::for_each_node(self.budget, root, |node| {
            if matches!(
                node.kind(),
                "subroutine_declaration_statement" | "method_declaration_statement"
            ) {
                if let Some(name) = node.child_by_field_name("name") {
                    names.push(parse::text(&name, self.src).to_string());
                }
            }
        });
        for name in names {
            let base = name.rsplit("::").next().unwrap_or_default().to_string();
            if matches!(
                base.as_str(),
                "AUTOLOAD" | "DESTROY" | "import" | "unimport"
            ) {
                self.reading.unread(&name);
            }
            self.declared.insert(base);
        }
    }

    pub(super) fn visit(
        &mut self,
        node: Node<'_>,
        field: Option<&'static str>,
        above: &[Ancestor<'_>],
    ) {
        // A keyword or a delimiter is the business of the node it is in.
        if !node.is_named() {
            return;
        }
        let parent = above.last().map(|ancestor| ancestor.node);
        match node.kind() {
            "function_call_expression"
            | "ambiguous_function_call_expression"
            | "func1op_call_expression"
            | "func0op_call_expression" => {
                if let Some(call) = self.shape(node) {
                    self.call(&call);
                }
            }
            // A call with no arguments and no parentheses (`die`, `unlink`).
            "function" if field != Some("function") => self.bare_function(node, parent),
            "bareword" if self.text(node) == "dump" => self.unread(node),
            "method_call_expression" => self.method(node),
            // `$f->(…)`: a call of what a value holds.
            "coderef_call_expression" | "goto_expression" => self.unread(node),
            "sort_expression" => self.sort(node),
            "eval_expression" => self.eval(node),
            "require_expression" => self.unread(node),
            "use_statement" => self.use_statement(node),
            "command_string" => self.command_string(node),
            "command_heredoc_token" => {
                let shown = shorten(self.text(node));
                self.act(Act::Script(Arg::Unknown(shown)));
            }
            // What Perl runs by its own rules.
            "format_statement"
            | "class_statement"
            | "role_statement"
            | "async_block_expression"
            | "await_expression" => self.unread(node),
            // `<>` and `<ARGV>` open the files the command line names, as a
            // two-argument `open` does.
            "readline_expression" => self.readline(node),
            "substitution_regexp" => self.substitution(node),
            "match_regexp" | "quoted_regexp" => {
                if self.holds_code(node) {
                    self.unread(node);
                }
            }
            "assignment_expression" => self.assignment(node),
            "localization_expression" => self.localization(node, field, parent),
            "postinc_expression" | "preinc_expression" | "postdec_expression"
            | "predec_expression" => {
                if let Some(operand) = node.child_by_field_name("operand").or(node.named_child(0)) {
                    self.target(operand, None);
                }
            }
            "undef_expression" => self.undef(node),
            "refgen_expression" => {
                // A reference to the environment may be written through.
                if node.named_child(0).is_some_and(|inner| self.is_env(inner)) {
                    self.act(Act::Environment);
                }
            }
            "pod" => self.pod(node, parent),
            "array" | "hash" | "container_variable" | "slice_container_variable"
                if self.container_of(node, "INC") =>
            {
                // Where a `require` and a `use` look.
                self.unread(node);
            }
            "scalar" if self.varname(node) == Some("^I") => self.unread(node),
            _ => {}
        }
    }

    /// A call with no arguments and no parentheses (`die`, `unlink`), unless
    /// it only names a sub.
    fn bare_function(&mut self, node: Node<'_>, parent: Option<Node<'_>>) {
        let parent_kind = parent.map_or("", |parent| parent.kind());
        let text = self.text(node);
        // `\&foo` and `defined &foo` name a sub and do not call it;
        // `sort foo @list` is read where `sort` is.
        let named_only = matches!(parent_kind, "refgen_expression" | "sort_expression")
            || (text.starts_with('&')
                && parent.is_some_and(|parent| {
                    let name = self.text(parent);
                    name.starts_with("defined") || name.starts_with("exists")
                }));
        if !named_only {
            let call = self.shape_of(node, node, Vec::new(), None);
            self.call(&call);
        }
    }

    /// `sort NAME LIST` and `sort $by LIST` call a sub by name.
    fn sort(&mut self, node: Node<'_>) {
        let by = node.child_by_field_name("callback");
        if by.is_some_and(|by| by.kind() != "block") {
            self.unread(node);
        }
    }

    /// A backtick string, which the shell runs.
    fn command_string(&mut self, node: Node<'_>) {
        let parts = self.literal(node, 1);
        let script = path(parts.value(), self.text(node));
        self.act(Act::Script(script));
    }

    /// `<>` and `<ARGV>` open the files the command line names, as a
    /// two-argument `open` does.
    fn readline(&mut self, node: Node<'_>) {
        let handle = node.named_child(0).map(|handle| self.text(handle).trim());
        if handle.is_none_or(|handle| handle == "ARGV") {
            self.unread(node);
        }
    }

    /// `s///`, which runs code with the `e` modifier or a code block.
    fn substitution(&mut self, node: Node<'_>) {
        let evaluates = node
            .child_by_field_name("modifiers")
            .is_some_and(|modifiers| self.text(modifiers).contains('e'));
        if evaluates || self.holds_code(node) {
            self.unread(node);
        }
    }

    /// `local x`, which sets `x` unless it is the left side of an assignment.
    fn localization(
        &mut self,
        node: Node<'_>,
        field: Option<&'static str>,
        parent: Option<Node<'_>>,
    ) {
        let assigned = field == Some("left")
            && parent.is_some_and(|parent| parent.kind() == "assignment_expression");
        if !assigned {
            if let Some(inner) = node.named_child(0) {
                self.target(inner, None);
            }
        }
    }

    /// `undef x`, which sets `x`, and reads `@INC` unread when it is that.
    fn undef(&mut self, node: Node<'_>) {
        if let Some(operand) = node.named_child(0) {
            self.target(operand, None);
            if self.container_of(operand, "INC") {
                self.unread(node);
            }
        }
    }

    /// A pod document, which is no document to Perl when the grammar starts
    /// it in the middle of an expression.
    fn pod(&mut self, node: Node<'_>, parent: Option<Node<'_>>) {
        let after_statement = match node.prev_sibling() {
            None => true,
            Some(before) => {
                matches!(self.text(before).trim_end().chars().last(), Some(';' | '}'))
            }
        };
        let at_top = parent.is_none_or(|parent| matches!(parent.kind(), "source_file" | "block"));
        if !after_statement || !at_top {
            self.unread(node);
        }
    }

    /// The name a variable node holds, without its sigil.
    pub(super) fn varname(&self, node: Node<'_>) -> Option<&'s str> {
        let mut cursor = node.walk();
        let name = node
            .named_children(&mut cursor)
            .find(|child| child.kind() == "varname" && child.named_child_count() == 0)?;
        Some(self.text(name))
    }

    /// Whether `node` is a variable, an element or a slice of the container
    /// `name` (`@INC`, `$INC{x}`, `%INC`).
    pub(super) fn container_of(&self, node: Node<'_>, name: &str) -> bool {
        match node.kind() {
            "array" | "hash" | "container_variable" | "slice_container_variable" => {
                self.varname(node) == Some(name)
            }
            "hash_element_expression" | "slice_expression" | "keyval_expression" => node
                .child_by_field_name("hash")
                .is_some_and(|inner| self.varname(inner) == Some(name)),
            "array_element_expression" => node
                .child_by_field_name("array")
                .is_some_and(|inner| self.varname(inner) == Some(name)),
            _ => false,
        }
    }

    /// Whether `node` is the environment, or an element or a slice of it.
    pub(super) fn is_env(&self, node: Node<'_>) -> bool {
        self.container_of(node, "ENV")
    }

    /// Whether a pattern or a replacement holds code Perl runs when it
    /// matches (`(?{ … })`, `(??{ … })`).
    pub(super) fn holds_code(&self, node: Node<'_>) -> bool {
        let text = self.text(node);
        text.contains("(?{") || text.contains("(??{") || text.contains("(?(?{")
    }

    /// What a write to `target` is: the environment, or what makes Perl run
    /// what the reader cannot follow (the load path, a glob, `$0`). `value`
    /// is what it is set to, when it is.
    pub(super) fn target(&mut self, target: Node<'_>, value: Option<Node<'_>>) {
        let mut stack = vec![target];
        let mut environment = false;
        let mut seen = 0;
        while let Some(next) = stack.pop() {
            seen += 1;
            if seen > 1024 || !self.budget.walk(1) {
                break;
            }
            match next.kind() {
                "list_expression"
                | "parenthesized_expression"
                | "localization_expression"
                | "variable_declaration" => {
                    let mut cursor = next.walk();
                    let children: Vec<Node<'_>> = next.named_children(&mut cursor).collect();
                    stack.extend(children);
                }
                "glob" | "glob_deref_expression" | "glob_slot_expression" => self.unread(next),
                "scalar" if matches!(self.varname(next), Some("0" | "^X" | "^I")) => {
                    self.unread(next);
                }
                _ if self.is_env(next) => environment = true,
                _ if ["INC", "ISA"]
                    .iter()
                    .any(|name| self.container_of(next, name)) =>
                {
                    self.unread(next);
                }
                _ if self.container_of(next, "SIG")
                    && !value.is_some_and(|value| self.harmless_signal(value)) =>
                {
                    self.unread(next);
                }
                _ => {}
            }
        }
        if environment {
            self.act(Act::Environment);
        }
    }

    /// Whether a `%SIG` entry set to `value` calls no sub by a name the code
    /// gives as a string: a sub written out, a reference to a named sub,
    /// `IGNORE`, `DEFAULT`.
    pub(super) fn harmless_signal(&mut self, value: Node<'_>) -> bool {
        match value.kind() {
            "anonymous_subroutine_expression" | "undef_expression" => true,
            "refgen_expression" => value
                .named_child(0)
                .is_some_and(|inner| inner.kind() == "function"),
            "string_literal" | "interpolated_string_literal" => {
                let parts = self.literal(value, 1);
                parts
                    .value()
                    .is_some_and(|text| SIGNAL_WORDS.contains(&text.as_str()))
            }
            _ => false,
        }
    }

    pub(super) fn assignment(&mut self, node: Node<'_>) {
        let (Some(left), right) = (
            node.child_by_field_name("left"),
            node.child_by_field_name("right"),
        ) else {
            return;
        };
        self.target(left, right);
    }

    /// `eval` of a literal string is code Perl runs, read again; `eval { … }`
    /// is read where it is; any other is not read. `do FILE` runs a file.
    pub(super) fn eval(&mut self, node: Node<'_>) {
        let Some(first) = node.named_child(0) else {
            self.unread(node);
            return;
        };
        match first.kind() {
            "block" => {}
            "filename" => self.unread(node),
            _ => {
                let parts = self.parts(first, 1);
                if let Some(code) = parts.value().filter(|_| is_plain_string(first)) {
                    self.act(Act::Code(Language::Perl, code));
                } else {
                    self.unread(node);
                }
            }
        }
    }

    /// `use` and `no`: the pragmas that change nothing the reader reads, and
    /// the modules it has rows for, imported only by the names of those
    /// rows. Any other loads code the reader does not read.
    pub(super) fn use_statement(&mut self, node: Node<'_>) {
        let Some(module) = node.child_by_field_name("module") else {
            self.unread(node);
            return;
        };
        let module = self.text(module);
        let mut cursor = node.walk();
        let imports: Vec<Node<'_>> = node
            .named_children(&mut cursor)
            .filter(|child| child.kind() != "package" && child.kind() != "comment")
            .collect();
        let allowed: &[&str] = match module {
            "strict" | "warnings" | "utf8" | "integer" | "feature" | "File::Spec"
            | "File::Basename" => return,
            "File::Path" => &["mkpath", "make_path", "rmtree", "remove_tree"],
            "File::Copy" => &["copy", "move", "cp", "mv", "syscopy"],
            "IPC::Open2" => &["open2"],
            "IPC::Open3" => &["open3"],
            "POSIX" if !imports.is_empty() => &POSIX_PURE,
            _ => {
                self.unread(node);
                return;
            }
        };
        for import in imports {
            let words = self.words(import);
            if !words
                .as_ref()
                .is_some_and(|words| words.iter().all(|word| allowed.contains(&word.as_str())))
            {
                self.unread(node);
                return;
            }
        }
    }

    /// The words a list of names gives (`qw(a b)`, `'a', 'b'`, `()`), when
    /// all are written out.
    pub(super) fn words(&mut self, node: Node<'_>) -> Option<Vec<String>> {
        let mut found = Vec::new();
        for item in self.items(node) {
            match item.kind() {
                "stub_expression" => {}
                "quoted_word_list" => {
                    let text = self.text(item);
                    let content = item
                        .child_by_field_name("content")
                        .map_or("", |content| self.text(content));
                    if text.contains('\\') {
                        return None;
                    }
                    found.extend(content.split_whitespace().map(str::to_string));
                }
                "string_literal" | "interpolated_string_literal" => {
                    found.push(self.literal(item, 1).value()?);
                }
                _ => return None,
            }
        }
        Some(found)
    }

    /// A call of a method.
    pub(super) fn method(&mut self, node: Node<'_>) {
        let Some(method) = node.child_by_field_name("method") else {
            self.unread(node);
            return;
        };
        // `->$name(…)`: a method called by a name the code holds.
        if method.named_child_count() > 0 {
            self.unread(node);
            return;
        }
        let written = self.text(method);
        let name = written.rsplit("::").next().unwrap_or(written);
        if name == "can" {
            self.unread(node);
            return;
        }
        let invocant = node
            .child_by_field_name("invocant")
            .map_or("", |invocant| self.text(invocant));
        let spec =
            matches!(invocant, "File::Spec" | "File::Spec::Unix") && SPEC_METHODS.contains(&name);
        if !spec && !HANDLE_METHODS.contains(&name) && !self.declared.contains(name) {
            self.unread(node);
        }
    }
}
