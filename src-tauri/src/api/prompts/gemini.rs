use crate::api::gemini_types::{GeminiGenConfig, GeminiThinkingConfig};

use super::{is_gemini_25_model, is_gemini_3_model};

/// Models for which the generateContent request below has an explicit,
/// supported dictation policy. Gemini 3.x and Helium have no full thinking-off switch:
/// eligible models must receive `thinkingLevel: "minimal"`. Gemini 2.5 Flash
/// and Flash-Lite accept `thinkingBudget: 0`.
pub fn gemini_generation_reasoning_supported(model: &str) -> bool {
    let normalized = model.trim().to_ascii_lowercase();
    if normalized == "gemini-helium" {
        return true;
    }
    if is_gemini_3_model(&normalized) {
        return gemini_3_minimal_supported(&normalized);
    }
    is_gemini_25_model(&normalized)
        && normalized.contains("gemini-2.5-flash")
        && !normalized.contains("gemini-2.5-pro")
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
    let uses_thinking_level = normalized == "gemini-helium" || is_gemini_3_model(&normalized);
    let thinking_config = if uses_thinking_level {
        Some(GeminiThinkingConfig {
            thinking_budget: None,
            thinking_level: Some("minimal".to_string()),
        })
    } else if is_gemini_25_model(&normalized) {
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

fn gemini_3_minimal_supported(model: &str) -> bool {
    model.contains("gemini-3.5-flash-lite") || model.contains("gemini-3.5-flash")
}
