// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! How much work the walk has done for the line, which its limits are counted
//! against.

/// The most readings of a line's commands with the values it gives their
/// variables (see [`Split::valued_units`]): past it the line is `unknown`.
pub(super) const MOST_VALUED: usize = 256;

/// The most words those readings read again between them: past it the line is
/// `unknown`.
pub(super) const MOST_VALUED_WORK: usize = 1 << 15;

/// The most bytes those readings copy between them, the text of each word and
/// each value in it: past it the line is `unknown`. The words are counted as
/// well ([`MOST_VALUED_WORK`]), but a long value used many times is copied in
/// full each time.
pub(super) const MOST_VALUED_BYTES: usize = 1 << 18;

/// How much work the walk has done for the line, which its limits are counted
/// against.
#[derive(Debug, Default)]
pub(crate) struct Work {
    /// The length of the line, which the work the reader of its inline code
    /// may do is made for.
    pub(crate) line_len: usize,
    /// The work the reader of the line's inline code may do, shared by
    /// every reading of it (made at the first).
    #[cfg(feature = "inline")]
    pub(crate) reader: Option<shell_cassandra_code::Budget>,
    /// The bytes of text the grammars have parsed for the line, and the
    /// bytes their lexers were handed for it: see [`MAX_LEXED`].
    pub(in crate::unit) parsed_bytes: usize,
    pub(in crate::unit) lexed_bytes: usize,
    /// The characters the lexers of the grammars whose recoveries are
    /// counted moved over for the line, and the recoveries from an error
    /// those grammars started: see [`MAX_SCANNED`] and [`MAX_RECOVERIES`].
    pub(in crate::unit) scanned_chars: usize,
    pub(in crate::unit) recoveries: usize,
    /// The reports of its progress the grammars whose recoveries are
    /// counted made for the line without their log: see [`MAX_QUIET`].
    pub(in crate::unit) quiet_reports: usize,
    /// How many times the line has forked into two readings, each judged
    /// (see [`crate::launch::Launch::Either`]).
    pub(in crate::unit) forks: usize,
    /// The pipes the line's scripts hold in all, counted before they are
    /// parsed: see `MAX_LINE_PIPES` in `tangled.rs`.
    pub(in crate::unit) pipes: usize,
    /// How much nested script text has been read, in bytes (and one for
    /// each script), and how much of the line has been read again (see
    /// [`read_again`]): a line that makes the same script be read again and
    /// again must come back unreadable, not take forever.
    pub(in crate::unit) nested_bytes: usize,
    /// How much of the values of the variables a program reads as the
    /// command it runs (`npm_config_call`) has been read as scripts, in
    /// bytes, one for each (see [`read_from_variable`]).
    pub(in crate::unit) variable_bytes: usize,
    /// The bytes of words the brace lists and sequences in the line's
    /// commands have been spelled out into so far (see [`crate::brace`]).
    pub(crate) spelled_bytes: usize,
    /// How many words they were: a line may spell out about as many as
    /// words of its own length would be.
    pub(crate) spelled_words: usize,
    /// How many words and how many bytes of them the lists read as each
    /// element alone have made in the line.
    pub(crate) alone_words: usize,
    /// How many commands fish has been given in all, by the units of the
    /// line that give it more than one, nested ones too: each is read alone
    /// and with the rest.
    pub(in crate::unit) fish_codes: usize,
    /// How much work `find -exec` has been read to do, in all, counted in
    /// bytes built (each `{}` replaced by the place it stands for) and
    /// checked against `MAX_EXEC_WORK` in `find.rs`: the levels multiply, so
    /// a line must not make this grow without bound.
    pub(crate) find_work: usize,
    /// How many values an append may still look through (see
    /// [`SCANNED_PER_VALUE`]): each value noted adds that many.
    pub(in crate::unit) scan_credit: usize,
    /// How many readings with the values of variables the line has added.
    pub(crate) valued_readings: usize,
    /// How many words those readings (and the ones the guard stopped short
    /// of making) read again.
    pub(in crate::unit) valued_words: usize,
    /// How many bytes those readings copy.
    pub(in crate::unit) valued_bytes: usize,
    /// How many arguments default parameter values have given the cmdlets
    /// of the line, which is bounded (see [`crate::powershell::Defaults`]).
    pub(crate) defaults_given: usize,
}
