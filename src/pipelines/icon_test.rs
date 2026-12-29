use std::{collections::HashMap, sync::Arc};

use anyhow::{Context, Result};

use crate::{
    config::{rt::RtcBuild, types::Minify},
    pipelines::{ATTR_HREF, ATTR_NO_MINIFY, Attrs, icon::Icon},
};

/// A black 1x1 PNG, stored as uncompressed 8-bit RGBA, so that there is something to optimize.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\
      \0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\
      \0\0\0\x10IDATx\x01\x01\x05\0\xfa\xff\0\0\0\0\xff\x01\x04\x01\0y~^1\
      \0\0\0\0IEND\xaeB`\x82";

/// Run the icon pipeline on `icon.png` with minification enabled, returning the content in the
/// dist dir.
async fn minified(content: &[u8], mut attrs: Attrs) -> Result<Vec<u8>> {
    let tmpdir = tempfile::tempdir().context("error building tempdir for test")?;
    let mut cfg = RtcBuild::new_test(tmpdir.path()).await?;
    cfg.minify = Minify::Always;
    cfg.filehash = false;
    let result = cfg.staging_dist.join("icon.png");

    tokio::fs::write(tmpdir.path().join("icon.png"), content).await?;
    attrs.insert(ATTR_HREF.into(), "icon.png".into());

    Icon::new(
        Arc::new(cfg),
        Arc::new(tmpdir.path().to_path_buf()),
        attrs,
        0,
    )
    .await?
    .spawn()
    .await??;

    Ok(tokio::fs::read(result).await?)
}

#[tokio::test]
async fn png_is_optimized() -> Result<()> {
    let result = minified(PNG, HashMap::new()).await?;

    assert!(result.starts_with(b"\x89PNG"));
    assert!(
        result.len() < PNG.len(),
        "expected less than {} bytes, got {}",
        PNG.len(),
        result.len()
    );
    Ok(())
}

#[tokio::test]
async fn png_with_no_minify_is_kept() -> Result<()> {
    let attrs = HashMap::from([(ATTR_NO_MINIFY.into(), "".into())]);

    assert_eq!(minified(PNG, attrs).await?, PNG);
    Ok(())
}

/// A file which cannot be optimized must not fail the build.
#[tokio::test]
async fn invalid_png_is_kept() -> Result<()> {
    assert_eq!(minified(b"not a png", HashMap::new()).await?, b"not a png");
    Ok(())
}
