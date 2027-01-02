use crate::api::gemini_types::{GeminiGenConfig, GeminiThinkingConfig};

/// Models for which the generateContent request below has an explicit,
/// supported dictation policy. Gemini 3.x and Helium have no full thinking-off switch:
/// eligible models must receive `thinkingLevel: "minimal"`. Gemini 2.5 Flash
/// and Flash-Lite accept `thinkingBudget: 0`.
pub fn gemini_generation_reasoning_supported(model: &str) -> bool {
    let normalized = model.trim().to_ascii_lowercase();
    if normalized.contains("gemini-3") {
        return normalized.contains("gemini-3.5-flash");
    }
    normalized == "gemini-helium"
        || (normalized.contains("gemini-2.5-flash") && !normalized.contains("gemini-2.5-pro"))
}

pub fn ensure_gemini_generation_model(model: &str) -> anyhow::Result<()> {
    if gemini_generation_reasoning_supported(model) {
        Ok(())
    } else {
        anyhow::bail!(
            "Google model '{model}' cannot satisfy Verenu's dictation reasoning policy; Gemini cleanup requires support for minimal thinking or a zero thinking budget."
        )
    }
}

pub fn gemini_generation_config(model: &str, max_output_tokens: u32) -> GeminiGenConfig {
    let normalized = model.trim().to_ascii_lowercase();
    let uses_thinking_level = normalized == "gemini-helium" || normalized.contains("gemini-3");
    let thinking_config = if uses_thinking_level {
        Some(GeminiThinkingConfig {
            thinking_budget: None,
            thinking_level: Some("minimal".to_string()),
        })
    } else if normalized.contains("2.5") {
        Some(GeminiThinkingConfig {
            thinking_budget: Some(0),
            thinking_level: None,
        })
    } else {
        None
    };

    GeminiGenConfig {
        thinking_config,
        max_output_tokens: Some(max_output_tokens),
        temperature: (!uses_thinking_level).then_some(0.0),
    }
}
