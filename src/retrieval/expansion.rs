//! Query expansion per Architecture Chapter 16.
//! Expands queries with synonyms, related terms, and alternate phrasings.

/// Simple query expansion: returns the query, its lowercase form, and each word.
pub fn expand_query_simple(query: &str) -> Vec<String> {
    let mut expanded = Vec::new();
    expanded.push(query.to_string());
    expanded.push(query.to_lowercase());
    for word in query.split_whitespace() {
        expanded.push(word.to_string());
    }
    expanded
}
