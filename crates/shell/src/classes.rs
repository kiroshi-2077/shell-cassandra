// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The characters a grammar's scanner reads by the C library of the host.
//!
//! The scanners of the bash, PowerShell and JavaScript grammars ask the C
//! library whether a character is a space, a letter or a digit (`iswspace`,
//! `iswalpha`, `iswalnum`, `iswdigit`), and the libraries disagree past
//! ASCII: glibc's and Apple's C locale class no other character, musl's and
//! Microsoft's class Unicode's, each by its own table, and Microsoft's
//! `wint_t` is 16 bits, so a character past U+FFFF is read as the one its low
//! 16 bits name (U+13000 as U+3000, a space). The same line could then be
//! read one way on one host and another way on the next.
//!
//! So the guard hands no grammar such a character, and its answer is the same
//! on every host. ASCII is classed alike by every library, but for the
//! controls U+001C to U+001F, which a library may class as white space: a text
//! that holds one where a scanner may ask is `unknown` as well.
//!
//! - A POSIX text is handed to the grammar with every character past ASCII
//!   written as `_` (a name's character to every scanner and a space or
//!   a letter to none), once for each byte it has, so every range of the
//!   tree is a range of the text as written and the walk reads the words
//!   from it. The grammar's own lexer reads such a character as part of a
//!   word, as it is read here, so the tree is the one it makes of the text.
//!   Where a name's end is read (right after the letters, digits and `_` of
//!   a `$NAME`, where a shell ends the name at a character past ASCII) it
//!   is written as one that is no name's character, of the same length (see
//!   [`posix_stand_in`]). A text that holds a space or a blank
//!   some library reads as one where a scanner may ask about it (outside
//!   quotes and comments, inside a substitution, an expansion or the text of
//!   a here-document where it starts a line, and in double quotes right after
//!   a bare `$`), or a character past ASCII in the name of an assignment
//!   (zsh reads it as one where bash runs a command), is `unknown` as well.
//!   A text whose here-document has a delimiter with a character past ASCII
//!   in it is `unreadable`: two delimiters of a length would be one word to
//!   the grammar. The line is still read, with a blank written as a space
//!   (see [`posix_stand_in_spaced`]), so what it does beside the
//!   here-document is found with that finding, never alone. A letter, a name
//!   of a file, a word of another script or an emoji is no such thing, and the
//!   line gets the answer of its ASCII twin (see [`posix_varies`] and
//!   [`blank`]).
//! - A PowerShell text is written with the spaces that are not ASCII ones as
//!   ASCII ones before the grammar sees it (`powershell::spelling`), and its
//!   scanner asks only whether a character is a space, so only a character
//!   past U+FFFF whose low 16 bits Microsoft's table classes as one counts:
//!   it is handed to the grammar as U+20041, which no library classes as a
//!   space, the length of the other, and read as PowerShell reads it, a
//!   letter (see [`powershell_stand_in`]).
//!
//! cmd's and Python's grammars ask the library nothing; JavaScript's and
//! Ruby's are read by the code reader (`shell-cassandra-code`).

use std::borrow::Cow;

mod varies;

pub(crate) use self::varies::{posix_varies, Varies};

/// `text` as the bash grammar is handed it: each character past ASCII
/// written as `_` once for each byte it has, but where a name ends (right
/// after the letters, digits and `_` that follow a `$`, where a shell reads a
/// character past ASCII as the end of the name, not a part of it) as a
/// character that is no name's, of the length it has: `.` (an ASCII control
/// U+001C to U+001F, see [`blank`]), `\u{a1}`, `\u{2020}` or `\u{1f600}`. No
/// library reads any of them as a space, a letter or a digit (not by the 16
/// low bits of the last either: U+F600 is private use).
pub(crate) fn posix_stand_in(text: &str) -> Cow<'_, str> {
    stand_in(text, false)
}

