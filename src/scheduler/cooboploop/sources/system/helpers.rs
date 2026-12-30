//! Helper functions for system-generated objective checks.
//!
//! Provides file scanning, pattern counting, and public item detection utilities.

use crate::deployment::paths::MAIN_DB_FILE_NAME;
use std::path::{Path, PathBuf};

/// Resolve the database path from multiple sources.
/// Inlined to avoid false positive clippy warnings.
pub fn resolve_db_path() -> PathBuf {
    // Priority 1: explicit environment variable
    if let Ok(env_path) = std::env::var("ROBOT_BRAIN_DB") {
        return PathBuf::from(env_path);
    }

    // Priority 2: derive from executable directory
    if let Ok(exe_path) = std::env::current_exe()
        && let Some(parent) = exe_path.parent()
    {
        return parent.join(MAIN_DB_FILE_NAME);
    }

    // Priority 3: working directory fallback
    PathBuf::from(MAIN_DB_FILE_NAME)
}

/// Recursively scan source files for pattern matches.
/// Returns (file_path, line_number, line_content, pattern_matched).
pub fn scan_source_files(dir: &PathBuf, patterns: &[&str]) -> Vec<(String, usize, String, String)> {
    let mut results = Vec::new();
    scan_dir_recursive(dir, patterns, &mut results);
    results.sort_by_key(|r| r.0.clone());
    results.dedup_by_key(|r| format!("{}_{}", r.0, r.1));
    results
}

fn scan_dir_recursive(
    dir: &PathBuf,
    patterns: &[&str],
    results: &mut Vec<(String, usize, String, String)>,
) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                scan_dir_recursive(&path, patterns, results);
            } else if path.extension().is_some_and(|ext| ext == "rs")
                && let Ok(content) = std::fs::read_to_string(&path)
            {
                let relative = path.strip_prefix("src").unwrap_or(&path);
                let file_path = relative.to_string_lossy().to_string();
                for (line_num, line) in content.lines().enumerate() {
                    let line_num = line_num + 1;
                    for pattern in patterns {
                        if line.contains(pattern) {
                            results.push((
                                file_path.clone(),
                                line_num,
                                line.to_string(),
                                pattern.to_string(),
                            ));
                        }
                    }
                }
            }
        }
    }
}

/// Count occurrences of a pattern in a file.
pub fn count_pattern_in_file(dir: &Path, file: &str, pattern: &str) -> usize {
    let path = dir.join(file);
    if let Ok(content) = std::fs::read_to_string(&path) {
        content.split(pattern).count().saturating_sub(1)
    } else {
        0
    }
}

/// Find public items without doc comments in source files.
pub fn find_public_items_without_docs(dir: &PathBuf) -> Vec<String> {
    let mut results = Vec::new();
    find_items_recursive(dir, &mut results);
    results
}

fn find_items_recursive(dir: &PathBuf, results: &mut Vec<String>) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                find_items_recursive(&path, results);
            } else if path.extension().is_some_and(|ext| ext == "rs")
                && let Ok(content) = std::fs::read_to_string(&path)
            {
                let relative = path.strip_prefix("src").unwrap_or(&path);
                let file_path = relative.to_string_lossy().to_string();
                let lines: Vec<&str> = content.lines().collect();
                let mut i = 0usize;
                while i < lines.len() {
                    let line = lines[i];
                    let trimmed = line.trim();
                    if (trimmed.starts_with("pub ")
                        || trimmed.starts_with("pub(fn|")
                        || trimmed.starts_with("pub struct")
                        || trimmed.starts_with("pub enum")
                        || trimmed.starts_with("pub trait")
                        || trimmed.starts_with("pub type"))
                        && !trimmed.starts_with("///")
                    {
                        // Check if previous non-blank line is a doc comment
                        let mut prev_is_doc = false;
                        let mut j = i;
                        while j > 0 {
                            j -= 1;
                            let prev = lines[j].trim();
                            if prev.is_empty() {
                                continue;
                            }
                            if prev.starts_with("///") {
                                prev_is_doc = true;
                            }
                            break;
                        }
                        if !prev_is_doc {
                            let item_name = trimmed
                                .split([':', ' ', '{'])
                                .find(|s| !s.is_empty())
                                .unwrap_or("");
                            results.push(format!("{file_path}:{}:pub {item_name}", i + 1));
                        }
                    }
                    i += 1;
                }
            }
        }
    }
}
