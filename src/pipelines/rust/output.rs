use super::super::trunk_id_selector;
use crate::{
    common::{html_rewrite::Document, nonce_attr},
    config::{rt::RtcBuild, types::CrossOrigin},
    pipelines::rust::{RustAppType, sri::SriBuilder, wasm_bindgen::WasmBindgenFeatures},
};
use anyhow::bail;
use std::{collections::HashMap, sync::Arc};

/// The output of a cargo build pipeline.
pub struct RustAppOutput {
    /// The runtime build config.
    pub cfg: Arc<RtcBuild>,
    /// The ID of this pipeline.
    pub id: Option<usize>,
    /// The filename of the generated JS loader file written to the dist dir.
    pub js_output: String,
    /// The filename of the generated WASM file written to the dist dir.
    pub wasm_output: String,
    /// The size of the WASM file
    pub wasm_size: u64,
    /// Is this module main or a worker.
    pub r#type: RustAppType,
    /// The cross-origin setting for loading the resources
    pub cross_origin: CrossOrigin,
    /// The output digests for the sub-resources
    pub integrities: SriBuilder,
    /// Import functions exported from Rust into JavaScript
    pub import_bindings: bool,
    /// The name of the WASM bindings import
    pub import_bindings_name: Option<String>,
    /// Compression algorithm used for the WASM file
    pub compression_algorithm: Option<String>,
    /// The target of the initializer module
    pub initializer: Option<String>,
    /// The features supported by the version of wasm-bindgen used
    pub wasm_bindgen_features: WasmBindgenFeatures,
}

pub fn pattern_evaluate(template: &str, params: &HashMap<String, String>) -> String {
    let mut result = template.to_string();
    for (k, v) in params.iter() {
        let pattern = format!("{{{}}}", k.as_str());
        if let Some(file_path) = v.strip_prefix('@') {
            if let Ok(contents) = std::fs::read_to_string(file_path) {
                result = str::replace(result.as_str(), &pattern, contents.as_str());
            }
        } else {
            result = str::replace(result.as_str(), &pattern, v);
        }
    }
    result
}

