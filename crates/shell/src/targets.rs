//! Path resolution and sentinel decoding for [`crate::ops`].
//!
//! Reuses [`ShellResolver`] and [`crate::effect::folder_read`] so built-in
//! operations and external rule engines resolve `cd` directories, `~`, globs,
//! Windows/POSIX spellings, and internal `FOUND`/`WHOLE` markers identically.

use std::path::PathBuf;

use crate::path::{self, ShellResolver};
use crate::unit::Arg;
use crate::{ArgView, PathNormalizer, Shell, TargetPath};

/// How a target path should be interpreted when resolving.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct TargetMode {
    /// Whether the operation applies recursively to a directory or pattern.
    pub(crate) recursive: bool,
    /// Whether a recursive traversal follows symbolic links.
    pub(crate) follows_links: bool,
}

/// Result of resolving one argument against [`ShellResolver`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ResolvedTarget {
    /// A concrete, glob, tree, or dynamic filesystem target.
    File(TargetPath),
    /// A null device or shell session drive (`/dev/null`, `NUL`, `$null`, `Env:`, `Variable:`).
    NonFile,
}

/// Convert an internal [`Arg`] into a public [`ArgView`].
#[must_use]
pub(crate) fn arg_to_view(arg: &Arg) -> ArgView {
    match arg {
        Arg::Known(text) => ArgView::Known(path::without_literal(text).to_string()),
        Arg::Unknown(text) => ArgView::Unknown(text.clone()),
        Arg::Template { source, .. } => ArgView::Template(source.to_string()),
        Arg::Input => ArgView::Input,
        Arg::Null => ArgView::Null,
    }
}

/// Convert a public [`ArgView`] back into an internal [`Arg`] for resolution.
#[must_use]
fn view_to_arg(view: &ArgView) -> Arg {
    match view {
        ArgView::Known(text) => Arg::Known(text.clone()),
        ArgView::Unknown(text) => Arg::Unknown(text.clone()),
        ArgView::Template(source) => Arg::Template {
            text: source.clone(),
            source: Box::from(source.as_str()),
            runs: false,
        },
        ArgView::Input => Arg::Input,
        ArgView::Null => Arg::Null,
    }
}

