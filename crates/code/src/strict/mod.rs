// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The one gate in front of the inline readers: whether a piece of code is
//! read whole, so that a line with nothing found in it is safe.
//!
//! The readers find the calls that delete, write, move and run, and the paths
//! they name. What they find is kept whatever the code looks like. But a line
//! whose code they find nothing in is only safe when the code is nothing else
//! than a few plain statements the guard reads in full: an allow-list of what
//! the grammar may hold, not a list of what is known to be dangerous. Code
//! that has anything else in it (a function, a class, a loop, an import off
//! the list, a call off the list, a name nothing bound) is `unknown`, because
//! the reader has no row for what it does.
//!
//! The subset, for Python and for JavaScript alike:
//!
//! - it parses, and holds at least one statement;
//! - its statements are expression statements, assignments to a plain name
//!   and `if`/`else`, so the code runs straight through;
//! - its calls are on a short list that only computes (`print`, `len`, `str`,
//!   `time.time`, `console.log`, `Math.max`, the methods of a string or a
//!   list), or `open` in Python, which the reader judges by its path and mode;
//! - its imports are the modules built into the interpreter binary (`sys`,
//!   `errno`, `itertools`, `time`) in Python 3, and `sys` and `errno` alone in
//!   Python 2, which no file in the folder the code runs in can stand in for,
//!   and it has no import, `require` or `eval` in JavaScript;
//! - it names nothing that is not a name it set, a call on the list or a
//!   module on the list that it imported (JavaScript's are always there), and
//!   sets none of those;
//! - it reaches into nothing: no attribute that starts with an underscore, and
//!   in JavaScript no member other than `length` and the methods on the list.
//!
//! Ruby is held to more, and Perl to a smaller subset that is not read from
//! the grammar's tree but from the text, in `perl_subset`: Perl's lexer
//! reads a `/`, a `<` or a `{` by what comes before it, which no grammar
//! reproduces.

use tree_sitter::Node;

#[cfg(feature = "perl")]
use crate::parse::Parsed;
use crate::parse::{self, Ancestor, Budget, MAX_TREE_DEPTH};
use crate::{Language, Understanding};

mod javascript;
#[cfg(feature = "perl")]
mod perl_subset;
mod python;
#[cfg(feature = "ruby")]
mod ruby;

use self::javascript::javascript;
use self::python::python;
#[cfg(feature = "ruby")]
use self::ruby::ruby;

/// Turn the subset result into an [`Understanding`]: code whose budget ran out
/// is never understood.
fn finish(imports: Option<bool>, budget: &Budget) -> Understanding {
    match imports {
        Some(imports) if !budget.is_spent() => Understanding::Understood { imports },
        _ => Understanding::NotUnderstood,
    }
}

/// Whether `code` is read whole: nothing in it is outside the allow-list.
/// The code is parsed within `budget`: code whose parse is stopped is not
/// understood.
pub(crate) fn understand(language: Language, code: &str, budget: &Budget) -> Understanding {
    if has_odd_character(code) {
        return Understanding::NotUnderstood;
    }
    let imports = match language {
        Language::Python => python(code, false, budget),
        Language::JavaScript => javascript(code, budget).then_some(false),
        #[cfg(feature = "ruby")]
        Language::Ruby => ruby(code, budget).then_some(false),
        #[cfg(not(feature = "ruby"))]
        Language::Ruby => None,
        #[cfg(feature = "perl")]
        Language::Perl => perl(code, budget).then_some(false),
        #[cfg(not(feature = "perl"))]
        Language::Perl => None,
    };
    finish(imports, budget)
}

/// [`understand`] for Python 2, which has fewer modules built in.
pub(crate) fn understand_python2(code: &str, budget: &Budget) -> Understanding {
    if has_odd_character(code) {
        return Understanding::NotUnderstood;
    }
    finish(python(code, true, budget), budget)
}

/// Whether a node with `above` over it is within [`MAX_TREE_DEPTH`]: the
/// readers stop walking past it (`deep`), so the acts of code nested deeper
/// are not all found, and such code is never read whole.
fn shallow(above: &[Ancestor<'_>]) -> bool {
    above.len() <= MAX_TREE_DEPTH
}

/// Whether `code` holds a control character other than a newline or a tab,
/// or a line separator the grammars and the interpreters read differently.
fn has_odd_character(code: &str) -> bool {
    code.chars().any(|c| {
        (c.is_control() && !matches!(c, '\n' | '\t')) || matches!(c, '\u{2028}' | '\u{2029}')
    })
}

/// Whether a name is plain ASCII letters, digits, `_` and `$`: Python reads a
/// name in its NFKC form (a full-width `＿＿class＿＿` is `__class__`) and
/// JavaScript reads an escape in one (`console`), so a name written any
/// other way is not the name the checks above see.
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$'))
}

fn text<'a>(node: Node<'_>, code: &'a str) -> &'a str {
    parse::text(&node, code)
}

/// Whether the tree holds a statement that is not a comment.
fn has_statement(root: Node<'_>) -> bool {
    let mut cursor = root.walk();
    let found = root
        .named_children(&mut cursor)
        .any(|child| child.kind() != "comment");
    found
}

/// Perl code that is read whole: it parses with no error, and the text is in
/// the subset of `perl_subset`, which is written over the text and not over
/// the tree, since Perl's lexer reads a `/`, a `<` or a `{` by what came
/// before it, and no grammar does.
#[cfg(feature = "perl")]
fn perl(code: &str, budget: &Budget) -> bool {
    matches!(crate::lang::perl::parse(budget, code), Parsed::Tree(_)) && perl_subset::accepts(code)
}