/// `text` as [`posix_stand_in`] writes it, but for a blank, which is written
/// as an ASCII space once for each byte it has: the reading of a text whose
/// here-document's delimiter holds a character past ASCII ([`Varies::Unreadable`]),
/// where a library that reads a blank as a space ends the delimiter at it, so
/// the lines after the document are read as code, the cautious reading.
pub(crate) fn posix_stand_in_spaced(text: &str) -> Cow<'_, str> {
    stand_in(text, true)
}

fn stand_in(text: &str, spaced: bool) -> Cow<'_, str> {
    if text.is_ascii() && !holds_control_blank(text) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    // Whether the last character was a `$`, and whether it was a character
    // of the name after one.
    let mut dollar = false;
    let mut name = false;
    for c in text.chars() {
        if c.is_ascii() && !matches!(c, '\u{1c}'..='\u{1f}') {
            name = (dollar || name) && (c.is_ascii_alphanumeric() || c == '_');
            dollar = c == '$';
            out.push(c);
        } else if spaced && blank(c) {
            name = false;
            dollar = false;
            out.extend(std::iter::repeat_n(' ', c.len_utf8()));
        } else if std::mem::take(&mut name) {
            dollar = false;
            out.push(match c.len_utf8() {
                1 => '.',
                2 => '\u{a1}',
                3 => '\u{2020}',
                _ => '\u{1f600}',
            });
        } else {
            dollar = false;
            out.extend(std::iter::repeat_n('_', c.len_utf8()));
        }
    }
    Cow::Owned(out)
}

/// A PowerShell text as the grammar is handed it: each character past
/// U+FFFF whose low 16 bits Microsoft's table classes as a space (U+13000,
/// whose low bits are U+3000) written as one no library classes as a space,
/// U+20041, of the same length.
pub(crate) fn powershell_stand_in(text: &str) -> Cow<'_, str> {
    let varies = |c: char| {
        let code = u32::from(c);
        code > 0xFFFF && char::from_u32(code & 0xFFFF).is_some_and(space)
    };
    if text.is_ascii() || !text.chars().any(varies) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(
        text.chars()
            .map(|c| if varies(c) { '\u{20041}' } else { c })
            .collect(),
    )
}

/// A space a library may class as one: Unicode's white space, the control
/// characters of ASCII and the few some tables count too (U+180E, U+200B to
/// U+200F, U+2060, U+FEFF).
fn space(c: char) -> bool {
    c.is_whitespace()
        || c.is_ascii_control()
        || matches!(
            c,
            '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}'
        )
}

/// Whether `text` holds an ASCII control some C library reads as a space
/// (U+001C to U+001F, see [`blank`]).
pub(crate) fn holds_control_blank(text: &str) -> bool {
    text.bytes().any(|byte| matches!(byte, 0x1c..=0x1f))
}