/// Pick the first selector in `candidates` that matches an element in `dom`.
fn injection_target(
    dom: &Document,
    candidates: &[&'static str],
) -> anyhow::Result<Option<&'static str>> {
    for candidate in candidates {
        if dom.has_element(candidate)? {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

impl RustAppOutput {
    pub async fn finalize(self, dom: &mut Document) -> anyhow::Result<()> {
        if self.r#type == RustAppType::Worker {
            // Skip the script tag and preload links for workers, and remove the link tag only.
            // Workers are initialized and managed by the app itself at runtime.
            if let Some(id) = self.id {
                dom.remove(&trunk_id_selector(id))?;
            }
            return Ok(());
        }

        if !self.cfg.inject_scripts {
            // Configuration directed we do not inject any scripts.
            return Ok(());
        }

        let (base, js, wasm) = (&self.cfg.public_url, &self.js_output, &self.wasm_output);
        let (pattern_script, pattern_preload) =
            (&self.cfg.pattern_script, &self.cfg.pattern_preload);
        let mut params = self.cfg.pattern_params.clone();
        params.insert("base".to_owned(), base.to_string());
        params.insert("js".to_owned(), js.clone());
        params.insert("wasm".to_owned(), wasm.clone());
        params.insert("crossorigin".to_owned(), self.cross_origin.to_string());

        // Without a `<head>`, fall back to `<html>`, mirroring the autoreload
        // injection: the browser moves the preload links into the head or
        // body it creates. Appending to a missing `<head>` would silently
        // drop the preload and SRI links instead.
        let sri = self.integrities.clone().build();
        if pattern_preload.is_some() || !sri.integrities.is_empty() {
            match injection_target(dom, &["html head", "head", "html", "body"])? {
                Some(head) => {
                    if let Some(pattern) = pattern_preload {
                        dom.append_html(head, &pattern_evaluate(pattern, &params))?;
                    } else {
                        sri.inject(dom, head, base, self.cross_origin, &self.cfg.create_nonce)?;
                    }
                }
                None => {
                    tracing::warn!(
                        "document has neither a <head>, a <body>, nor an <html> element, the preload links were not injected"
                    );
                }
            }
        }

        let script = match pattern_script {
            Some(pattern) => pattern_evaluate(pattern, &params),
            None => self.default_initializer(base, js, wasm),
        };

        match self.id {
            Some(id) => dom.replace_with_html(&trunk_id_selector(id), &script)?,
            None => {
                // Without a `<body>`, fall back to `<html>` as well: the
                // browser puts the script into the body it creates.
                match injection_target(dom, &["html body", "body", "html", "head"])? {
                    Some(body) => dom.append_html(body, &script)?,
                    None => bail!(
                        r#"Document has neither a <link data-trunk rel="rust"/>, a <body>, a <head>, nor an <html> element. One of them must be present."#
                    ),
                }
            }
        }

        Ok(())
    }

    /// create the default initializer script section
    fn default_initializer(&self, base: &str, js: &str, wasm: &str) -> String {
        let (import, bind) = match self.import_bindings {
            true => (
                ", * as bindings",
                format!(
                    r#"
window.{bindings} = bindings;
"#,
                    bindings = self
                        .import_bindings_name
                        .as_deref()
                        .unwrap_or("wasmBindings")
                ),
            ),
            false => ("", String::new()),
        };

        let nonce = nonce_attr(&self.cfg.create_nonce);

        // the code to fire the `TrunkApplicationStarted` event
        let fire = r#"
dispatchEvent(new CustomEvent("TrunkApplicationStarted", {detail: {wasm}}));
"#;

        let fail = r#"dispatchEvent(new CustomEvent("TrunkApplicationStartupFailed", {detail: {error}}));"#;

        let compression = if let Some(algorithm) = &self.compression_algorithm {
            format!(
                r#"
const resp = await fetch('{base}{wasm}');
if (!resp.ok) {{
    throw new Error('Failed to fetch WASM module: ' + resp.statusText);
}}

const decompressStream = resp.body.pipeThrough(new DecompressionStream('{algorithm}'));
const wasmBytes = await new Response(decompressStream).arrayBuffer();
                "#
            )
        } else {
            String::new()
        };

        let init_with_object = self.wasm_bindgen_features.init_with_object;

        match &self.initializer {
            None => {
                format!(
                    r#"
<script type="module"{nonce}>
import init{import} from '{base}{js}';
{bind}
let wasm;
try {{
{compression}
    wasm = await init({init_arg});
}} catch (error) {{
    {fail}
    throw error;
}}

{fire}
</script>"#,
                    init_arg = {
                        let param = if self.compression_algorithm.is_some() {
                            "wasmBytes".to_string()
                        } else {
                            format!("'{base}{wasm}'")
                        };

                        if init_with_object {
                            format!("{{ module_or_path: {param} }}")
                        } else {
                            param
                        }
                    }
                )
            }
            Some(initializer) => format!(
                r#"
<script type="module"{nonce}>
{init}

import init{import} from '{base}{js}';
import initializer from '{base}{initializer}';
{bind}
let wasm;
try {{
    wasm = await __trunkInitializer(init, '{base}{wasm}', {size}, initializer(), {init_with_object}{algorithm});
}} catch (error) {{
    {fail}
    throw error;
}}

{fire}
</script>"#,
                init = include_str!("initializer.js"),
                size = self.wasm_size,
                algorithm = if let Some(algorithm) = &self.compression_algorithm {
                    format!(", '{algorithm}'")
                } else {
                    String::new()
                },
            ),
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::processing::integrity::IntegrityType;

    async fn finalize(html: &str) -> anyhow::Result<String> {
        let tmpdir = tempfile::tempdir().expect("must create temp directory");
        let mut cfg = RtcBuild::new_test(tmpdir.path())
            .await
            .expect("must create build config");
        cfg.pattern_preload = Some(r#"<link rel="preload" href="{base}{wasm}">"#.to_owned());
        let output = RustAppOutput {
            cfg: Arc::new(cfg),
            id: None,
            js_output: "app.js".to_owned(),
            wasm_output: "app_bg.wasm".to_owned(),
            wasm_size: 0,
            r#type: RustAppType::Main,
            cross_origin: CrossOrigin::Anonymous,
            integrities: SriBuilder::new(IntegrityType::None),
            import_bindings: false,
            import_bindings_name: None,
            compression_algorithm: None,
            initializer: None,
            wasm_bindgen_features: WasmBindgenFeatures {
                init_with_object: true,
            },
        };
        let mut doc = Document::new(html, Default::default()).expect("must parse HTML");
        output.finalize(&mut doc).await?;
        Ok(String::from_utf8(doc.into_inner()).expect("must be UTF-8"))
    }

    #[tokio::test]
    async fn preload_and_script_without_head_or_body_go_into_html() {
        let html = finalize("<html></html>").await.expect("must finalize");
        assert!(html.contains(r#"<link rel="preload""#), "{html}");
        assert!(html.contains("import init"), "{html}");
    }

    #[tokio::test]
    async fn preload_without_head_goes_into_html() {
        let html = finalize("<html><body></body></html>")
            .await
            .expect("must finalize");
        assert!(html.contains(r#"<link rel="preload""#), "{html}");
        assert!(html.contains("import init"), "{html}");
    }

    #[tokio::test]
    async fn script_without_body_goes_into_html() {
        let html = finalize("<html><head></head></html>")
            .await
            .expect("must finalize");
        assert!(html.contains(r#"<link rel="preload""#), "{html}");
        assert!(html.contains("import init"), "{html}");
    }

    #[tokio::test]
    async fn head_and_body_are_still_preferred() {
        let html = finalize("<html><head></head><body></body></html>")
            .await
            .expect("must finalize");
        assert!(html.contains("<head><link rel=\"preload\""), "{html}");
        assert!(html.contains("</script></body>"), "{html}");
    }

    #[tokio::test]
    async fn fragments_without_html_still_get_preload_and_script() {
        for html in ["<body></body>", "<head></head>"] {
            let html = finalize(html).await.expect("must finalize");
            assert!(html.contains(r#"<link rel="preload""#), "{html}");
            assert!(html.contains("import init"), "{html}");
        }
    }

    #[tokio::test]
    async fn document_without_any_target_element_errors() {
        assert!(finalize("<p>hello</p>").await.is_err());
    }
}
