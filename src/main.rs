use rmcp::{
    ServerHandler, ServiceExt,
    model::{ServerCapabilities, ServerInfo, Implementation, ToolsCapability},
    schemars, tool, tool_box,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const DEFAULT_MODEL: &str = "gemini-3.1-flash-image-preview";
const MAX_IMAGE_FILE_SIZE: u64 = 50 * 1024 * 1024;

// --- Gemini API types ---

#[derive(Serialize)]
struct GeminiRequest {
    contents: serde_json::Value,
    #[serde(rename = "generationConfig")]
    generation_config: GenerationConfig,
}

#[derive(Serialize)]
struct GenerationConfig {
    #[serde(rename = "responseModalities")]
    response_modalities: Vec<String>,
    #[serde(rename = "imageConfig", skip_serializing_if = "Option::is_none")]
    image_config: Option<ImageConfig>,
    #[serde(rename = "thinkingConfig", skip_serializing_if = "Option::is_none")]
    thinking_config: Option<ThinkingConfig>,
}

#[derive(Serialize)]
struct ImageConfig {
    #[serde(rename = "aspectRatio")]
    aspect_ratio: String,
    #[serde(rename = "imageSize")]
    image_size: String,
}

#[derive(Serialize)]
struct ThinkingConfig {
    #[serde(rename = "thinkingLevel")]
    thinking_level: String,
}

#[derive(Deserialize)]
struct GeminiResponse {
    candidates: Option<Vec<Candidate>>,
}

#[derive(Deserialize)]
struct Candidate {
    content: Option<Content>,
}

#[derive(Deserialize)]
struct Content {
    parts: Option<Vec<Part>>,
}

#[derive(Deserialize)]
struct Part {
    #[serde(rename = "inlineData")]
    inline_data: Option<InlineData>,
}

#[derive(Deserialize)]
struct InlineData {
    data: String,
    #[serde(rename = "mimeType")]
    mime_type: String,
}

// --- Tool parameter types ---

#[derive(Deserialize, schemars::JsonSchema)]
struct GenerateImageParams {
    /// Text prompt describing the image to create
    prompt: String,
    /// Aspect ratio (e.g. "1:1", "16:9", "9:16")
    #[serde(default = "default_aspect")]
    aspect_ratio: String,
    /// Image resolution: "1K", "2K", or "4K"
    #[serde(default = "default_resolution")]
    resolution: String,
    /// Thinking level: "minimal" or "high"
    #[serde(default = "default_thinking")]
    thinking: String,
    /// Number of images to generate (1-4)
    #[serde(default = "default_one")]
    number_of_images: u8,
    /// If false, return only file path (no base64)
    #[serde(default = "default_true")]
    return_inline_image: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct EditImageParams {
    /// Full file path to the image to edit
    image_path: String,
    /// Text describing modifications to make
    prompt: String,
    /// Optional paths to additional reference images
    reference_images: Option<Vec<String>>,
    /// Aspect ratio
    #[serde(default = "default_aspect")]
    aspect_ratio: String,
    /// Image resolution: "1K", "2K", or "4K"
    #[serde(default = "default_resolution")]
    resolution: String,
    /// Thinking level: "minimal" or "high"
    #[serde(default = "default_thinking")]
    thinking: String,
    /// If false, return only file path
    #[serde(default = "default_true")]
    return_inline_image: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ContinueEditingParams {
    /// Text describing modifications to the last image
    prompt: String,
    /// Optional paths to additional reference images
    reference_images: Option<Vec<String>>,
    /// Aspect ratio
    #[serde(default = "default_aspect")]
    aspect_ratio: String,
    /// Image resolution: "1K", "2K", or "4K"
    #[serde(default = "default_resolution")]
    resolution: String,
    /// Thinking level: "minimal" or "high"
    #[serde(default = "default_thinking")]
    thinking: String,
    /// If false, return only file path
    #[serde(default = "default_true")]
    return_inline_image: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct EmptyParams {}

fn default_aspect() -> String { "1:1".into() }
fn default_resolution() -> String { "1K".into() }
fn default_thinking() -> String { "minimal".into() }
fn default_one() -> u8 { 1 }
fn default_true() -> bool { true }

// --- Server ---

#[derive(Clone)]
struct NanoBanana2Mcp {
    client: reqwest::Client,
    api_key: String,
    model: String,
    output_dir: PathBuf,
    last_image: std::sync::Arc<Mutex<Option<String>>>,
}

impl NanoBanana2Mcp {
    fn new() -> Self {
        dotenvy::dotenv().ok();
        let api_key = std::env::var("GEMINI_API_KEY").expect("GEMINI_API_KEY must be set");
        let model = std::env::var("NANO_BANANA_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.into());
        let output_dir = std::env::var("NANO_BANANA_OUTPUT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::current_dir().unwrap().join("generated_imgs"));
        Self {
            client: reqwest::Client::new(),
            api_key,
            model,
            output_dir,
            last_image: std::sync::Arc::new(Mutex::new(None)),
        }
    }

    fn supports_thinking(&self) -> bool {
        self.model.contains("-image") && self.model.contains("gemini-3.")
    }

    async fn call_gemini(&self, contents: serde_json::Value, aspect_ratio: &str, resolution: &str, thinking: &str) -> Result<GeminiResponse, String> {
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent?key={}",
            self.model, self.api_key
        );

        let config = GenerationConfig {
            response_modalities: vec!["IMAGE".into()],
            image_config: Some(ImageConfig {
                aspect_ratio: aspect_ratio.into(),
                image_size: resolution.into(),
            }),
            thinking_config: if self.supports_thinking() {
                Some(ThinkingConfig { thinking_level: thinking.into() })
            } else {
                None
            },
        };

        let body = GeminiRequest { contents, generation_config: config };

        let resp = self.client.post(&url)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("Request failed: {e}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(format!("Gemini API error {status}: {text}"));
        }

        resp.json::<GeminiResponse>().await.map_err(|e| format!("Parse error: {e}"))
    }

    async fn save_image(&self, data: &str, mime_type: &str, prefix: &str, suffix: &str) -> Result<(String, usize), String> {
        tokio::fs::create_dir_all(&self.output_dir).await.map_err(|e| e.to_string())?;

        let ext = if mime_type == "image/jpeg" { ".jpg" } else { ".png" };
        let ts = chrono::Utc::now().format("%Y%m%dT%H%M%S");
        let id: String = (0..6).map(|_| rand::Rng::sample(&mut rand::thread_rng(), rand::distributions::Alphanumeric) as char).collect();
        let name = format!("{prefix}-{ts}-{id}{suffix}{ext}");
        let file_path = self.output_dir.join(&name);

        let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, data)
            .map_err(|e| format!("Base64 decode error: {e}"))?;
        let size = bytes.len();
        tokio::fs::write(&file_path, &bytes).await.map_err(|e| e.to_string())?;

        Ok((file_path.to_string_lossy().into(), size))
    }

    fn format_bytes(bytes: usize) -> String {
        if bytes < 1024 { format!("{bytes} B") }
        else if bytes < 1024 * 1024 { format!("{:.1} KB", bytes as f64 / 1024.0) }
        else { format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0)) }
    }

    async fn process_response(&self, response: GeminiResponse, prefix: &str, suffix: &str) -> Vec<(String, usize, String, String)> {
        let mut saved = Vec::new();
        if let Some(candidates) = response.candidates {
            for candidate in candidates {
                if let Some(content) = candidate.content {
                    if let Some(parts) = content.parts {
                        for part in parts {
                            if let Some(inline) = part.inline_data {
                                if let Ok((path, size)) = self.save_image(&inline.data, &inline.mime_type, prefix, suffix).await {
                                    saved.push((path, size, inline.data, inline.mime_type));
                                }
                            }
                        }
                    }
                }
            }
        }
        saved
    }

    fn validate_image_path(p: &str) -> Result<(), String> {
        let path = Path::new(p);
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !["png", "jpg", "jpeg", "webp"].contains(&ext) {
            return Err(format!("Invalid extension .{ext}. Allowed: .png, .jpg, .jpeg, .webp"));
        }
        let meta = std::fs::metadata(path).map_err(|_| format!("File not found: {p}"))?;
        if !meta.is_file() { return Err(format!("Not a file: {p}")); }
        if meta.len() > MAX_IMAGE_FILE_SIZE { return Err(format!("File too large ({} bytes)", meta.len())); }
        Ok(())
    }

    fn ext_to_mime(ext: &str) -> &'static str {
        match ext {
            "webp" => "image/webp",
            "png" => "image/png",
            _ => "image/jpeg",
        }
    }
}

#[tool(tool_box)]
impl NanoBanana2Mcp {
    #[tool(name = "generate_image", description = "Generate a NEW image from text prompt. Use this ONLY when creating a completely new image, not when modifying an existing one.")]
    async fn generate_image(&self, #[tool(aggr)] params: GenerateImageParams) -> String {
        let n = params.number_of_images.clamp(1, 4);
        let mut all_saved = Vec::new();

        for i in 0..n {
            let suffix = if n > 1 { format!("-{}", i + 1) } else { String::new() };
            let contents = serde_json::json!([{"parts": [{"text": &params.prompt}]}]);
            match self.call_gemini(contents, &params.aspect_ratio, &params.resolution, &params.thinking).await {
                Ok(resp) => {
                    let mut saved = self.process_response(resp, "generated", &suffix).await;
                    all_saved.append(&mut saved);
                }
                Err(e) => return e,
            }
        }

        if all_saved.is_empty() {
            return "No image was generated. Try rephrasing your prompt.".into();
        }

        *self.last_image.lock().unwrap() = Some(all_saved[0].0.clone());

        let mut result: Vec<String> = all_saved.iter()
            .map(|(p, s, _, _)| format!("{p} ({})", Self::format_bytes(*s)))
            .collect();
        result.push("Use continue_editing to refine.".into());
        result.join("\n")
    }

    #[tool(name = "edit_image", description = "Edit a SPECIFIC existing image file, optionally using additional reference images.")]
    async fn edit_image(&self, #[tool(aggr)] params: EditImageParams) -> String {
        let all_paths: Vec<&str> = std::iter::once(params.image_path.as_str())
            .chain(params.reference_images.as_deref().unwrap_or(&[]).iter().map(|s| s.as_str()))
            .collect();

        for p in &all_paths {
            if let Err(e) = Self::validate_image_path(p) { return e; }
        }

        let mut parts = Vec::new();
        for p in &all_paths {
            let data = match tokio::fs::read(p).await {
                Ok(d) => d,
                Err(e) => return format!("Failed to read {p}: {e}"),
            };
            let ext = Path::new(p).extension().and_then(|e| e.to_str()).unwrap_or("png");
            let mime = Self::ext_to_mime(ext);
            let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &data);
            parts.push(serde_json::json!({"inlineData": {"data": b64, "mimeType": mime}}));
        }
        parts.push(serde_json::json!({"text": &params.prompt}));

        let contents = serde_json::json!([{"parts": parts}]);
        match self.call_gemini(contents, &params.aspect_ratio, &params.resolution, &params.thinking).await {
            Ok(resp) => {
                let saved = self.process_response(resp, "edited", "").await;
                if saved.is_empty() {
                    return "No edited image was produced. Try a different prompt.".into();
                }
                *self.last_image.lock().unwrap() = Some(saved[0].0.clone());
                let mut result: Vec<String> = saved.iter()
                    .map(|(p, s, _, _)| format!("{p} ({})", Self::format_bytes(*s)))
                    .collect();
                result.push("Use continue_editing to refine.".into());
                result.join("\n")
            }
            Err(e) => e,
        }
    }

    #[tool(name = "continue_editing", description = "Continue editing the LAST image generated or edited in this session.")]
    async fn continue_editing(&self, #[tool(aggr)] params: ContinueEditingParams) -> String {
        let last = self.last_image.lock().unwrap().clone();
        match last {
            None => "No previous image in this session. Use generate_image or edit_image first.".into(),
            Some(image_path) => {
                let edit_params = EditImageParams {
                    image_path,
                    prompt: params.prompt,
                    reference_images: params.reference_images,
                    aspect_ratio: params.aspect_ratio,
                    resolution: params.resolution,
                    thinking: params.thinking,
                    return_inline_image: params.return_inline_image,
                };
                self.edit_image(edit_params).await
            }
        }
    }

    #[tool(name = "get_configuration_status", description = "Check if Gemini API key is configured and which model is active")]
    async fn get_configuration_status(&self, #[tool(aggr)] _params: EmptyParams) -> String {
        format!(
            "API key: configured\nModel: {}\nThinking support: {}\nOutput dir: {}",
            self.model,
            self.supports_thinking(),
            self.output_dir.display()
        )
    }

    #[tool(name = "get_last_image_info", description = "Get information about the last generated/edited image in this session")]
    async fn get_last_image_info(&self, #[tool(aggr)] _params: EmptyParams) -> String {
        let last = self.last_image.lock().unwrap().clone();
        match last {
            None => "No image generated in this session yet.".into(),
            Some(p) => {
                match tokio::fs::metadata(&p).await {
                    Ok(m) => format!("Last image: {p}\nSize: {}", Self::format_bytes(m.len() as usize)),
                    Err(_) => format!("Last image path: {p}\n(File may have been moved or deleted)"),
                }
            }
        }
    }
}

impl ServerHandler for NanoBanana2Mcp {
    tool_box!(@derive);

    fn get_info(&self) -> ServerInfo {
        ServerInfo {
            server_info: Implementation {
                name: "nano-banana-2-mcp-rs".into(),
                version: env!("CARGO_PKG_VERSION").into(),
            },
            capabilities: ServerCapabilities {
                tools: Some(ToolsCapability { list_changed: None }),
                ..Default::default()
            },
            instructions: Some("Gemini image generation MCP server. Use generate_image for new images, edit_image to modify existing ones, continue_editing to iterate on the last result.".into()),
            ..Default::default()
        }
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();

    let server = NanoBanana2Mcp::new();
    let transport = rmcp::transport::io::stdio();
    let service = server.serve(transport).await.unwrap();
    service.waiting().await.unwrap();
}
