use crate::prompt::{build_parse_user_prompt, build_repair_user_prompt, build_system_prompt};
use crate::{parse_ir_json_response, BoxFuture, LlmError, LlmProvider, ParseRequest, RepairRequest};
use nl_ir::NlModuleIr;
use reqwest::Client;
use serde_json::json;
use std::time::Duration;

pub struct OpenAiProvider {
    client: Client,
    endpoint: String,
    model: String,
    api_key: String,
    temperature: f32,
}

impl OpenAiProvider {
    pub fn new(
        endpoint: String,
        model: String,
        api_key: String,
        temperature: f32,
        timeout_secs: u64,
    ) -> Result<Self, LlmError> {
        let client = Client::builder()
            .timeout(Duration::from_secs(timeout_secs))
            .build()?;
        Ok(Self {
            client,
            endpoint,
            model,
            api_key,
            temperature,
        })
    }

    async fn call_chat(&self, system: String, user: String) -> Result<String, LlmError> {
        let url = format!("{}/chat/completions", self.endpoint);
        let body = json!({
            "model": self.model,
            "temperature": self.temperature,
            "seed": 42,
            "response_format": { "type": "json_object" },
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": user }
            ]
        });

        let resp = self
            .client
            .post(&url)
            .bearer_auth(&self.api_key)
            .json(&body)
            .send()
            .await?;

        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            return Err(LlmError::ApiStatus {
                status: status.as_u16(),
                body: text,
            });
        }

        let val: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| LlmError::InvalidJson {
                message: format!("failed to decode OpenAI envelope: {e}"),
                raw: text.clone(),
            })?;

        val.pointer("/choices/0/message/content")
            .and_then(|v| v.as_str())
            .map(ToString::to_string)
            .ok_or_else(|| LlmError::InvalidJson {
                message: "missing choices[0].message.content in OpenAI response".to_string(),
                raw: text,
            })
    }
}

impl LlmProvider for OpenAiProvider {
    fn name(&self) -> &str {
        "openai"
    }

    fn parse_to_ir<'a>(&'a self, req: &'a ParseRequest) -> BoxFuture<'a, Result<NlModuleIr, LlmError>> {
        Box::pin(async move {
            let content = self
                .call_chat(build_system_prompt(), build_parse_user_prompt(req))
                .await?;
            parse_ir_json_response(&content, &req.unit)
        })
    }

    fn repair_ir<'a>(&'a self, req: &'a RepairRequest) -> BoxFuture<'a, Result<NlModuleIr, LlmError>> {
        Box::pin(async move {
            let content = self
                .call_chat(build_system_prompt(), build_repair_user_prompt(req))
                .await?;
            parse_ir_json_response(&content, &req.unit)
        })
    }
}

pub struct GeminiProvider {
    client: Client,
    endpoint: String,
    model: String,
    api_key: String,
    temperature: f32,
}

impl GeminiProvider {
    pub fn new(
        endpoint: String,
        model: String,
        api_key: String,
        temperature: f32,
        timeout_secs: u64,
    ) -> Result<Self, LlmError> {
        let client = Client::builder()
            .timeout(Duration::from_secs(timeout_secs))
            .build()?;
        Ok(Self {
            client,
            endpoint,
            model,
            api_key,
            temperature,
        })
    }

    async fn call_generate(&self, system: String, user: String) -> Result<String, LlmError> {
        let url = format!(
            "{}/models/{}:generateContent?key={}",
            self.endpoint, self.model, self.api_key
        );
        let body = json!({
            "systemInstruction": {
                "parts": [{ "text": system }]
            },
            "contents": [{
                "role": "user",
                "parts": [{ "text": user }]
            }],
            "generationConfig": {
                "temperature": self.temperature,
                "responseMimeType": "application/json"
            }
        });

        let resp = self.client.post(&url).json(&body).send().await?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            return Err(LlmError::ApiStatus {
                status: status.as_u16(),
                body: text,
            });
        }

        let val: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| LlmError::InvalidJson {
                message: format!("failed to decode Gemini envelope: {e}"),
                raw: text.clone(),
            })?;

        val.pointer("/candidates/0/content/parts/0/text")
            .and_then(|v| v.as_str())
            .map(ToString::to_string)
            .ok_or_else(|| LlmError::InvalidJson {
                message: "missing candidates[0].content.parts[0].text in Gemini response"
                    .to_string(),
                raw: text,
            })
    }
}

impl LlmProvider for GeminiProvider {
    fn name(&self) -> &str {
        "gemini"
    }

    fn parse_to_ir<'a>(&'a self, req: &'a ParseRequest) -> BoxFuture<'a, Result<NlModuleIr, LlmError>> {
        Box::pin(async move {
            let content = self
                .call_generate(build_system_prompt(), build_parse_user_prompt(req))
                .await?;
            parse_ir_json_response(&content, &req.unit)
        })
    }

    fn repair_ir<'a>(&'a self, req: &'a RepairRequest) -> BoxFuture<'a, Result<NlModuleIr, LlmError>> {
        Box::pin(async move {
            let content = self
                .call_generate(build_system_prompt(), build_repair_user_prompt(req))
                .await?;
            parse_ir_json_response(&content, &req.unit)
        })
    }
}

pub struct OllamaProvider {
    client: Client,
    endpoint: String,
    model: String,
    temperature: f32,
}

impl OllamaProvider {
    pub fn new(
        endpoint: String,
        model: String,
        temperature: f32,
        timeout_secs: u64,
    ) -> Result<Self, LlmError> {
        let client = Client::builder()
            .timeout(Duration::from_secs(timeout_secs))
            .build()?;
        Ok(Self {
            client,
            endpoint,
            model,
            temperature,
        })
    }

    async fn call_chat(&self, system: String, user: String) -> Result<String, LlmError> {
        let url = format!("{}/api/chat", self.endpoint);
        let body = json!({
            "model": self.model,
            "stream": false,
            "format": "json",
            "options": {
                "temperature": self.temperature,
                "seed": 42
            },
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": user }
            ]
        });

        let resp = self.client.post(&url).json(&body).send().await?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            return Err(LlmError::ApiStatus {
                status: status.as_u16(),
                body: text,
            });
        }

        let val: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| LlmError::InvalidJson {
                message: format!("failed to decode Ollama envelope: {e}"),
                raw: text.clone(),
            })?;

        val.pointer("/message/content")
            .and_then(|v| v.as_str())
            .map(ToString::to_string)
            .ok_or_else(|| LlmError::InvalidJson {
                message: "missing message.content in Ollama response".to_string(),
                raw: text,
            })
    }
}

impl LlmProvider for OllamaProvider {
    fn name(&self) -> &str {
        "ollama"
    }

    fn parse_to_ir<'a>(&'a self, req: &'a ParseRequest) -> BoxFuture<'a, Result<NlModuleIr, LlmError>> {
        Box::pin(async move {
            let content = self
                .call_chat(build_system_prompt(), build_parse_user_prompt(req))
                .await?;
            parse_ir_json_response(&content, &req.unit)
        })
    }

    fn repair_ir<'a>(&'a self, req: &'a RepairRequest) -> BoxFuture<'a, Result<NlModuleIr, LlmError>> {
        Box::pin(async move {
            let content = self
                .call_chat(build_system_prompt(), build_repair_user_prompt(req))
                .await?;
            parse_ir_json_response(&content, &req.unit)
        })
    }
}
