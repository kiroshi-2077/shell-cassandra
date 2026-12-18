//! The node kinds of the tree-sitter-bash grammar the posix walk reads, by name.

/// Declare the kinds as constants, and keep them in lists for the test that
/// each is a kind of the grammar.
macro_rules! kinds {
    (named: { $($name:ident = $text:literal,)* } anonymous: { $($atoken:ident = $atext:literal,)* }) => {
        $(pub(crate) const $name: &str = $text;)*
        $(pub(crate) const $atoken: &str = $atext;)*

        /// The named kinds.
        #[cfg(test)]
        const NAMED: &[&str] = &[$($text),*];
        /// The kinds of the tokens that are no named node.
        #[cfg(test)]
        const ANONYMOUS: &[&str] = &[$($atext),*];
    };
}

kinds! {
    named: {
        ANSI_C_STRING = "ansi_c_string",
        ARITHMETIC_EXPANSION = "arithmetic_expansion",
        ARRAY = "array",
        BINARY_EXPRESSION = "binary_expression",
        BRACE_EXPRESSION = "brace_expression",
        C_STYLE_FOR_STATEMENT = "c_style_for_statement",
        CASE_ITEM = "case_item",
        CASE_STATEMENT = "case_statement",
        COMMAND = "command",
        COMMAND_NAME = "command_name",
        COMMAND_SUBSTITUTION = "command_substitution",
        COMMENT = "comment",
        COMPOUND_STATEMENT = "compound_statement",
        CONCATENATION = "concatenation",
        DECLARATION_COMMAND = "declaration_command",
        DO_GROUP = "do_group",
        ELIF_CLAUSE = "elif_clause",
        ELSE_CLAUSE = "else_clause",
        EXPANSION = "expansion",
        FILE_DESCRIPTOR = "file_descriptor",
        FILE_REDIRECT = "file_redirect",
        FOR_STATEMENT = "for_statement",
        FUNCTION_DEFINITION = "function_definition",
        HEREDOC_BODY = "heredoc_body",
        HEREDOC_CONTENT = "heredoc_content",
        HEREDOC_END = "heredoc_end",
        HEREDOC_REDIRECT = "heredoc_redirect",
        HEREDOC_START = "heredoc_start",
        HERESTRING_REDIRECT = "herestring_redirect",
        IF_STATEMENT = "if_statement",
        LIST = "list",
        NEGATED_COMMAND = "negated_command",
        NUMBER = "number",
        PARENTHESIZED_EXPRESSION = "parenthesized_expression",
        PIPELINE = "pipeline",
        POSTFIX_EXPRESSION = "postfix_expression",
        PROCESS_SUBSTITUTION = "process_substitution",
        RAW_STRING = "raw_string",
        REDIRECTED_STATEMENT = "redirected_statement",
        SIMPLE_EXPANSION = "simple_expansion",
        SPECIAL_VARIABLE_NAME = "special_variable_name",
        STRING = "string",
        STRING_CONTENT = "string_content",
        SUBSCRIPT = "subscript",
        SUBSHELL = "subshell",
        TERNARY_EXPRESSION = "ternary_expression",
        TEST_COMMAND = "test_command",
        TEST_OPERATOR = "test_operator",
        UNARY_EXPRESSION = "unary_expression",
        UNSET_COMMAND = "unset_command",
        VARIABLE_ASSIGNMENT = "variable_assignment",
        VARIABLE_ASSIGNMENTS = "variable_assignments",
        VARIABLE_NAME = "variable_name",
        WHILE_STATEMENT = "while_statement",
        WORD = "word",
    }
    anonymous: {
        DOLLAR = "$",
        AMPERSAND = "&",
        DOUBLE_PIPE = "||",
        SELECT = "select",
        THEN = "then",
    }
}

#[cfg(test)]
mod tests {
    use super::{ANONYMOUS, NAMED};

    #[test]
    fn each_kind_named_is_a_kind_of_the_grammar() {
        let language: tree_sitter::Language = tree_sitter_bash::LANGUAGE.into();
        let missing_named: Vec<&&str> = NAMED
            .iter()
            .filter(|kind| language.id_for_node_kind(kind, true) == 0)
            .collect();
        let missing_tokens: Vec<&&str> = ANONYMOUS
            .iter()
            .filter(|kind| language.id_for_node_kind(kind, false) == 0)
            .collect();
        assert!(
            missing_named.is_empty(),
            "not named kinds: {missing_named:?}"
        );
        assert!(
            missing_tokens.is_empty(),
            "not token kinds: {missing_tokens:?}"
        );
    }
}