/// Resolve `arg` written from `dir` under `shell` into a normalized [`ResolvedTarget`].
///
/// Decodes internal `FOUND` / `WHOLE` markers from `find`, `patch`, and listing
/// pipelines into [`TargetPath::Tree`] so internal sentinel characters never leak
/// into public paths.
pub(crate) fn resolve_target(
    resolver: &ShellResolver,
    dir: Option<&Arg>,
    arg: &Arg,
    shell: Shell,
    mode: TargetMode,
) -> ResolvedTarget {
    // A PowerShell argument given to `-LiteralPath`: its wildcard characters
    // are part of the name (`Remove-Item -LiteralPath 'myFile[1].txt'`).
    let literal_arg;
    let (arg, literal) = match arg {
        Arg::Known(text) if path::is_literal(text) => {
            literal_arg = Arg::Known(path::without_literal(text).to_string());
            (&literal_arg, true)
        }
        other => (other, false),
    };
    if resolver.is_non_file(dir, arg, shell) {
        return ResolvedTarget::NonFile;
    }

    let cwd = effective_cwd(resolver, dir, shell);
    let joined = path::within(dir, arg, shell);
    let Some(text) = joined.known() else {
        return ResolvedTarget::File(TargetPath::Dynamic {
            raw: arg.text().to_string(),
            cwd,
        });
    };

    // Keep a remote relative cd in the dynamic spelling. Otherwise redirects
    // in different directories share the same target and no source unit.
    if resolver.needs_remote_base(text) {
        return ResolvedTarget::File(TargetPath::Dynamic {
            raw: sentinel_folder(text).unwrap_or(text).to_string(),
            cwd,
        });
    }

    // A literal path is opened as written: no wildcard is expanded.
    if literal {
        return match resolver.opened(text, shell) {
            Some(resolved) if mode.recursive => ResolvedTarget::File(TargetPath::Tree {
                root: resolved,
                follows_links: mode.follows_links,
            }),
            Some(resolved) => ResolvedTarget::File(TargetPath::Exact(resolved)),
            None => ResolvedTarget::File(TargetPath::Dynamic {
                raw: arg.text().to_string(),
                cwd,
            }),
        };
    }

    // Decode internal `WHOLE` / `FOUND` sentinel markers into clean `Tree` roots.
    if let Some(folder) = sentinel_folder(text) {
        return match resolver.opened(folder, shell) {
            Some(root) => ResolvedTarget::File(TargetPath::Tree {
                root,
                follows_links: mode.follows_links,
            }),
            None => ResolvedTarget::File(TargetPath::Dynamic {
                raw: strip_sentinel(arg.text()),
                cwd,
            }),
        };
    }

    if path::brace_list(text) {
        return ResolvedTarget::File(TargetPath::Dynamic {
            raw: arg.text().to_string(),
            cwd,
        });
    }

    let (folder_str, pattern) = crate::effect::folder_read(text, shell);
    if let Some(pattern) = pattern {
        return match resolver.opened(&folder_str, shell) {
            Some(base) => ResolvedTarget::File(TargetPath::Glob {
                base,
                pattern,
                recursive: mode.recursive,
            }),
            None => ResolvedTarget::File(TargetPath::Dynamic {
                raw: arg.text().to_string(),
                cwd,
            }),
        };
    }

    match resolver.opened(text, shell) {
        Some(resolved) if mode.recursive => ResolvedTarget::File(TargetPath::Tree {
            root: resolved,
            follows_links: mode.follows_links,
        }),
        Some(resolved) => ResolvedTarget::File(TargetPath::Exact(resolved)),
        None => ResolvedTarget::File(TargetPath::Dynamic {
            raw: arg.text().to_string(),
            cwd,
        }),
    }
}

/// Extract the underlying folder when `text` carries an internal `WHOLE` or `FOUND` marker.
pub(crate) fn sentinel_folder(text: &str) -> Option<&str> {
    path::marked_folder(text, path::WHOLE).or_else(|| path::marked_folder(text, path::FOUND))
}

/// Remove internal sentinel characters from raw display text if present.
fn strip_sentinel(raw: &str) -> String {
    if let Some(folder) = sentinel_folder(raw) {
        folder.to_string()
    } else {
        raw.replace(path::FOUND, "").replace(path::WHOLE, "")
    }
}

/// Compute the absolute working directory for a unit running from `dir`.
fn effective_cwd(resolver: &ShellResolver, dir: Option<&Arg>, shell: Shell) -> Option<PathBuf> {
    match dir {
        None => resolver.absolute(".", shell),
        Some(Arg::Known(text)) => resolver.absolute(text, shell),
        Some(_) => None,
    }
}

/// Adapter exposing [`ShellResolver`] through the public [`PathNormalizer`] trait.
pub(crate) struct ResolverNormalizer<'a> {
    resolver: &'a ShellResolver,
}

impl<'a> ResolverNormalizer<'a> {
    pub(crate) fn new(resolver: &'a ShellResolver) -> Self {
        Self { resolver }
    }
}

impl PathNormalizer for ResolverNormalizer<'_> {
    fn resolve(
        &self,
        dir: Option<&ArgView>,
        arg: &ArgView,
        shell: Shell,
        recursive: bool,
    ) -> Option<TargetPath> {
        let dir_arg = dir.map(view_to_arg);
        let internal = view_to_arg(arg);
        let mode = TargetMode {
            recursive,
            follows_links: false,
        };
        match resolve_target(self.resolver, dir_arg.as_ref(), &internal, shell, mode) {
            ResolvedTarget::File(target) => Some(target),
            ResolvedTarget::NonFile => None,
        }
    }
}
