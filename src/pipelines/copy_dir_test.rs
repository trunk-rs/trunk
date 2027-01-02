use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};

use crate::config::rt::RtcBuild;
use crate::pipelines::ATTR_HREF;
use crate::pipelines::copy_dir::*;

/// A fixture for setting up basic test config.
async fn setup_test_config() -> Result<(tempfile::TempDir, Arc<RtcBuild>, PathBuf)> {
    let tmpdir = tempfile::tempdir().context("error building tempdir for test")?;
    let cfg = Arc::new(RtcBuild::new_test(tmpdir.path()).await?);
    let asset_dir = tmpdir.path().join("test_dir");
    tokio::fs::create_dir_all(&asset_dir)
        .await
        .context("error creating test dir")?;
    let asset_file = asset_dir.join("test_file");
    tokio::fs::write(&asset_file, b"abc123")
        .await
        .context("error writing test file contents")?;
    Ok((tmpdir, cfg, asset_dir))
}

#[tokio::test]
async fn err_new_missing_href() -> Result<()> {
    // Assemble.
    let (tmpdir, cfg, _) = setup_test_config().await?;

    // Action.
    let res = CopyDir::new(cfg, Arc::new(tmpdir.keep()), Default::default(), 0).await;

    // Assert.
    anyhow::ensure!(
        res.is_err(),
        "unexpected success while constructing CopyDir pipeline, expected error on missing `href` \
         attr"
    );

    Ok(())
}

#[tokio::test]
async fn ok_new() -> Result<()> {
    // Assemble.
    let (tmpdir, cfg, _) = setup_test_config().await?;
    let mut attrs = HashMap::new();
    attrs.insert(ATTR_HREF.into(), "test_dir".into());

    // Action.
    let res = CopyDir::new(cfg, Arc::new(tmpdir.keep()), attrs, 0).await;

    // Assert.
    anyhow::ensure!(
        res.is_ok(),
        "unexpected failure while constructing CopyDir pipeline"
    );

    Ok(())
}

#[tokio::test]
async fn ok_run_basic_copy() -> Result<()> {
    // Assemble.
    let (tmpdir, cfg, asset_dir) = setup_test_config().await?;
    let copy_location_dir = cfg.staging_dist.join("test_dir");
    let mut attrs = HashMap::new();
    attrs.insert(ATTR_HREF.into(), "test_dir".into());
    let cmd = CopyDir::new(cfg, Arc::new(tmpdir.keep()), attrs, 0)
        .await
        .context("error constructing CopyDir pipeline")?;

    // Action.
    let _out = cmd
        .spawn()
        .await
        .context("unexpected task join error from pipeline")?
        .context("unexpected pipeline error")?;

    // Assert.
    let orig_file = tokio::fs::read_to_string(asset_dir.join("test_file"))
        .await
        .context("error reading original file")?;
    let copied_file = tokio::fs::read_to_string(copy_location_dir.join("test_file"))
        .await
        .context("error reading copied file")?;
    anyhow::ensure!(
        copy_location_dir.is_dir(),
        "expected '{}' to be a directory",
        copy_location_dir.display(),
    );
    anyhow::ensure!(
        orig_file == copied_file,
        "unexpected content after copy, expected '{}' == '{}'",
        orig_file,
        copied_file
    );

    Ok(())
}

