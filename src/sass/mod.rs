//! Compile Sass and SCSS files to CSS for Node.js.
//!
//! [`compile_sass_file`] reads an entry file, resolves imports from its
//! directory and any configured load paths, and returns CSS together with a
//! source map and the files referenced by that map.

use std::path::{Path, PathBuf};

use napi::bindgen_prelude::*;
use napi_derive::napi;
use sasso::{FsImporter, Options, OutputStyle, Syntax, compile_with_source_map};

#[napi(object, namespace = "sass")]
/// Options controlling Sass compilation and source-map generation.
pub struct SassCompileOptions {
    /// Output style: `"expanded"` (the default) or `"compressed"`.
    pub style: Option<String>,
    /// Additional directories searched for `@use` and `@import`, after the
    /// entry file's directory.
    pub load_paths: Option<Vec<String>>,
    /// Whether to parse the file as indented `.sass` syntax. When omitted,
    /// `.sass` files use indented syntax and other extensions use SCSS syntax.
    pub indented: Option<bool>,
    /// Whether to embed original source text in the source map's
    /// `sourcesContent`. Defaults to `true`.
    pub source_map_include_sources: Option<bool>,
    /// If set, append a `/*# sourceMappingURL=... */` comment to the CSS.
    pub source_map_url: Option<String>,
}

#[napi(object, namespace = "sass")]
/// The generated stylesheet, its source map, and its source files.
pub struct SassCompileResult {
    /// Compiled CSS, optionally including a source-map URL comment.
    pub css: String,
    /// Serialized Source Map v3 JSON, ready to write to a `.css.map` file.
    pub source_map: String,
    /// Sorted, deduplicated entry and imported file paths referenced by the
    /// source map.
    pub loaded_files: Vec<String>,
}

#[napi(namespace = "sass")]
/// Compile a Sass or SCSS file and produce CSS and a Source Map v3 document.
///
/// The entry file's parent directory is always searched for imports; paths in
/// [`SassCompileOptions::load_paths`] are searched afterward. If options are
/// omitted, compilation uses expanded CSS, infers syntax from the file
/// extension, and embeds source text in the source map.
///
/// # Errors
///
/// Returns an error if the entry path cannot be resolved or read, Sass
/// compilation fails, or the blocking compilation task cannot be joined.
pub async fn compile_sass_file(
    path: String,
    options: Option<SassCompileOptions>,
) -> Result<SassCompileResult> {
    tokio::task::spawn_blocking(move || {
        let entry_path = std::fs::canonicalize(&path)
            .map_err(|e| Error::from_reason(format!("Failed to resolve entry path: {e}")))?;

        let source = std::fs::read_to_string(&entry_path)
            .map_err(|e| Error::from_reason(format!("Failed to read entry file: {e}")))?;

        let opts_in = options.unwrap_or(SassCompileOptions {
            style: None,
            load_paths: None,
            indented: None,
            source_map_include_sources: None,
            source_map_url: None,
        });

        // Configure FsImporter with entry directory + custom loadPaths
        let mut search_paths: Vec<PathBuf> = Vec::new();
        if let Some(parent) = entry_path.parent() {
            search_paths.push(parent.to_path_buf());
        }
        if let Some(paths) = opts_in.load_paths {
            search_paths.extend(paths.into_iter().map(PathBuf::from));
        }
        let importer = FsImporter::new(search_paths);

        // Map options onto sasso::Options
        let entry_url = format!("file://{}", entry_path.display());
        let mut sasso_opts = Options::default()
            .with_importer(&importer)
            .with_url(&entry_url)
            .with_source_map_include_sources(opts_in.source_map_include_sources.unwrap_or(true));

        if let Some(style) = opts_in.style {
            if style == "compressed" {
                sasso_opts = sasso_opts.with_style(OutputStyle::Compressed);
            }
        }

        let is_indented = opts_in.indented.unwrap_or_else(|| {
            Path::new(&entry_path)
                .extension()
                .and_then(|ext| ext.to_str())
                == Some("sass")
        });
        if is_indented {
            sasso_opts = sasso_opts.with_syntax(Syntax::Sass);
        }

        // Compile CSS + Source Map v3
        let compiled = compile_with_source_map(&source, &sasso_opts)
            .map_err(|e| Error::from_reason(e.to_string()))?;

        let mut css = compiled.css;
        if let Some(map_url) = opts_in.source_map_url {
            css.push_str(&format!("\n/*# sourceMappingURL={map_url} */\n"));
        }

        // Collect the entry file and imported files that produced source-map entries.
        let mut loaded_files = vec![entry_path.to_string_lossy().into_owned()];
        loaded_files.extend(
            compiled
                .source_map
                .sources
                .iter()
                .filter(|source| Path::new(source).is_absolute())
                .cloned(),
        );
        loaded_files.sort();
        loaded_files.dedup();

        Ok(SassCompileResult {
            css,
            source_map: compiled.source_map.to_json(),
            loaded_files,
        })
    })
    .await
    .map_err(|e| Error::from_reason(format!("Task join error: {e}")))?
}

