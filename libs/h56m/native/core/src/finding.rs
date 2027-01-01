use std::sync::Arc;

use h56m_filter::Confidence;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub rule: String,
    pub description: String,
    pub confidence: Confidence,
    pub path: String,
    pub line: usize,
    pub column: usize,
    pub end_line: usize,
    pub end_column: usize,
    pub excerpt: Arc<str>,
    pub secret: String,
    pub commit: Option<String>,
    pub encoded: bool,
}
