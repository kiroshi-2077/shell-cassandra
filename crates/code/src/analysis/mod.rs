//! Shared static-analysis building blocks used across the language readers:
//! constant string tracking, name caching, literal interpretation, path
//! construction, file-op lowering, act sinks, and argument-list expansion.

pub(crate) mod constants;
pub(crate) mod fileop;
pub(crate) mod literals;
pub(crate) mod names;
pub(crate) mod paths;
pub(crate) mod sink;
pub(crate) mod tracked;
pub(crate) mod words;

pub(crate) use self::constants::{Collapsed, Constants, Expansion, Holds, MAX_ROUNDS, MAX_STRING};
pub(crate) use self::fileop::{apply_file_op, FileOp, PathArgs};
pub(crate) use self::literals::{
    environment, foreign_module, is_data_url, join, judged_variable, kill, loads, mark_environment,
    mode, writes,
};
pub(crate) use self::names::NameCache;
pub(crate) use self::paths::{named_path, path, read_path, shorten, Parts};
pub(crate) use self::sink::ActSink;
pub(crate) use self::tracked::{ReaderCore, TrackedReader};
pub(crate) use self::words::argument_lists;
