use rmcp::{
    ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{
        CallToolResult, ContentBlock, Implementation, ProtocolVersion, ServerCapabilities,
        ServerInfo,
    },
    schemars, tool, tool_handler, tool_router,
    transport::{
        stdio,
        streamable_http_server::{
            StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
        },
    },
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tokio_util::sync::CancellationToken;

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

fn default_aspect() -> String {
    "1:1".into()
}
fn default_resolution() -> String {
    "1K".into()
}
fn default_thinking() -> String {
    "minimal".into()
}
fn default_one() -> u8 {
    1
}
fn default_true() -> bool {
    true
}

// --- Server ---

#[derive(Clone)]
struct NanoBanana2Mcp {
    client: reqwest::Client,
    api_key: Option<String>,
    model: String,
    output_dir: PathBuf,
    last_image: std::sync::Arc<Mutex<Option<String>>>,
    tool_router: ToolRouter<Self>,
}

impl NanoBanana2Mcp {
    fn new() -> Self {
        dotenvy::dotenv().ok();
        let api_key = std::env::var("GEMINI_API_KEY")
            .ok()
            .filter(|key| !key.trim().is_empty());
        let model = std::env::var("NANO_BANANA_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.into());
        let output_dir = std::env::var("NANO_BANANA_OUTPUT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::current_dir().unwrap().join("generated_imgs"));
        Self::from_config(api_key, model, output_dir)
    }

    fn from_config(api_key: Option<String>, model: String, output_dir: PathBuf) -> Self {
        Self {
            client: reqwest::Client::new(),
            api_key,
            model,
            output_dir,
            last_image: std::sync::Arc::new(Mutex::new(None)),
            tool_router: Self::tool_router(),
        }
    }

    fn supports_thinking(&self) -> bool {
        self.model.contains("-image") && self.model.contains("gemini-3.")
    }

    async fn call_gemini(
        &self,
        contents: serde_json::Value,
        aspect_ratio: &str,
        resolution: &str,
        thinking: &str,
    ) -> Result<GeminiResponse, String> {
        let api_key = self
            .api_key
            .as_deref()
            .ok_or_else(|| "GEMINI_API_KEY is not configured".to_string())?;
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent?key={}",
            self.model, api_key
        );

        let config = GenerationConfig {
            response_modalities: vec!["IMAGE".into()],
            image_config: Some(ImageConfig {
                aspect_ratio: aspect_ratio.into(),
                image_size: resolution.into(),
            }),
            thinking_config: if self.supports_thinking() {
                Some(ThinkingConfig {
                    thinking_level: thinking.into(),
                })
            } else {
                None
            },
        };

        let body = GeminiRequest {
            contents,
            generation_config: config,
        };

        let resp = self
            .client
            .post(&url)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("Request failed: {e}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(format!("Gemini API error {status}: {text}"));
        }

        resp.json::<GeminiResponse>()
            .await
            .map_err(|e| format!("Parse error: {e}"))
    }

    async fn save_image(
        &self,
        data: &str,
        mime_type: &str,
        prefix: &str,
        suffix: &str,
    ) -> Result<(String, usize), String> {
        tokio::fs::create_dir_all(&self.output_dir)
            .await
            .map_err(|e| e.to_string())?;

        let ext = if mime_type == "image/jpeg" {
            ".jpg"
        } else {
            ".png"
        };
        let ts = chrono::Utc::now().format("%Y%m%dT%H%M%S");
        let id: String = (0..6)
            .map(|_| {
                rand::Rng::sample(&mut rand::thread_rng(), rand::distributions::Alphanumeric)
                    as char
            })
            .collect();
        let name = format!("{prefix}-{ts}-{id}{suffix}{ext}");
        let file_path = self.output_dir.join(&name);

        let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, data)
            .map_err(|e| format!("Base64 decode error: {e}"))?;
        let size = bytes.len();
        tokio::fs::write(&file_path, &bytes)
            .await
            .map_err(|e| e.to_string())?;

        Ok((file_path.to_string_lossy().into(), size))
    }

    fn format_bytes(bytes: usize) -> String {
        if bytes < 1024 {
            format!("{bytes} B")
        } else if bytes < 1024 * 1024 {
            format!("{:.1} KB", bytes as f64 / 1024.0)
        } else {
            format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
        }
    }

    fn tool_error(message: impl Into<String>) -> CallToolResult {
        CallToolResult::error(vec![ContentBlock::text(message.into())])
    }

    fn image_result(
        saved: &[(String, usize, String, String)],
        return_inline_image: bool,
    ) -> CallToolResult {
        let summary = saved
            .iter()
            .map(|(path, size, _, _)| format!("{path} ({})", Self::format_bytes(*size)))
            .chain(std::iter::once("Use continue_editing to refine.".into()))
            .collect::<Vec<_>>()
            .join("\n");
        let mut content = vec![ContentBlock::text(summary)];
        if return_inline_image {
            content.extend(
                saved
                    .iter()
                    .map(|(_, _, data, mime)| ContentBlock::image(data, mime)),
            );
        }
        CallToolResult::success(content)
    }

    async fn process_response(
        &self,
        response: GeminiResponse,
        prefix: &str,
        suffix: &str,
    ) -> Vec<(String, usize, String, String)> {
        let mut saved = Vec::new();
        if let Some(candidates) = response.candidates {
            for candidate in candidates {
                if let Some(content) = candidate.content
                    && let Some(parts) = content.parts
                {
                    for part in parts {
                        if let Some(inline) = part.inline_data
                            && let Ok((path, size)) = self
                                .save_image(&inline.data, &inline.mime_type, prefix, suffix)
                                .await
                        {
                            saved.push((path, size, inline.data, inline.mime_type));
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
            return Err(format!(
                "Invalid extension .{ext}. Allowed: .png, .jpg, .jpeg, .webp"
            ));
        }
        let meta = std::fs::metadata(path).map_err(|_| format!("File not found: {p}"))?;
        if !meta.is_file() {
            return Err(format!("Not a file: {p}"));
        }
        if meta.len() > MAX_IMAGE_FILE_SIZE {
            return Err(format!("File too large ({} bytes)", meta.len()));
        }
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

#[tool_router]
impl NanoBanana2Mcp {
    #[tool(
        name = "generate_image",
        description = "Generate a NEW image from text prompt. Use this ONLY when creating a completely new image, not when modifying an existing one."
    )]
    async fn generate_image(
        &self,
        Parameters(params): Parameters<GenerateImageParams>,
    ) -> CallToolResult {
        let n = params.number_of_images.clamp(1, 4);
        let mut all_saved = Vec::new();

        for i in 0..n {
            let suffix = if n > 1 {
                format!("-{}", i + 1)
            } else {
                String::new()
            };
            let contents = serde_json::json!([{"parts": [{"text": &params.prompt}]}]);
            match self
                .call_gemini(
                    contents,
                    &params.aspect_ratio,
                    &params.resolution,
                    &params.thinking,
                )
                .await
            {
                Ok(resp) => {
                    let mut saved = self.process_response(resp, "generated", &suffix).await;
                    all_saved.append(&mut saved);
                }
                Err(e) => return Self::tool_error(e),
            }
        }

        if all_saved.is_empty() {
            return Self::tool_error("No image was generated. Try rephrasing your prompt.");
        }

        *self.last_image.lock().unwrap() = Some(all_saved[0].0.clone());
        Self::image_result(&all_saved, params.return_inline_image)
    }

    #[tool(
        name = "edit_image",
        description = "Edit a SPECIFIC existing image file, optionally using additional reference images."
    )]
    async fn edit_image(&self, Parameters(params): Parameters<EditImageParams>) -> CallToolResult {
        let all_paths: Vec<&str> = std::iter::once(params.image_path.as_str())
            .chain(
                params
                    .reference_images
                    .as_deref()
                    .unwrap_or(&[])
                    .iter()
                    .map(|s| s.as_str()),
            )
            .collect();

        for p in &all_paths {
            if let Err(e) = Self::validate_image_path(p) {
                return Self::tool_error(e);
            }
        }

        let mut parts = Vec::new();
        for p in &all_paths {
            let data = match tokio::fs::read(p).await {
                Ok(d) => d,
                Err(e) => return Self::tool_error(format!("Failed to read {p}: {e}")),
            };
            let ext = Path::new(p)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("png");
            let mime = Self::ext_to_mime(ext);
            let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &data);
            parts.push(serde_json::json!({"inlineData": {"data": b64, "mimeType": mime}}));
        }
        parts.push(serde_json::json!({"text": &params.prompt}));

        let contents = serde_json::json!([{"parts": parts}]);
        match self
            .call_gemini(
                contents,
                &params.aspect_ratio,
                &params.resolution,
                &params.thinking,
            )
            .await
        {
            Ok(resp) => {
                let saved = self.process_response(resp, "edited", "").await;
                if saved.is_empty() {
                    return Self::tool_error(
                        "No edited image was produced. Try a different prompt.",
                    );
                }
                *self.last_image.lock().unwrap() = Some(saved[0].0.clone());
                Self::image_result(&saved, params.return_inline_image)
            }
            Err(e) => Self::tool_error(e),
        }
    }

    #[tool(
        name = "continue_editing",
        description = "Continue editing the LAST image generated or edited in this session."
    )]
    async fn continue_editing(
        &self,
        Parameters(params): Parameters<ContinueEditingParams>,
    ) -> CallToolResult {
        let last = self.last_image.lock().unwrap().clone();
        match last {
            None => Self::tool_error(
                "No previous image in this session. Use generate_image or edit_image first.",
            ),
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
                self.edit_image(Parameters(edit_params)).await
            }
        }
    }

    #[tool(
        name = "get_configuration_status",
        description = "Check if Gemini API key is configured and which model is active"
    )]
    async fn get_configuration_status(
        &self,
        Parameters(_params): Parameters<EmptyParams>,
    ) -> String {
        format!(
            "API key: {}\nModel: {}\nThinking support: {}\nOutput dir: {}",
            if self.api_key.is_some() {
                "configured"
            } else {
                "not configured"
            },
            self.model,
            self.supports_thinking(),
            self.output_dir.display()
        )
    }

    #[tool(
        name = "get_last_image_info",
        description = "Get information about the last generated/edited image in this session"
    )]
    async fn get_last_image_info(&self, Parameters(_params): Parameters<EmptyParams>) -> String {
        let last = self.last_image.lock().unwrap().clone();
        match last {
            None => "No image generated in this session yet.".into(),
            Some(p) => match tokio::fs::metadata(&p).await {
                Ok(m) => format!(
                    "Last image: {p}\nSize: {}",
                    Self::format_bytes(m.len() as usize)
                ),
                Err(_) => format!("Last image path: {p}\n(File may have been moved or deleted)"),
            },
        }
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for NanoBanana2Mcp {
    fn get_info(&self) -> ServerInfo {
        ServerInfo::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(
                Implementation::new("nano-banana-2-mcp-rs", env!("CARGO_PKG_VERSION"))
                    .with_title("Nano Banana 2 Image Generator")
                    .with_description("Google Gemini image generation over MCP")
                    .with_website_url("https://github.com/whatnick/nano-banana-2-mcp-rs"),
            )
            .with_protocol_version(ProtocolVersion::LATEST)
            .with_instructions(
                "Use generate_image for new images, edit_image to modify existing images, \
                 and continue_editing to iterate on the last result.",
            )
    }
}

async fn health() -> &'static str {
    "ok"
}

