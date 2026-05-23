use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    Fast,
    Expert,
    Heavy,
}

impl Depth {
    pub fn model(self) -> &'static str {
        match self {
            Depth::Heavy => crate::config::MULTI_AGENT_MODEL,
            Depth::Fast | Depth::Expert => crate::config::DEFAULT_MODEL,
        }
    }
    pub fn effort(self) -> &'static str {
        match self {
            Depth::Fast => "low",
            Depth::Expert | Depth::Heavy => "high",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Sources {
    pub web: bool,
    pub x: bool,
}

const INSTRUCTIONS: &str = "You are a research assistant. Use web/X search to answer with up-to-date facts. Be concise. Reply in the same language as the user's question. Always cite sources.";

pub fn build_request(query: &str, depth: Depth, sources: &Sources) -> Value {
    let mut tools = Vec::new();
    if sources.web {
        tools.push(json!({"type": "web_search"}));
    }
    if sources.x {
        tools.push(json!({"type": "x_search"}));
    }
    json!({
        "model": depth.model(),
        "instructions": INSTRUCTIONS,
        "input": [{"role": "user", "content": query}],
        "tools": tools,
        "reasoning": {"effort": depth.effort()},
        "stream": false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expert_uses_grok43_high_effort_both_sources() {
        let req = build_request("hi", Depth::Expert, &Sources { web: true, x: true });
        assert_eq!(req["model"], "grok-4.3");
        assert_eq!(req["reasoning"]["effort"], "high");
        let tools = req["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0]["type"], "web_search");
        assert_eq!(tools[1]["type"], "x_search");
        assert_eq!(req["input"][0]["content"], "hi");
        assert_eq!(req["stream"], false);
    }

    #[test]
    fn fast_uses_low_effort() {
        let req = build_request("q", Depth::Fast, &Sources { web: true, x: false });
        assert_eq!(req["model"], "grok-4.3");
        assert_eq!(req["reasoning"]["effort"], "low");
        let tools = req["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["type"], "web_search");
    }

    #[test]
    fn heavy_uses_multi_agent_model() {
        let req = build_request("q", Depth::Heavy, &Sources { web: false, x: true });
        assert_eq!(req["model"], "grok-4.20-multi-agent-0309");
        assert_eq!(req["reasoning"]["effort"], "high");
        let tools = req["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["type"], "x_search");
    }
}
