# nano-banana-2-mcp-rs

A Rust MCP server for Google Gemini image generation (Nano Banana 2). Equivalent to the TypeScript [nano-banana-2-mcp](https://www.npmjs.com/package/nano-banana-2-mcp) but as a single static binary.

## Features

- **generate_image** — Create new images from text prompts
- **edit_image** — Modify existing images with text instructions
- **continue_editing** — Iterate on the last generated/edited image
- **get_configuration_status** — Check API key and model config
- **get_last_image_info** — Info about the last output image

Supports aspect ratio control, resolution (1K/2K/4K), thinking modes, and multi-image generation.

## Quick Install

```bash
curl -fsSL https://raw.githubusercontent.com/whatnick/nano-banana-2-mcp-rs/main/install.sh | bash
```

Or specify a version:
```bash
VERSION=v0.0.1 curl -fsSL https://raw.githubusercontent.com/whatnick/nano-banana-2-mcp-rs/main/install.sh | bash
```

## Build from Source

```bash
cargo build --release
```

## Docker

Run as a container (for AI Gateway / Kong integration):

```bash
docker run -e GEMINI_API_KEY=your-key ghcr.io/whatnick/nano-banana-2-mcp-rs:latest
```

## Kubernetes

Deploy with Kustomize:

```bash
# Edit k8s/secret.yaml with your GEMINI_API_KEY
kubectl apply -k k8s/
```

Includes Kong Ingress integration for AI Gateway setups. See `k8s/` directory.

## Configuration

Set the `GEMINI_API_KEY` environment variable. Get one from [Google AI Studio](https://aistudio.google.com/apikey).

Optional environment variables:
- `NANO_BANANA_MODEL` — Model ID (default: `gemini-3.1-flash-image-preview`)
- `NANO_BANANA_OUTPUT_DIR` — Where to save images (default: `./generated_imgs`)

## Usage with Kiro / Claude Desktop

```json
{
  "mcpServers": {
    "nano-banana-2": {
      "command": "/path/to/nano-banana-2-mcp-rs",
      "env": {
        "GEMINI_API_KEY": "your-key"
      }
    }
  }
}
```

## License

MIT
