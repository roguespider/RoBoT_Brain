// /src/CoObOpLoop/inspection/code_checks.rs
// Code-level inspection targets: tests, source code quality, dependencies.

use super::{InspectionTarget, Inspector};

pub fn inspect_tests(inspector: &mut Inspector) {
    let root = match std::env::current_dir() {
        Ok(path) => path,
        Err(error) => {
            inspector.record_issue(
                InspectionTarget::Tests,
                "medium",
                format!(
                    "Cannot inspect current working directory for test infrastructure: {error}"
                ),
                "Restore access to the project root directory",
                None,
                None,
            );
            return;
        }
    };

    // Check if the primary test suite directory exists
    let test_suite_dir = root.join(".agents").join("scripts").join("test_suite2.1");
    if !test_suite_dir.exists() {
        inspector.record_issue(
            InspectionTarget::Tests,
            "high",
            "Primary test suite directory is missing: .agents/scripts/test_suite2.1/".to_string(),
            "Restore the test_suite2.1 project from version control",
            Some(test_suite_dir.to_string_lossy().to_string()),
            None,
        );
    }

    // Check if the test output file exists
    let test_output = root.join(".agents").join("scripts").join("test_output.txt");
    if !test_output.is_file() {
        inspector.record_issue(
            InspectionTarget::Tests,
            "medium",
            "Test output report is missing: .agents/scripts/test_output.txt".to_string(),
            "Run the quality gate to generate fresh test results",
            Some(test_output.to_string_lossy().to_string()),
            None,
        );
    }

    // Check for test files anywhere in the project tree
    let mut test_file_count = 0usize;
    fn count_test_files(dir: &std::path::Path, count: &mut usize) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    count_test_files(&path, count);
                } else if path.extension().is_some_and(|ext| ext == "rs")
                    && path
                        .file_stem()
                        .is_some_and(|name| name.to_string_lossy().starts_with("test"))
                {
                    *count += 1;
                }
            }
        }
    }
    count_test_files(&root, &mut test_file_count);
    if test_file_count == 0 {
        inspector.record_issue(
            InspectionTarget::Tests,
            "medium",
            "No test files matching 'test_*' pattern found in project tree".to_string(),
            "Add integration tests under .agents/scripts/test_suite2.1/",
            Some(root.to_string_lossy().to_string()),
            None,
        );
    }
}

