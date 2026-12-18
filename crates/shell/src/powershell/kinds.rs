// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The node kinds of the tree-sitter-powershell grammar the powershell walk reads, by name.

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
        ADDITIVE_ARGUMENT_EXPRESSION = "additive_argument_expression",
        ADDITIVE_EXPRESSION = "additive_expression",
        ARGUMENT_EXPRESSION = "argument_expression",
        ARGUMENT_LIST = "argument_list",
        ARRAY_EXPRESSION = "array_expression",
        ARRAY_LITERAL_EXPRESSION = "array_literal_expression",
        ASSIGNEMENT_OPERATOR = "assignement_operator",
        ASSIGNMENT_EXPRESSION = "assignment_expression",
        BACKGROUND_OPERATOR = "background_operator",
        BITWISE_ARGUMENT_EXPRESSION = "bitwise_argument_expression",
        BITWISE_EXPRESSION = "bitwise_expression",
        BRACED_VARIABLE = "braced_variable",
        CAST_EXPRESSION = "cast_expression",
        COMMAND = "command",
        COMMAND_ARGUMENT_SEP = "command_argument_sep",
        COMMAND_ELEMENTS = "command_elements",
        COMMAND_INVOKATION_OPERATOR = "command_invokation_operator",
        COMMAND_NAME = "command_name",
        COMMAND_NAME_EXPR = "command_name_expr",
        COMMAND_PARAMETER = "command_parameter",
        COMMENT = "comment",
        COMPARISON_ARGUMENT_EXPRESSION = "comparison_argument_expression",
        COMPARISON_EXPRESSION = "comparison_expression",
        COMPARISON_OPERATOR = "comparison_operator",
        DATA_STATEMENT = "data_statement",
        DECIMAL_INTEGER_LITERAL = "decimal_integer_literal",
        DO_STATEMENT = "do_statement",
        ELEMENT_ACCESS = "element_access",
        EXPANDABLE_HERE_STRING_LITERAL = "expandable_here_string_literal",
        EXPANDABLE_STRING_LITERAL = "expandable_string_literal",
        EXPRESSION_WITH_UNARY_OPERATOR = "expression_with_unary_operator",
        FILE_REDIRECTION_OPERATOR = "file_redirection_operator",
        FOR_STATEMENT = "for_statement",
        FOREACH_STATEMENT = "foreach_statement",
        FORMAT_ARGUMENT_EXPRESSION = "format_argument_expression",
        FORMAT_EXPRESSION = "format_expression",
        FUNCTION_NAME = "function_name",
        FUNCTION_STATEMENT = "function_statement",
        GENERIC_TOKEN = "generic_token",
        HASH_ENTRY = "hash_entry",
        HASH_LITERAL_EXPRESSION = "hash_literal_expression",
        HEXADECIMAL_INTEGER_LITERAL = "hexadecimal_integer_literal",
        IF_STATEMENT = "if_statement",
        INTEGER_LITERAL = "integer_literal",
        INVOKATION_EXPRESSION = "invokation_expression",
        KEY_EXPRESSION = "key_expression",
        LEFT_ASSIGNMENT_EXPRESSION = "left_assignment_expression",
        LOGICAL_ARGUMENT_EXPRESSION = "logical_argument_expression",
        LOGICAL_EXPRESSION = "logical_expression",
        MEMBER_ACCESS = "member_access",
        MEMBER_NAME = "member_name",
        MULTIPLICATIVE_ARGUMENT_EXPRESSION = "multiplicative_argument_expression",
        MULTIPLICATIVE_EXPRESSION = "multiplicative_expression",
        PARENTHESIZED_EXPRESSION = "parenthesized_expression",
        PATH_COMMAND_NAME = "path_command_name",
        PIPELINE = "pipeline",
        PIPELINE_CHAIN = "pipeline_chain",
        PIPELINE_CHAIN_TAIL = "pipeline_chain_tail",
        RANGE_ARGUMENT_EXPRESSION = "range_argument_expression",
        RANGE_EXPRESSION = "range_expression",
        REAL_LITERAL = "real_literal",
        REDIRECTED_FILE_NAME = "redirected_file_name",
        REDIRECTION = "redirection",
        SCRIPT_BLOCK = "script_block",
        SCRIPT_BLOCK_BODY = "script_block_body",
        SCRIPT_BLOCK_EXPRESSION = "script_block_expression",
        SCRIPT_PARAMETER = "script_parameter",
        SIMPLE_NAME = "simple_name",
        STATEMENT_LIST = "statement_list",
        STOP_PARSING = "stop_parsing",
        STRING_LITERAL = "string_literal",
        SUB_EXPRESSION = "sub_expression",
        SWITCH_CONDITION = "switch_condition",
        SWITCH_FILENAME = "switch_filename",
        SWITCH_STATEMENT = "switch_statement",
        TRAP_STATEMENT = "trap_statement",
        TRY_STATEMENT = "try_statement",
        TYPE_LITERAL = "type_literal",
        TYPE_SPEC = "type_spec",
        UNARY_EXPRESSION = "unary_expression",
        VARIABLE = "variable",
        VERBATIM_HERE_STRING_CHARACTERS = "verbatim_here_string_characters",
        VERBATIM_STRING_CHARACTERS = "verbatim_string_characters",
        WHILE_STATEMENT = "while_statement",
    }
    anonymous: {
        COMMA = ",",
        DOT = ".",
        DOUBLE_COLON = "::",
    }
}

#[cfg(test)]
mod tests {
    use super::{ANONYMOUS, NAMED};

    #[test]
    fn each_kind_named_is_a_kind_of_the_grammar() {
        let language: tree_sitter::Language = tree_sitter_powershell::LANGUAGE.into();
        for kind in NAMED {
            assert_ne!(
                language.id_for_node_kind(kind, true),
                0,
                "{kind} is not a named kind"
            );
        }
        for kind in ANONYMOUS {
            assert_ne!(
                language.id_for_node_kind(kind, false),
                0,
                "{kind} is not a token kind"
            );
        }
    }
}
