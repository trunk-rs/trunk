use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};

use crate::config::rt::RtcBuild;
use crate::pipelines::ATTR_HREF;
use crate::pipelines::copy_dir_test::link_dir;
use crate::pipelines::copy_file::*;

/// A fixture for setting up basic test config.
async fn setup_test_config() -> Result<(tempfile::TempDir, Arc<RtcBuild>, PathBuf)> {
    let tmpdir = tempfile::tempdir().context("error building tempdir for test")?;
    let cfg = Arc::new(RtcBuild::new_test(tmpdir.path()).await?);
    let asset_file = tmpdir.path().join("test_file");
    tokio::fs::write(&asset_file, b"abc123")
        .await
        .context("error writing test file contents")?;
    Ok((tmpdir, cfg, asset_file))
}

#[tokio::test]
async fn err_new_missing_href() -> Result<()> {
    // Assemble.
    let (tmpdir, cfg, _) = setup_test_config().await?;

    // Action.
    let res = CopyFile::new(cfg, Arc::new(tmpdir.keep()), Default::default(), 0).await;

    // Assert.
    anyhow::ensure!(
        res.is_err(),
        "unexpected success while constructing CopyFile pipeline, expected error on missing \
         `href` attr"
    );

    Ok(())
}

#[tokio::test]
async fn ok_new() -> Result<()> {
    // Assemble.
    let (tmpdir, cfg, _) = setup_test_config().await?;
    let mut attrs = HashMap::new();
    attrs.insert(ATTR_HREF.into(), "test_file".into());

    // Action.
    let res = CopyFile::new(cfg, Arc::new(tmpdir.keep()), attrs, 0).await;

    // Assert.
    anyhow::ensure!(
        res.is_ok(),
        "unexpected failure while constructing CopyFile pipeline"
    );

    Ok(())
}

#[tokio::test]
async fn ok_run_basic_copy() -> Result<()> {
    // Assemble.
    let (tmpdir, cfg, asset_file) = setup_test_config().await?;
    let copy_location = cfg.staging_dist.join("test_file");
    let mut attrs = HashMap::new();
    attrs.insert(ATTR_HREF.into(), "test_file".into());
    let cmd = CopyFile::new(cfg, Arc::new(tmpdir.keep()), attrs, 0)
        .await
        .context("error constructing CopyFile pipeline")?;

    // Action.
    let _out = cmd
        .spawn()
        .await
        .context("unexpected task join error from pipeline")?
        .context("unexpected pipeline error")?;

    // Assert.
    let orig = tokio::fs::read_to_string(asset_file)
        .await
        .context("error reading original file")?;
    let copied = tokio::fs::read_to_string(copy_location)
        .await
        .context("error reading original file")?;
    anyhow::ensure!(
        orig == copied,
        "unexpected content after copy, expected '{}' == '{}'",
        orig,
        copied
    );

    Ok(())
}

/// Run the pipeline for `href`.
async fn copy_href(cfg: Arc<RtcBuild>, html_dir: &Path, href: &str) -> Result<()> {
    let attrs = HashMap::from([
        (ATTR_HREF.into(), href.into()),
        ("data-target-path".into(), "assets".into()),
    ]);
    CopyFile::new(cfg, Arc::new(html_dir.into()), attrs, 0)
        .await?
        .spawn()
        .await??;
    Ok(())
}

#[tokio::test]
async fn ok_run_linked_dir() -> Result<()> {
    // Assemble.
    let (tmpdir, cfg, _) = setup_test_config().await?;
    let shared = tmpdir.path().join("shared");
    tokio::fs::create_dir_all(shared.join("nested")).await?;
    tokio::fs::write(shared.join("nested/file"), b"shared").await?;
    link_dir(&shared, &tmpdir.path().join("link"))?;

    for href in ["link", "link/"] {
        // Action.
        copy_href(cfg.clone(), tmpdir.path(), href).await?;

        // Assert.
        let copy = cfg.staging_dist.join("assets/shared");
        anyhow::ensure!(
            !copy.symlink_metadata()?.is_symlink(),
            "expected '{}' to be a copy, not a link",
            copy.display()
        );
        assert_eq!(
            tokio::fs::read_to_string(copy.join("nested/file")).await?,
            "shared"
        );
        tokio::fs::remove_dir_all(copy).await?;
    }

    Ok(())
}

#[tokio::test]
async fn err_run_link_to_parent_of_output() -> Result<()> {
    // Assemble.
    let (tmpdir, cfg, _) = setup_test_config().await?;
    link_dir(tmpdir.path(), &tmpdir.path().join("link"))?;

    // Action.
    let err = copy_href(cfg, tmpdir.path(), "link")
        .await
        .expect_err("a link to a parent of the output directory must be rejected");

    // Assert.
    let err = format!("{err:#}");
    anyhow::ensure!(err.contains("contains the output directory"), "{err}");

    Ok(())
}

#[tokio::test]
async fn err_run_linked_dir_with_cycle() -> Result<()> {
    // Assemble: `link` -> `shared`, `shared/back` -> `shared`.
    let (tmpdir, cfg, _) = setup_test_config().await?;
    let shared = tmpdir.path().join("shared");
    tokio::fs::create_dir(&shared).await?;
    link_dir(&shared, &shared.join("back"))?;
    link_dir(&shared, &tmpdir.path().join("link"))?;

    // Action.
    let err = copy_href(cfg, tmpdir.path(), "link")
        .await
        .expect_err("a link cycle must be rejected");

    // Assert.
    let err = format!("{err:#}");
    anyhow::ensure!(err.contains("contains the link itself"), "{err}");

    Ok(())
}
