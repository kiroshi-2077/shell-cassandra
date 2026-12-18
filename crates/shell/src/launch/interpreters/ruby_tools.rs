// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! Ruby script extraction.

use super::{options, own_args};
use crate::unit::Arg;

/// The script a Ruby invocation runs (`ruby bin/rake`) and the arguments after it.
pub(super) fn ruby_script<'a>(key: &str, args: &'a [Arg]) -> Option<(String, &'a [Arg])> {
    let read = options(key, own_args(key, args));
    let at = read.script.filter(|_| !read.searches)?;
    let name = args.get(at)?.known()?;
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    Some((name.to_ascii_lowercase(), args.get(at + 1..)?))
}