pub fn inspect_source_code(inspector: &mut Inspector) {
    let root = match std::env::current_dir() {
        Ok(path) => path,
        Err(error) => {
            inspector.record_issue(
                InspectionTarget::SourceCode,
                "medium",
                format!("Cannot inspect current working directory for source code: {error}"),
                "Restore access to the project root directory",
                None,
                None,
            );
            return;
        }
    };

    let src_dir = root.join("src");
    if !src_dir.is_dir() {
        inspector.record_issue(
            InspectionTarget::SourceCode,
            "high",
            "Source directory does not exist: src/".to_string(),
            "Restore the src directory with valid Rust source files",
            Some(src_dir.to_string_lossy().to_string()),
            None,
        );
        return;
    }

    let mut large_files = Vec::new();
    let mut undocumented_public = Vec::new();

    fn walk_src(
        dir: &std::path::Path,
        large_files: &mut Vec<(String, usize)>,
        undocumented_public: &mut Vec<String>,
    ) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk_src(&path, large_files, undocumented_public);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    // Check file size for >1000 lines
                    if let Ok(metadata) = std::fs::metadata(&path) {
                        if !metadata.is_file() {
                            continue;
                        }
                        if let Ok(content) = std::fs::read_to_string(&path) {
                            let line_count = content.lines().count();
                            if line_count > 1000 {
                                large_files.push((path.to_string_lossy().to_string(), line_count));
                            }
                            // Check for public items without doc comments
                            for (line_idx, line) in content.lines().enumerate() {
                                let trimmed = line.trim();
                                if (trimmed.starts_with("pub fn ")
                                    || trimmed.starts_with("pub struct ")
                                    || trimmed.starts_with("pub enum ")
                                    || trimmed.starts_with("pub trait ")
                                    || trimmed.starts_with("pub use ")
                                    || trimmed.starts_with("pub const ")
                                    || trimmed.starts_with("pub static "))
                                    && !trimmed.starts_with("///")
                                {
                                    // Check if previous line is a doc comment
                                    if line_idx > 0
                                        && content.lines().nth(line_idx - 1).is_some_and(
                                            |prev_comment| !prev_comment.trim().starts_with("///"),
                                        )
                                    {
                                        undocumented_public
                                            .push(path.to_string_lossy().to_string());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    walk_src(&src_dir, &mut large_files, &mut undocumented_public);

    if !large_files.is_empty() {
        for (file, lines) in &large_files {
            inspector.record_issue(
                InspectionTarget::SourceCode,
                "medium",
                format!("Large source file detected ({lines} lines): {file}"),
                "Consider splitting into modules to improve maintainability",
                Some(file.clone()),
                None,
            );
        }
    }

    if !undocumented_public.is_empty() {
        for file in &undocumented_public {
            inspector.record_issue(
                InspectionTarget::SourceCode,
                "low",
                format!("Public item without documentation found in {file}"),
                "Add /// doc comments to all public items",
                Some(file.clone()),
                None,
            );
        }
    }

    // Check for files without any doc comments at the module level
    let files_without_module_docs: Vec<String> = {
        let mut result = Vec::new();
        fn check_module_docs(dir: &std::path::Path, result: &mut Vec<String>) {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        check_module_docs(&path, result);
                    } else if path.extension().is_some_and(|ext| ext == "rs")
                        && std::fs::read_to_string(&path)
                            .map(|content| {
                                let has_module_doc = content
                                    .lines()
                                    .take(30)
                                    .any(|l| l.trim().starts_with("///"));
                                !has_module_doc && !content.trim().is_empty()
                            })
                            .unwrap_or(false)
                    {
                        result.push(path.to_string_lossy().to_string());
                    }
                }
            }
        }
        check_module_docs(&src_dir, &mut result);
        result
    };

    if !files_without_module_docs.is_empty() {
        for file in &files_without_module_docs {
            inspector.record_issue(
                InspectionTarget::SourceCode,
                "low",
                format!("Source file lacks module-level doc comments: {file}"),
                "Add /// module documentation at the top of the file",
                Some(file.clone()),
                None,
            );
        }
    }
}

pub fn inspect_dependencies(inspector: &mut Inspector) {
    let root = match std::env::current_dir() {
        Ok(path) => path,
        Err(error) => {
            inspector.record_issue(
                InspectionTarget::Dependencies,
                "medium",
                format!("Cannot inspect current working directory for dependencies: {error}"),
                "Restore access to the project root directory",
                None,
                None,
            );
            return;
        }
    };

    let cargo_toml = root.join("Cargo.toml");
    if !cargo_toml.is_file() {
        inspector.record_issue(
            InspectionTarget::Dependencies,
            "high",
            "Cargo.toml is missing; cannot inspect dependencies".to_string(),
            "Restore the Cargo.toml with valid dependency declarations",
            Some(cargo_toml.to_string_lossy().to_string()),
            None,
        );
        return;
    }

    // Scan Cargo.toml for TODO/FIXME comments indicating pending dependency work
    if let Ok(cargo_content) = std::fs::read_to_string(&cargo_toml) {
        for (line_num, line) in cargo_content.lines().enumerate() {
            let upper = line.to_ascii_uppercase();
            if upper.contains("TODO") || upper.contains("FIXME") {
                inspector.record_issue(
                    InspectionTarget::Dependencies,
                    "medium",
                    format!("Pending dependency task in Cargo.toml line {line_num}: {line}"),
                    "Resolve TODO/FIXME comment or remove if no longer applicable",
                    Some(cargo_toml.to_string_lossy().to_string()),
                    Some((line_num + 1) as u32),
                );
            }
        }

        // Check for placeholder or placeholder-like dependency versions
        for (line_num, line) in cargo_content.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("version =")
                && (trimmed.contains(r#""0.0.0""#) || trimmed.contains(r#""0.0.1""#))
            {
                inspector.record_issue(
                    InspectionTarget::Dependencies,
                    "high",
                    format!(
                        "Placeholder version detected in Cargo.toml line {line_num}: {trimmed}"
                    ),
                    "Update to a proper semantic version or remove placeholder dependency",
                    Some(cargo_toml.to_string_lossy().to_string()),
                    Some((line_num + 1) as u32),
                );
            }
        }
    }

    // Check Cargo.toml for path dependencies that may be local stubs
    if let Ok(cargo_content) = std::fs::read_to_string(&cargo_toml) {
        let in_path_dep = cargo_content
            .lines()
            .any(|l| l.trim().starts_with("path ="));
        if in_path_dep {
            inspector.record_issue(
                InspectionTarget::Dependencies,
                "low",
                "Cargo.toml contains path dependencies; verify they resolve correctly".to_string(),
                "Ensure all path dependencies point to valid local crates",
                Some(cargo_toml.to_string_lossy().to_string()),
                None,
            );
        }
    }

    // Check if Cargo.lock exists (important for reproducible builds)
    let cargo_lock = root.join("Cargo.lock");
    if !cargo_lock.is_file() {
        inspector.record_issue(
            InspectionTarget::Dependencies,
            "high",
            "Cargo.lock is missing; dependencies are not pinned".to_string(),
            "Run 'cargo build' to generate a locked Cargo.lock file",
            Some(cargo_lock.to_string_lossy().to_string()),
            None,
        );
    } else if let Ok(metadata) = std::fs::metadata(&cargo_lock)
        && metadata.len() < 64
    {
        inspector.record_issue(
            InspectionTarget::Dependencies,
            "medium",
            "Cargo.lock appears unusually small (possibly corrupt or incomplete)".to_string(),
            "Run 'cargo generate-lockfile' to regenerate",
            Some(cargo_lock.to_string_lossy().to_string()),
            None,
        );
    }
}
