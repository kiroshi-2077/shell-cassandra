// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The directories against which shell commands and paths are statically resolved.

use std::path::PathBuf;
use std::sync::Arc;

/// Caller-supplied directories used to resolve relative paths, `~`, drive mounts,
/// and symbolic links purely by spelling without touching the filesystem.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Paths {
    /// Working directory: relative paths resolve from here.
    pub cwd: PathBuf,
    /// User's home directory (`~`).
    pub home: PathBuf,
    /// Workspace root folders.
    pub workspaces: Vec<PathBuf>,
    /// POSIX folders mounting Windows drives (`/mnt` on WSL, `/` in Git Bash, `/cygdrive` in Cygwin).
    pub drive_mounts: Vec<PathBuf>,
    /// Optional Windows home directory when analyzing WSL paths.
    pub windows_home: Option<PathBuf>,
    /// Caller-resolved symbolic links or junctions.
    pub links: Links,
}

/// A symbolic link or junction known to the caller, and its target when readable.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Link {
    /// Link location spelled like the workspace folders.
    pub path: PathBuf,
    /// Target path as stored on the link, or `None` when unreadable.
    pub target: Option<PathBuf>,
}

impl Link {
    /// A link at `path` pointing to `target`.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>, target: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            target: Some(target.into()),
        }
    }

    /// A link at `path` whose target could not be read.
    #[must_use]
    pub fn unknown(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            target: None,
        }
    }
}

/// Shared list of caller-resolved symbolic links.
#[derive(Debug, Clone, Default)]
pub struct Links {
    named: Arc<Vec<Link>>,
}

impl Links {
    /// The links in the order they were named.
    #[must_use]
    pub fn as_slice(&self) -> &[Link] {
        &self.named
    }

    /// Whether no link has been named.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.named.is_empty()
    }

    /// Number of named links.
    #[must_use]
    pub fn len(&self) -> usize {
        self.named.len()
    }
}

impl PartialEq for Links {
    fn eq(&self, other: &Self) -> bool {
        self.named == other.named
    }
}

impl Eq for Links {}

impl Paths {
    /// Build directories for a working directory, home directory, and workspace roots.
    #[must_use]
    pub fn new<W: Into<PathBuf>>(
        cwd: impl Into<PathBuf>,
        home: impl Into<PathBuf>,
        workspaces: impl IntoIterator<Item = W>,
    ) -> Self {
        Self {
            cwd: cwd.into(),
            home: home.into(),
            workspaces: workspaces.into_iter().map(Into::into).collect(),
            drive_mounts: Vec::new(),
            windows_home: None,
            links: Links::default(),
        }
    }

    /// Add POSIX folders mounting Windows drives (`/mnt`, `/`, `/cygdrive`).
    #[must_use]
    pub fn with_drive_mounts<M: Into<PathBuf>>(
        mut self,
        mounts: impl IntoIterator<Item = M>,
    ) -> Self {
        self.drive_mounts.extend(mounts.into_iter().map(Into::into));
        self
    }

    /// Normalized absolute POSIX mount folders declared in [`Self::drive_mounts`].
    pub fn drive_mount_folders(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.drive_mounts.iter().filter_map(|mount| {
            let parts = crate::resolve::folder_parts(&mount.to_string_lossy())?;
            Some(PathBuf::from(format!("/{}", parts.join("/"))))
        })
    }

    /// Set the Windows home directory (for WSL analysis).
    #[must_use]
    pub fn with_windows_home(mut self, home: impl Into<PathBuf>) -> Self {
        self.windows_home = Some(home.into());
        self
    }

    /// Add caller-resolved symbolic links.
    #[must_use]
    pub fn with_links(mut self, links: impl IntoIterator<Item = Link>) -> Self {
        Arc::make_mut(&mut self.links.named).extend(links);
        self
    }
}