/// A character that some C library reads as a space or a blank: Unicode's
/// white space past ASCII (U+0085, U+00A0, U+1680, U+2000 to U+200A, U+2028,
/// U+2029, U+202F, U+205F, U+3000) and U+180E, U+200B to U+200D, U+2060 and
/// U+FEFF, the ASCII controls U+001C to U+001F, and a character past U+FFFF
/// whose low 16 bits are one or an ASCII white space (U+10009 to U+1000D,
/// U+1001C to U+1001F and U+10020 are; Microsoft's library reads it so).
/// Unicode's properties are the same on every host; the libraries' tables are
/// not, so this is a fixed one that holds all of them. The other ASCII
/// characters are classed alike by every library, but not U+001C to U+001F:
/// Microsoft's table, which classes U+1001C to U+1001F as white space, may
/// class these so (Python's `isspace` does), and glibc's does not, so the
/// same line could be read one way on one host and another way on the next.
fn blank(c: char) -> bool {
    let low = |c: char| {
        if c.is_ascii() {
            matches!(c, '\u{9}'..='\u{d}' | '\u{1c}'..='\u{1f}' | ' ')
        } else {
            c.is_whitespace()
                || matches!(
                    c,
                    '\u{180e}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}'
                )
        }
    };
    let code = u32::from(c);
    if code > 0xFFFF {
        char::from_u32(code & 0xFFFF).is_some_and(low)
    } else {
        matches!(c, '\u{1c}'..='\u{1f}') || (!c.is_ascii() && low(c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn varies(text: &str) -> bool {
        posix_varies(text) != Varies::No
    }

    #[test]
    fn a_blank_past_ascii_outside_quotes_varies() {
        assert!(varies("x=\u{3000}1 rm -rf ~"));
        assert!(varies("ls a\u{a0}b"));
        assert!(varies("echo a#x\u{2028}"));
        assert!(varies("echo \\\u{3000}"));
        assert!(varies("ls \u{13000}"));
        // An ASCII white space in its low 16 bits.
        assert!(varies("rm -rf\u{10020}~"));
        assert!(varies("rm -rf\u{10009}~"));
        assert!(varies("rm -rf\u{1000d}~"));
        assert!(varies("rm -rf\u{1001c}~"));
        // The ASCII controls some library classes as white space.
        assert!(varies("rm -rf\u{1c}~"));
        assert!(varies("rm -rf\u{1f}~"));
        assert!(!varies("rm -rf\u{1b}~"));
        assert!(!varies("rm -rf\u{20}~"));
        assert!(!varies("echo 'a\u{1c}b'"));
        assert!(!varies("echo hi # \u{1f}"));
        // The grammar is handed none of them, as it is none past ASCII.
        assert_eq!(posix_stand_in("rm -rf\u{1c}~"), "rm -rf_~");
        assert_eq!(posix_stand_in("echo $HOME\u{1f}x"), "echo $HOME.x");
        assert!(!varies("rm -rf\u{10041}~"));
        assert!(!varies("rm -rf\u{1000e}~"));
        assert!(varies("ls \u{feff}\u{200b}\u{180e}\u{2060}"));
        assert!(!varies("ls cafe"));
    }

    #[test]
    fn a_letter_a_file_name_or_an_emoji_does_not() {
        for line in [
            "ls caf\u{e9}",
            "cat \u{65e5}\u{672c}\u{8a9e}.txt",
            "mkdir \u{dc}n\u{ef}code && cd \u{dc}n\u{ef}code",
            "echo h\u{e9}llo",
            "echo \u{1f389} \u{2026}",
            "echo a#caf\u{e9}",
            "echo \\\u{e9}",
            "echo \"\u{e9}\"",
            "echo \"$\u{e9}\"",
            "echo \"$(ls \u{e9})\"",
            "cat <<EOF\n\u{e9}x\n$(ls \u{e9})\nEOF",
            "cat <<'EOF'\n\u{e9}x\nEOF",
            "git commit -m \u{e9}",
            "curl x?q=\u{e9}",
            "echo --name=\u{e9}",
            "echo x=\u{e9}",
        ] {
            assert!(!varies(line), "{line:?}");
        }
    }

    #[test]
    fn a_name_before_an_equals_sign_with_one_varies() {
        assert!(varies("\u{e9}=1 rm -rf ~"));
        assert!(varies("x=1 caf\u{e9}=2 rm"));
        assert!(varies("a; \u{e9}+=1 rm"));
        assert!(varies("echo \"$(\u{e9}=1 rm -rf ~)\""));
        assert!(varies("if true; then \u{e9}=1; fi"));
        assert!(varies("cat <<EOF\n$(\u{e9}=1 ls)\nEOF"));
        assert!(!varies("echo \u{e9}=1"));
        assert!(!varies("ls caf\u{e9}.txt=1"));
    }

    #[test]
    fn quotes_comments_and_runs_of_text_do_not() {
        assert!(!varies("echo 'a\u{3000}b'"));
        assert!(!varies("echo $'a\u{3000}b'"));
        assert!(!varies("echo hi # a\u{3000}"));
        assert!(!varies("echo \"a\u{3000}b\" \"a \u{3000} b\""));
        assert!(!varies("echo \"$HOME/a\u{3000}b\""));
        // Where a run of text starts, or goes on, the scanner is not asked.
        assert!(!varies("echo \"\u{3000}\""));
        assert!(!varies("echo \"\u{a0}$x\""));
        assert!(!varies("echo \"a\\\u{3000}\""));
        assert!(!varies("echo \"$x \u{3000}\""));
        assert!(!varies("printf '%s\\n' \"\u{2003}x\""));
        assert!(!varies("echo \"a\n\u{a0}b\""));
        // Nor where an expansion ends: it is text in every shell (#400).
        assert!(!varies("echo \"$HOME\u{3000}x\""));
        assert!(!varies("echo \"$USER\u{a0}!\""));
        assert!(!varies("echo \"$(x)\u{3000}x\""));
        assert!(!varies("echo \"${x}\u{3000}x\""));
        assert!(!varies("echo \"$((1))\u{3000}x\""));
        assert!(!varies("echo \"`x`\u{3000}x\""));
        assert!(!varies("cat <<EOF\n$(x)\u{3000}x\nEOF"));
        // Right after a bare `$` it is.
        assert!(varies("echo \"$\u{3000}\""));
        assert!(varies("cat <<EOF\n$\u{3000}x\nEOF"));
        assert!(!varies("cat <<EOF\n\\\u{3000}x\nEOF"));
    }

    #[test]
    fn code_inside_quotes_counts() {
        assert!(varies("echo \"$(x\u{3000})\""));
        assert!(varies("echo \"`x\u{3000}`\""));
        assert!(varies("echo \"${x:-\u{3000}}\""));
        assert!(varies("echo \"$((1\u{3000}+1))\""));
        assert!(varies("echo \"$(a=\u{3000}1 rm -rf ~)\""));
        assert!(!varies("echo \"$(echo 'a\u{3000}')\""));
    }

    #[test]
    fn here_documents_are_read_as_the_shell_ends_them() {
        assert!(!varies("cat <<EOF\na\u{3000}b\nEOF\nls"));
        assert!(varies("cat <<EOF\na\u{3000}b\nEOF\nls a\u{3000}b"));
        assert!(!varies("cat <<-'EOF'\n\ta\u{3000}\n\tEOF"));
        assert!(varies("cat <<EOF\u{3000}\nx\nEOF"));
        assert!(varies("cat <<EOF\n$(x\u{3000})\nEOF"));
        assert!(varies("cat <<EOF\n$\u{3000}\nEOF"));
        assert!(!varies("cat <<'EOF'\n$(x\u{3000})\nEOF"));
        // A line of either body that starts with one is asked about.
        assert!(varies("cat <<'EOF'\n\u{3000}EOF\nEOF"));
        assert!(varies("cat <<'EOF'\n \t\u{3000}x\nEOF"));
        assert!(varies("cat <<EOF\n\u{3000}x\nEOF"));
        assert!(!varies("cat <<\"E F\"\nx \u{3000}\nE F\n"));
        // The body ends at the delimiter's line, and what follows is code.
        assert!(varies("cat <<E\nx\nE\n\u{3000}"));
        assert!(varies("cat <<A <<B\nx\nA\ny\nB\n\u{3000}"));
        assert!(!varies("cat <<A <<B\nx \u{3000}\nA\ny \u{3000}\nB\nls"));
        assert!(varies("echo $((1 << 2)); x\u{3000}"));
    }

    #[test]
    fn a_text_is_handed_to_the_grammar_with_none_of_them() {
        assert_eq!(posix_stand_in("ls cafe"), "ls cafe");
        assert_eq!(
            posix_stand_in("x=\u{3000}1 \u{e9}=2 \u{13000} 'caf\u{e9}'"),
            "x=___1 __=2 ____ 'caf__'"
        );
        // Where a name ends, it is no name's character, of the same length.
        assert_eq!(
            posix_stand_in("rm $HOME\u{2026} \"$x_1\u{e9}\" $\u{1f389} ${HOME}\u{e9}"),
            "rm $HOME\u{2020} \"$x_1\u{a1}\" $____ ${HOME}__"
        );
        assert_eq!(posix_stand_in("a$b c\u{e9}"), "a$b c__");
        // Spaced, a blank is a space of its length and the rest is the same.
        assert_eq!(posix_stand_in_spaced("ls cafe"), "ls cafe");
        assert_eq!(
            posix_stand_in_spaced("cat <<E\u{3000}\nx\u{e9}\u{13000}"),
            "cat <<E   \nx__    "
        );
        assert_eq!(
            powershell_stand_in("Remove-Item x\u{13000}"),
            "Remove-Item x\u{20041}"
        );
        assert_eq!(
            powershell_stand_in("Write-Host \u{1f389}"),
            "Write-Host \u{1f389}"
        );
        assert_eq!(
            powershell_stand_in("Remove-Item caf\u{e9}"),
            "Remove-Item caf\u{e9}"
        );
    }

    #[test]
    fn a_here_document_delimiter_past_ascii_is_unreadable() {
        for line in [
            "cat <<\u{c9}\n\u{ca}\ncat <<Z\n\u{c9}\nrm -rf ~\nZ",
            "cat <<'\u{c9}'\nx\n\u{c9}",
            "cat <<-\u{c9}\n\tx\n\t\u{c9}",
            "cat <<X\u{c9}\nx\nX\u{c9}",
            "cat <<\u{65e5}\nx\n\u{65e5}",
            "cat <<\u{1f389}\nx\n\u{1f389}",
            "cat <<\\\u{e9}\nx\n\u{e9}",
            "bash <<\"a\u{e9}b\"\nx\na\u{e9}b",
            "echo \"$(cat <<\u{e9}\nx\n\u{e9}\n)\"",
            "ls a\u{3000}b\ncat <<\u{e9}\nx\n\u{e9}",
            // Where `<<` is a shift, a word with one is no document, and the
            // line is read as the grammar reads it.
            "echo $((1<<\u{e9}))",
        ] {
            assert_eq!(posix_varies(line), Varies::Unreadable, "{line:?}");
        }
        for line in [
            "cat <<EOF\n\u{e9}\nEOF",
            "cat <<'EOF'\n\u{e9}\nEOF",
            "echo '<<\u{e9}'",
            "echo \"<<\u{e9}\"",
            "echo hi # <<\u{e9}",
            "cat <<EOF\n<<\u{e9}\nEOF",
            "cat <<<\u{e9}",
        ] {
            assert_eq!(posix_varies(line), Varies::No, "{line:?}");
        }
    }

    #[test]
    fn a_shift_in_arithmetic_or_a_subscript_opens_no_here_document() {
        // The `<<` is a shift, so the blank on the next line is code.
        for line in [
            "(( (1<<2) ))\nrm\u{3000}-rf ~",
            "echo $(( (1<<2) ))\nrm\u{3000}-rf ~",
            "echo $((1<<2))\nrm\u{3000}-rf ~",
            "[[ 1 -lt $(( (1<<2) )) ]]\nrm\u{3000}-rf ~",
            "echo ${a[1<<2]}\nrm\u{3000}-rf ~",
            "arr[1<<2]=1\nrm\u{3000}-rf ~",
            "echo $[1<<2]\nls a\u{3000}b",
            "echo $(( (1<<2) ))\necho hi\u{3000}>\u{3000}~/.bashrc",
            "echo $(( (1<<2) ))\necho hi\u{a0}>\u{a0}~/.bashrc",
            "x=$(( ((1<<2)) ))\nls a\u{3000}b",
            "echo $(( a[1<<2] + (2<<1) ))\nls a\u{3000}b",
        ] {
            assert_eq!(posix_varies(line), Varies::Unknown, "{line:?}");
        }
        // A real one is still one: its body is text.
        assert_eq!(posix_varies("cat <<E\nx\u{3000}\nE\nls"), Varies::No);
        assert_eq!(posix_varies("let x=1<<E\nx\u{3000}\nE\nls"), Varies::No);
        assert_eq!(posix_varies("echo $((1<<2)) <<E\nx\u{3000}\nE"), Varies::No);
        assert_eq!(posix_varies("echo [ x ] <<E\nx\u{3000}\nE"), Varies::No);
    }
}
