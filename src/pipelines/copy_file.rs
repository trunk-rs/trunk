//! Copy-file asset pipeline.

use crate::{
    common::{copy_dir_recursive, html_rewrite::Document, target_path},
    config::rt::RtcBuild,
    pipelines::{
        ATTR_HREF, AssetFile, AssetFileType, Attrs, TrunkAssetPipelineOutput, data_target_path,
    },
};
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::fs;
use tokio::task::JoinHandle;

/// A CopyFile asset pipeline.
pub struct CopyFile {
    /// The ID of this pipeline's source HTML element.
    id: usize,
    /// Runtime build config.
    cfg: Arc<RtcBuild>,
    /// The asset file being processed.
    asset: AssetFile,
    /// Whether the `href` is a link to a directory.
    linked_dir: bool,
    /// Optional target path inside the dist dir.
    target_path: Option<PathBuf>,
}

impl CopyFile {
    pub const TYPE_COPY_FILE: &'static str = "copy-file";

    pub async fn new(
        cfg: Arc<RtcBuild>,
        html_dir: Arc<PathBuf>,
        attrs: Attrs,
        id: usize,
    ) -> Result<Self> {
        // Build the path to the target asset.
        let href_attr = attrs.get(ATTR_HREF).context(
            r#"required attr `href` missing for <link data-trunk rel="copy-file" .../> element"#,
        )?;
        let path = PathBuf::from(href_attr.as_ref());
        let linked_dir = is_linked_dir(&html_dir.join(&path)).await;
        let asset = AssetFile::new(&html_dir, path).await?;

        let target_path = data_target_path(&attrs)?;

        Ok(Self {
            id,
            cfg,
            asset,
            linked_dir,
            target_path,
        })
    }

    /// Spawn the pipeline for this asset type.
    #[tracing::instrument(level = "trace", skip(self))]
    pub fn spawn(self) -> JoinHandle<Result<TrunkAssetPipelineOutput>> {
        tokio::spawn(self.run())
    }

    /// Run this pipeline.
    #[tracing::instrument(level = "trace", skip(self))]
    async fn run(self) -> Result<TrunkAssetPipelineOutput> {
        let rel_path = crate::common::strip_prefix(&self.asset.path);
        tracing::debug!(path = ?rel_path, "copying file");

        let dir_out =
            target_path(&self.cfg.staging_dist, self.target_path.as_deref(), None).await?;

        if self.linked_dir {
            let dir_out = dir_out.join(&self.asset.file_name);
            copy_dir_recursive(self.asset.path.clone(), dir_out).await?;
        } else {
            let _ = self
                .asset
                .copy(
                    &self.cfg.staging_dist,
                    &dir_out,
                    false,
                    false,
                    AssetFileType::Other,
                )
                .await?;
        }
        tracing::debug!(path = ?rel_path, "finished copying file");

        Ok(TrunkAssetPipelineOutput::CopyFile(CopyFileOutput(self.id)))
    }
}

/// Check if the path is a link to a directory.
async fn is_linked_dir(path: &Path) -> bool {
    // With a trailing slash, the metadata would be the one of the target. `components` drops it.
    let link = path.components().as_path();
    fs::symlink_metadata(link)
        .await
        .is_ok_and(|metadata| metadata.is_symlink())
        && fs::metadata(link)
            .await
            .is_ok_and(|metadata| metadata.is_dir())
}

/// The output of a CopyFile build pipeline.
pub struct CopyFileOutput(usize);

impl CopyFileOutput {
    pub async fn finalize(self, dom: &mut Document) -> Result<()> {
        dom.remove(&super::trunk_id_selector(self.0))
    }
}
