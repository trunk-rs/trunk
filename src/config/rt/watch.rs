use crate::config::{
    Configuration, Watch,
    rt::{BuildOptions, RtcBuild, RtcBuilder},
};
use anyhow::anyhow;
use globset::Glob;
use std::{
    ops::Deref,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

fn escape_literal(path: &str) -> String {
    let escaped = globset::escape(path);
    if cfg!(unix) {
        escaped.replace('\\', "\\\\")
    } else {
        escaped
    }
}

/// Splits a leading `.` or `..` path component off a glob pattern, so it can be resolved against
/// the literal base path instead of being part of the glob.
fn split_leading_dot_component(pattern: &str) -> Option<(&str, &str)> {
    for dots in ["..", "."] {
        let Some(tail) = pattern.strip_prefix(dots) else {
            continue;
        };
        let is_separator = |c: char| c == '/' || (cfg!(windows) && c == '\\');
        if !tail.starts_with(is_separator) {
            continue;
        }
        return Some((dots, tail.trim_start_matches(is_separator)));
    }
    None
}

fn escape_path(path: &Path) -> anyhow::Result<String> {
    let Some(path) = path.to_str() else {
        return Err(anyhow!("could not convert {:?} to str", path));
    };
    Ok(escape_literal(path))
}

/// Tracks the patterns added to a `globset::GlobSet`
/// so the matcher can be updated.
#[derive(Clone, Debug)]
pub struct GlobMatcher {
    patterns: Vec<Glob>,
    matcher: globset::GlobSet,
}

impl GlobMatcher {
    /// Create a new `GlobMatcher`.
    pub fn new() -> Self {
        Self {
            patterns: Vec::new(),
            matcher: globset::GlobSet::empty(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }

    pub fn from_patterns(patterns: &[String]) -> anyhow::Result<Self> {
        let mut matcher = Self::new();
        for pattern in patterns {
            matcher.add(Glob::new(pattern)?)?;
        }
        Ok(matcher)
    }

    /// Add a new pattern to the matcher.
    ///
    /// # Note
    /// This is somewhat expensive because it needs to recreate the matcher.
    pub fn add(&mut self, pattern: Glob) -> Result<(), globset::Error> {
        let mut matcher = globset::GlobSet::builder();
        for pattern in self.patterns.iter().cloned() {
            matcher.add(pattern);
        }
        matcher.add(pattern.clone());
        let matcher = matcher.build()?;

        self.patterns.push(pattern);
        self.matcher = matcher;
        Ok(())
    }

    pub fn add_path(&mut self, path: &Path) -> anyhow::Result<()> {
        let glob = Glob::new(&escape_path(path)?)?;
        self.add(glob)?;
        Ok(())
    }

    pub fn add_path_glob(&mut self, base: &Path, pattern: &str) -> anyhow::Result<()> {
        if Path::new(pattern).is_absolute() {
            self.add(Glob::new(pattern)?)?;
            return Ok(());
        }
        let mut prefix = base.to_path_buf();
        let mut rest = pattern;
        while let Some((component, tail)) = split_leading_dot_component(rest) {
            prefix.push(component);
            rest = tail;
        }
        let Some(prefix_str) = prefix.to_str() else {
            return Err(anyhow!("could not convert {:?} to str", prefix));
        };
        let joined = prefix.join(rest);
        let Some(joined) = joined.to_str() else {
            return Err(anyhow!("could not convert {:?} to str", joined));
        };
        let glob = match joined.strip_prefix(prefix_str) {
            Some(tail) => format!("{}{}", escape_literal(prefix_str), tail),
            None => joined.to_string(),
        };
        self.add(Glob::new(&glob)?)?;
        Ok(())
    }

    /// Returns true if any glob the set matches the path given.
    pub fn is_match(&self, path: impl AsRef<std::path::Path>) -> bool {
        self.matcher.is_match(path.as_ref())
    }
}

/// Runtime config for the watch system.
#[derive(Clone, Debug)]
pub struct RtcWatch {
    /// Runtime config for the build system.
    pub build: Arc<RtcBuild>,
    /// Paths to watch, defaults to the build target parent directory.
    pub paths: Vec<PathBuf>,
    /// Paths to ignore.
    pub ignored_paths: GlobMatcher,
    /// Polling mode for detecting changes if set to `Some(_)`.
    pub poll: Option<Duration>,
    /// Allow enabling a cooldown
    pub enable_cooldown: bool,
    /// Clear the screen before each run
    pub clear_screen: bool,
    /// No error reporting.
    pub no_error_reporting: bool,
}

impl Deref for RtcWatch {
    type Target = RtcBuild;

    fn deref(&self) -> &Self::Target {
        &self.build
    }
}

#[derive(Clone, Debug)]
pub struct WatchOptions {
    pub build: BuildOptions,
    /// Polling mode for detecting changes if set to `Some(_)`.
    pub poll: Option<Duration>,
    /// Allow enabling a cooldown
    pub enable_cooldown: bool,
    /// Clear the screen before each run
    pub clear_screen: bool,
    /// No error reporting.
    pub no_error_reporting: bool,
}

impl RtcWatch {
    /// Construct a new instance.
    pub(crate) fn new(config: Configuration, opts: WatchOptions) -> anyhow::Result<Self> {
        let WatchOptions {
            build: build_opts,
            poll,
            enable_cooldown,
            clear_screen,
            no_error_reporting,
        } = opts;

        let Watch { watch, ignore } = config.watch.clone();

        let build = RtcBuild::new(config, build_opts)?;

        tracing::debug!("Disable error reporting: {no_error_reporting}");

        // Take the canonical path of each of the specified watch targets.
        let mut paths = vec![];
        for path in watch {
            let path = build.working_directory.join(path);
            let canon_path = path.canonicalize().map_err(|_| {
                anyhow!(
                    "error taking the canonical path to the watch path: {:?}",
                    path
                )
            })?;
            paths.push(canon_path);
        }

        // If no watch paths were provided, then we default to the target HTML's parent dir.
        if paths.is_empty() {
            paths.push(build.target_parent.clone());
        }

        let mut ignored_paths = GlobMatcher::new();

        // Ensure the final dist dir is always ignored.
        ignored_paths.add_path(&build.final_dist)?;
        ignored_paths.add_path_glob(&build.final_dist, "**")?;

        let working_dir = build
            .working_directory
            .canonicalize()
            .map_err(|_| anyhow!("error taking the canonical path to the working directory"))?;
        for path in ignore {
            ignored_paths.add_path_glob(&working_dir, &path)?;
        }

        Ok(Self {
            build: Arc::new(build),
            paths,
            ignored_paths,
            poll,
            enable_cooldown,
            clear_screen,
            no_error_reporting,
        })
    }
}

impl RtcBuilder for RtcWatch {
    type Options = WatchOptions;

    async fn build(configuration: Configuration, options: Self::Options) -> anyhow::Result<Self> {
        Self::new(configuration, options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::rt::CoreOptions;

    fn watch_for(dir: &Path, ignore: &[&str]) -> anyhow::Result<RtcWatch> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join("index.html"), "<html></html>")?;
        let mut config = Configuration::default();
        config.watch.ignore = ignore.iter().map(|ignore| ignore.to_string()).collect();
        RtcWatch::new(
            config,
            WatchOptions {
                build: BuildOptions {
                    core: CoreOptions {
                        working_directory: dir.to_path_buf(),
                    },
                    inject_autoloader: false,
                },
                poll: None,
                enable_cooldown: false,
                clear_screen: false,
                no_error_reporting: false,
            },
        )
    }

    #[test]
    fn dist_is_ignored_when_project_path_has_brackets() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let watch = watch_for(&tmp.path().join("my[app]"), &[])?;
        let dist = &watch.build.final_dist;
        assert!(watch.ignored_paths.is_match(dist));
        assert!(watch.ignored_paths.is_match(dist.join("index.html")));
        assert!(watch.ignored_paths.is_match(dist.join("nested/app.wasm")));
        Ok(())
    }

    #[test]
    fn bracket_path_does_not_ignore_lookalike_directories() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let watch = watch_for(&tmp.path().join("my[app]"), &[])?;
        let lookalike = tmp.path().join("myp/dist/index.html");
        assert!(!watch.ignored_paths.is_match(lookalike));
        Ok(())
    }

    #[test]
    fn project_path_with_unclosed_brace_is_accepted() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let watch = watch_for(&tmp.path().join("my{app"), &[])?;
        assert!(
            watch
                .ignored_paths
                .is_match(watch.build.final_dist.join("index.html"))
        );
        Ok(())
    }

    #[test]
    fn ignore_patterns_stay_globs_under_special_project_path() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path().join("my[app]");
        let watch = watch_for(&dir, &["src/*.tmp", "cache"])?;
        let root = dir.canonicalize()?;
        assert!(watch.ignored_paths.is_match(root.join("src/a.tmp")));
        assert!(watch.ignored_paths.is_match(root.join("cache")));
        assert!(!watch.ignored_paths.is_match(root.join("src/a.rs")));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn backslash_in_project_path_is_literal() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let watch = watch_for(&tmp.path().join("my\\app"), &["cache/**"])?;
        let dist = &watch.build.final_dist;
        assert!(watch.ignored_paths.is_match(dist.join("index.html")));
        assert!(
            !watch
                .ignored_paths
                .is_match(tmp.path().join("myapp/dist/index.html"))
        );
        let root = tmp.path().join("my\\app").canonicalize()?;
        assert!(watch.ignored_paths.is_match(root.join("cache/a/b")));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn absolute_ignore_glob_keeps_pattern_syntax() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path().join("app[12]");
        let root = {
            std::fs::create_dir_all(&dir)?;
            dir.canonicalize()?
        };
        let pattern = format!("{}/cache/**", root.display());
        let watch = watch_for(&dir, &[pattern.as_str()])?;
        let sibling = tmp.path().join("app1/cache/generated.js");
        assert!(watch.ignored_paths.is_match(sibling));
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn verbatim_prefix_keeps_dot_normalisation() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let watch = watch_for(&tmp.path().join("app"), &[".\\cache\\**"])?;
        let root = tmp.path().join("app").canonicalize()?;
        assert!(
            watch
                .ignored_paths
                .is_match(root.join("cache").join("a.txt"))
        );
        Ok(())
    }

    #[test]
    fn leading_dot_components_are_split_off_the_pattern() {
        assert_eq!(
            split_leading_dot_component("../cache/**"),
            Some(("..", "cache/**"))
        );
        assert_eq!(
            split_leading_dot_component("./cache/**"),
            Some((".", "cache/**"))
        );
        assert_eq!(
            split_leading_dot_component(".//cache"),
            Some((".", "cache"))
        );
        assert_eq!(split_leading_dot_component(".hidden/**"), None);
        assert_eq!(split_leading_dot_component("..cache/**"), None);
        assert_eq!(split_leading_dot_component("cache/../x"), None);
    }

    #[cfg(windows)]
    #[test]
    fn parent_ignore_glob_keeps_literal_project_directories() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path().join("my[app]").join("project");
        let watch = watch_for(&dir, &["..\\cache\\**"])?;
        let root = dir.canonicalize()?;
        let parent = root.parent().expect("project has a parent");
        assert!(
            watch
                .ignored_paths
                .is_match(parent.join("cache").join("a.txt"))
        );
        assert!(
            !watch
                .ignored_paths
                .is_match(parent.join("src").join("a.txt"))
        );
        Ok(())
    }
}