async fn discovery() -> axum::Json<serde_json::Value> {
    axum::Json(serde_json::json!({
        "name": "nano-banana-2-mcp-rs",
        "version": env!("CARGO_PKG_VERSION"),
        "protocol": "mcp",
        "protocolVersions": [
            "2025-11-25",
            "2025-06-18",
            "2025-03-26",
            "2024-11-05"
        ],
        "transports": [{
            "type": "streamable-http",
            "endpoint": "/mcp"
        }],
        "capabilities": {
            "tools": true
        },
        "health": "/healthz",
        "readiness": "/readyz"
    }))
}

async fn run_http(server: NanoBanana2Mcp) -> anyhow::Result<()> {
    let bind_address =
        std::env::var("NANO_BANANA_BIND_ADDRESS").unwrap_or_else(|_| "0.0.0.0:3000".into());
    let allowed_hosts = std::env::var("NANO_BANANA_ALLOWED_HOSTS")
        .unwrap_or_else(|_| "localhost,127.0.0.1,::1".into())
        .split(',')
        .map(str::trim)
        .filter(|host| !host.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let api_key = server.api_key;
    let model = server.model;
    let output_dir = server.output_dir;
    let cancellation = CancellationToken::new();
    let service = StreamableHttpService::new(
        move || {
            Ok(NanoBanana2Mcp::from_config(
                api_key.clone(),
                model.clone(),
                output_dir.clone(),
            ))
        },
        LocalSessionManager::default().into(),
        StreamableHttpServerConfig::default()
            .with_cancellation_token(cancellation.child_token())
            .with_allowed_hosts(allowed_hosts),
    );
    let router = axum::Router::new()
        .route("/healthz", axum::routing::get(health))
        .route("/readyz", axum::routing::get(health))
        .route("/.well-known/mcp", axum::routing::get(discovery))
        .route("/.well-known/mcp.json", axum::routing::get(discovery))
        .nest_service("/mcp", service);
    let listener = tokio::net::TcpListener::bind(&bind_address).await?;
    tracing::info!(%bind_address, "serving Streamable HTTP MCP");
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                cancellation.cancel();
            }
        })
        .await?;
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();

    let server = NanoBanana2Mcp::new();
    match std::env::var("NANO_BANANA_TRANSPORT")
        .unwrap_or_else(|_| "stdio".into())
        .to_ascii_lowercase()
        .as_str()
    {
        "stdio" => {
            let service = server.serve(stdio()).await?;
            service.waiting().await?;
        }
        "streamable-http" | "http" | "sse" => run_http(server).await?,
        transport => anyhow::bail!(
            "unsupported NANO_BANANA_TRANSPORT={transport}; use stdio or streamable-http"
        ),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_server() -> NanoBanana2Mcp {
        NanoBanana2Mcp::from_config(
            None,
            DEFAULT_MODEL.into(),
            std::env::temp_dir().join("nano-banana-2-tests"),
        )
    }

    #[test]
    fn advertises_modern_protocol_and_tools() {
        let server = test_server();
        let info = server.get_info();
        assert_eq!(info.protocol_version, ProtocolVersion::LATEST);
        assert!(info.capabilities.tools.is_some());
        assert!(server.tool_router.has_route("generate_image"));
        assert!(server.tool_router.has_route("edit_image"));
    }

    #[tokio::test]
    async fn missing_api_key_is_reported_without_panicking() {
        let server = test_server();
        let result = server
            .generate_image(Parameters(GenerateImageParams {
                prompt: "a castle".into(),
                aspect_ratio: default_aspect(),
                resolution: default_resolution(),
                thinking: default_thinking(),
                number_of_images: 1,
                return_inline_image: false,
            }))
            .await;
        assert_eq!(result.is_error, Some(true));
        assert_eq!(result.content.len(), 1);
    }
}
