// Minimal Config stub — satisfies #[cfg(test)] imports in translate/pipeline.rs.
// Full Config will be implemented in a later task.
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default)]
pub struct Config {
    pub reasoning_model: Option<String>,
    pub completion_model: Option<String>,
    pub model_map: BTreeMap<String, String>,
    pub system_prompt_ignore_terms: Vec<String>,
}