#[tokio::test]
async fn ok_run_target_path_copy() -> Result<()> {
    // Assemble.
    let (tmpdir, cfg, asset_dir) = setup_test_config().await?;
    let copy_location_dir = cfg.staging_dist.join("not-test_dir");
    let mut attrs = HashMap::new();
    attrs.insert(ATTR_HREF.into(), "test_dir".into());
    attrs.insert("data-target-path".into(), "not-test_dir".into());
    let cmd = CopyDir::new(cfg, Arc::new(tmpdir.keep()), attrs, 0)
        .await
        .context("error constructing CopyDir pipeline")?;

    // Action.
    let _out = cmd
        .spawn()
        .await
        .context("unexpected task join error from pipeline")?
        .context("unexpected pipeline error")?;

    // Assert.
    let orig_file = tokio::fs::read_to_string(asset_dir.join("test_file"))
        .await
        .context("error reading original file")?;
    let copied_file = tokio::fs::read_to_string(copy_location_dir.join("test_file"))
        .await
        .context("error reading copied file")?;
    anyhow::ensure!(
        copy_location_dir.is_dir(),
        "expected '{}' to be a directory",
        copy_location_dir.display(),
    );
    anyhow::ensure!(
        orig_file == copied_file,
        "unexpected content after copy, expected '{}' == '{}'",
        orig_file,
        copied_file
    );

    Ok(())
}

/// Create a link to a directory: a junction on Windows, as symlinks need extra privileges there.
pub(crate) fn link_dir(target: &Path, link: &Path) -> Result<()> {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link)?;
    #[cfg(windows)]
    {
        let output = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([link, target])
            .output()?;
        anyhow::ensure!(output.status.success(), "mklink failed: {output:?}");
    }
    Ok(())
}

/// Run the pipeline for `test_dir`.
async fn copy_test_dir(cfg: Arc<RtcBuild>, html_dir: &Path) -> Result<()> {
    let attrs = HashMap::from([(ATTR_HREF.into(), "test_dir".into())]);
    CopyDir::new(cfg, Arc::new(html_dir.into()), attrs, 0)
        .await?
        .spawn()
        .await??;
    Ok(())
}

#[tokio::test]
async fn ok_run_follows_linked_dirs() -> Result<()> {
    // Assemble.
    let (tmpdir, cfg, asset_dir) = setup_test_config().await?;
    let shared = tmpdir.path().join("shared");
    tokio::fs::create_dir_all(shared.join("nested")).await?;
    tokio::fs::write(shared.join("nested/file"), b"shared").await?;
    // Two links to the same directory are not a cycle.
    link_dir(&shared, &asset_dir.join("first"))?;
    link_dir(&shared, &asset_dir.join("second"))?;

    // Action.
    copy_test_dir(cfg.clone(), tmpdir.path()).await?;

    // Assert.
    let out = cfg.staging_dist.join("test_dir");
    for name in ["first", "second"] {
        let copy = out.join(name);
        anyhow::ensure!(
            !copy.symlink_metadata()?.is_symlink(),
            "expected '{}' to be a copy, not a link",
            copy.display()
        );
        assert_eq!(
            tokio::fs::read_to_string(copy.join("nested/file")).await?,
            "shared"
        );
    }
    assert_eq!(
        tokio::fs::read_to_string(out.join("test_file")).await?,
        "abc123"
    );

    Ok(())
}

#[tokio::test]
async fn err_run_link_cycle() -> Result<()> {
    // Assemble: `test_dir/link` -> `other`, `other/back` -> `test_dir`.
    let (tmpdir, cfg, asset_dir) = setup_test_config().await?;
    let other = tmpdir.path().join("other");
    tokio::fs::create_dir(&other).await?;
    link_dir(&other, &asset_dir.join("link"))?;
    link_dir(&asset_dir, &other.join("back"))?;

    // Action.
    let err = copy_test_dir(cfg, tmpdir.path())
        .await
        .expect_err("a link cycle must be rejected");

    // Assert.
    let err = format!("{err:#}");
    anyhow::ensure!(err.contains("contains the link itself"), "{err}");

    Ok(())
}

#[tokio::test]
async fn err_run_link_to_output() -> Result<()> {
    // Assemble.
    let (tmpdir, cfg, asset_dir) = setup_test_config().await?;
    link_dir(&cfg.staging_dist, &asset_dir.join("link"))?;

    // Action.
    let err = copy_test_dir(cfg, tmpdir.path())
        .await
        .expect_err("a link to the output directory must be rejected");

    // Assert.
    let err = format!("{err:#}");
    anyhow::ensure!(err.contains("or the output directory"), "{err}");

    Ok(())
}