#[napi(namespace = "sass")]
/// Compile an in-memory Sass or SCSS source string to CSS and a source map.
///
/// Unlike [`compile_sass_file`], this function has no entry-file directory.
/// Imports are resolved only from [`SassCompileOptions::load_paths`], and the
/// source map identifies the input as `stdin`. The input uses SCSS syntax
/// unless [`SassCompileOptions::indented`] is `true`.
///
/// # Errors
///
/// Returns an error if Sass compilation fails or the blocking compilation
/// task cannot be joined.
pub async fn compile_sass_source(
    source: String,
    options: Option<SassCompileOptions>,
) -> Result<SassCompileResult> {
    tokio::task::spawn_blocking(move || {
        let opts_in = options.unwrap_or(SassCompileOptions {
            style: None,
            load_paths: None,
            indented: None,
            source_map_include_sources: None,
            source_map_url: None,
        });

        let search_paths = opts_in
            .load_paths
            .iter()
            .flatten()
            .map(PathBuf::from)
            .collect();
        let importer = FsImporter::new(search_paths);
        let mut sasso_opts = Options::default()
            .with_importer(&importer)
            .with_source_map_include_sources(opts_in.source_map_include_sources.unwrap_or(true));

        if let Some(style) = opts_in.style {
            if style == "compressed" {
                sasso_opts = sasso_opts.with_style(OutputStyle::Compressed);
            }
        }

        if opts_in.indented.unwrap_or(false) {
            sasso_opts = sasso_opts.with_syntax(Syntax::Sass);
        }

        let compiled = compile_with_source_map(&source, &sasso_opts)
            .map_err(|e| Error::from_reason(e.to_string()))?;

        let mut css = compiled.css;
        if let Some(map_url) = opts_in.source_map_url {
            css.push_str(&format!("\n/*# sourceMappingURL={map_url} */\n"));
        }

        let mut loaded_files: Vec<String> = compiled
            .source_map
            .sources
            .iter()
            .filter(|source| Path::new(source).is_absolute())
            .cloned()
            .collect();
        loaded_files.sort();
        loaded_files.dedup();

        Ok(SassCompileResult {
            css,
            source_map: compiled.source_map.to_json(),
            loaded_files,
        })
    })
    .await
    .map_err(|e| Error::from_reason(format!("Task join error: {e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_TEMP_DIR: AtomicUsize = AtomicUsize::new(0);

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            let id = NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("liquid-sass-test-{}-{id}", std::process::id()));
            std::fs::create_dir_all(&path).expect("create test directory");
            Self(path)
        }

        fn write(&self, name: &str, contents: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, contents).expect("write test Sass file");
            path
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).expect("remove test directory");
        }
    }

    fn compile(path: &Path, options: Option<SassCompileOptions>) -> SassCompileResult {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("create Tokio runtime")
            .block_on(compile_sass_file(
                path.to_string_lossy().into_owned(),
                options,
            ))
            .expect("compile Sass file")
    }

    fn compile_source(source: &str, options: Option<SassCompileOptions>) -> SassCompileResult {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("create Tokio runtime")
            .block_on(compile_sass_source(source.to_string(), options))
            .expect("compile Sass source")
    }

    fn default_options() -> SassCompileOptions {
        SassCompileOptions {
            style: None,
            load_paths: None,
            indented: None,
            source_map_include_sources: None,
            source_map_url: None,
        }
    }

    #[test]
    fn compiles_scss_and_includes_source_content_by_default() {
        let dir = TestDir::new();
        let entry = dir.write("main.scss", ".button { color: red; }\n");

        let result = compile(&entry, None);
        let source_map: serde_json::Value =
            serde_json::from_str(&result.source_map).expect("valid source map JSON");
        let canonical_entry = std::fs::canonicalize(entry).expect("canonicalize entry");

        assert!(result.css.contains(".button"));
        assert!(result.css.contains("color: red;"));
        assert!(
            source_map["sourcesContent"][0]
                .as_str()
                .is_some_and(|source| source.contains("color: red;"))
        );
        assert!(
            result
                .loaded_files
                .contains(&canonical_entry.to_string_lossy().into_owned())
        );
    }

    #[test]
    fn applies_compressed_style_and_source_map_url() {
        let dir = TestDir::new();
        let entry = dir.write("main.scss", ".button { color: red; }\n");
        let mut options = default_options();
        options.style = Some("compressed".to_string());
        options.source_map_url = Some("main.css.map".to_string());

        let result = compile(&entry, Some(options));

        assert!(result.css.contains(".button{color:red}"));
        assert!(
            result
                .css
                .ends_with("/*# sourceMappingURL=main.css.map */\n")
        );
    }

    #[test]
    fn resolves_imports_from_configured_load_paths() {
        let dir = TestDir::new();
        let load_path = dir.0.join("styles");
        std::fs::create_dir_all(&load_path).expect("create load path");
        let imported = load_path.join("_colors.scss");
        std::fs::write(&imported, "$primary: blue;\n").expect("write imported Sass file");
        let entry = dir.write(
            "main.scss",
            "@use \"colors\";\n.button { color: colors.$primary; }\n",
        );
        let mut options = default_options();
        options.load_paths = Some(vec![load_path.to_string_lossy().into_owned()]);

        let result = compile(&entry, Some(options));
        let canonical_import = std::fs::canonicalize(imported).expect("canonicalize import");

        assert!(result.css.contains("color: blue;"));
        assert!(
            result
                .loaded_files
                .contains(&canonical_import.to_string_lossy().into_owned())
        );
    }

    #[test]
    fn compiles_in_memory_scss_with_stdin_source_map() {
        let result = compile_source(".button { color: red; }\n", None);
        let source_map: serde_json::Value =
            serde_json::from_str(&result.source_map).expect("valid source map JSON");

        assert!(result.css.contains(".button"));
        assert!(result.css.contains("color: red;"));
        assert_eq!(source_map["sources"][0], "stdin");
        assert_eq!(source_map["sourcesContent"][0], ".button { color: red; }\n");
        assert!(result.loaded_files.is_empty());
    }

    #[test]
    fn compiles_in_memory_sass_and_resolves_configured_imports() {
        let dir = TestDir::new();
        let load_path = dir.0.join("styles");
        std::fs::create_dir_all(&load_path).expect("create load path");
        let imported = load_path.join("_colors.scss");
        std::fs::write(&imported, "$primary: blue;\n").expect("write imported Sass file");
        let mut options = default_options();
        options.indented = Some(true);
        options.load_paths = Some(vec![load_path.to_string_lossy().into_owned()]);

        let result = compile_source(
            "@use \"colors\"\n.button\n  color: colors.$primary\n",
            Some(options),
        );
        let canonical_import = std::fs::canonicalize(imported).expect("canonicalize import");

        assert!(result.css.contains("color: blue;"));
        assert!(
            result
                .loaded_files
                .contains(&canonical_import.to_string_lossy().into_owned())
        );
    }
}
