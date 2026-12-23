use serde::Deserialize;

#[derive(Deserialize, Debug)]
pub struct GeminiResp {
    pub candidates: Option<Vec<GeminiCandidate>>,
    #[serde(rename = "promptFeedback")]
    pub prompt_feedback: Option<serde_json::Value>,
    #[serde(rename = "usageMetadata")]
    pub usage_metadata: Option<GeminiUsage>,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GeminiUsage {
    pub prompt_token_count: Option<u64>,
    pub candidates_token_count: Option<u64>,
}

impl GeminiResp {
    pub(crate) fn record_usage(&self) {
        if let Some(usage) = &self.usage_metadata {
            super::usage::record(usage.prompt_token_count, usage.candidates_token_count);
        }
    }
}

#[cfg(test)]
mod usage_tests {
    use super::*;

    #[tokio::test]
    async fn gemini_response_records_transcription_usage() {
        let collector: super::super::usage::Collector = Default::default();
        super::super::usage::scope(Some(collector.clone()), "transcription", "google", "gemini", async {
            let response: GeminiResp = serde_json::from_str(r#"{"usageMetadata":{"promptTokenCount":17,"candidatesTokenCount":4}}"#).unwrap();
            response.record_usage();
        }).await;
        let records = collector.lock().unwrap();
        assert_eq!((records[0].stage.as_str(), records[0].input, records[0].output), ("transcription", Some(17), Some(4)));
    }
}

#[derive(Deserialize, Debug)]
pub struct GeminiCandidate {
    pub content: Option<GeminiContent>,
    #[serde(rename = "finishReason")]
    pub finish_reason: Option<String>,
}

#[derive(Deserialize, Debug)]
pub struct GeminiContent {
    pub parts: Vec<GeminiPart>,
}

#[derive(Deserialize, Debug)]
pub struct GeminiPart {
    pub text: Option<String>,
    #[serde(default)]
    pub thought: bool,
}

use serde::Serialize;

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GeminiTranscribeReq {
    pub contents: Vec<GeminiReqContent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation_config: Option<GeminiGenConfig>,
}

#[derive(Serialize, Debug)]
pub struct GeminiInteractionTranscribeReq {
    pub model: String,
    pub input: Vec<GeminiInteractionInput>,
}

#[derive(Serialize, Debug)]
#[serde(tag = "type")]
pub enum GeminiInteractionInput {
    #[serde(rename = "audio")]
    Audio {
        data: super::base64_audio::Base64Audio,
        mime_type: String,
    },
    #[serde(rename = "text")]
    Text { text: String },
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GeminiGenerateReq {
    pub contents: Vec<GeminiReqContent>,
    pub system_instruction: GeminiReqContent,
    pub generation_config: GeminiGenConfig,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GeminiReqContent {
    pub parts: Vec<GeminiReqPart>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GeminiReqPart {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inline_data: Option<GeminiInlineData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GeminiInlineData {
    pub mime_type: String,
    pub data: super::base64_audio::Base64Audio,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GeminiGenConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_config: Option<GeminiThinkingConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GeminiThinkingConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_budget: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<String>,
}
