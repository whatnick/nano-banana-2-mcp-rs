# nano-banana-2-mcp-rs

A Rust MCP server for Google Gemini image generation (Nano Banana 2). Equivalent to the TypeScript [nano-banana-2-mcp](https://www.npmjs.com/package/nano-banana-2-mcp) but as a single static binary.

## Features

- **generate_image** — Create new images from text prompts
- **edit_image** — Modify existing images with text instructions
- **continue_editing** — Iterate on the last generated/edited image
- **get_configuration_status** — Check API key and model config
- **get_last_image_info** — Info about the last output image

Supports aspect ratio control, resolution (1K/2K/4K), thinking modes, and multi-image generation.
The server supports both stdio clients and MCP Streamable HTTP with per-client
sessions.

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

## Development and releases

CI checks formatting, Clippy, tests on Linux/macOS/Windows, and container
health/discovery without an API key. Run the Rust checks locally with:

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-targets --all-features
```

Dependabot checks Cargo dependencies, GitHub Actions, and Docker base images
weekly. Rust minor/patch updates are grouped; major upgrades remain separate
for review. Dependency updates are tested by the same pull-request CI.

To publish, update `package.version` in `Cargo.toml`, regenerate and commit
`Cargo.lock`, then push a matching `v<version>` tag. Release CI must pass before
building Linux (x86_64/ARM64), macOS (Intel/Apple Silicon), and Windows binaries.
The workflow publishes archives and `SHA256SUMS` to GitHub Releases, then an
AMD64/ARM64 image to GHCR. Prerelease tags do not update the container's `latest`
tag. Publishing uses `GITHUB_TOKEN`; no Gemini key is needed.

## Docker

Run as a container (for AI Gateway / Kong integration):

```bash
docker run -e GEMINI_API_KEY=your-key ghcr.io/whatnick/nano-banana-2-mcp-rs:latest
```

The container listens on port 3000 and exposes:

- `POST /mcp` - MCP Streamable HTTP transport
- `GET /healthz` and `GET /readyz` - Kubernetes probes
- `GET /.well-known/mcp` - machine-readable service metadata

## Kubernetes

Deploy with Kustomize:

```bash
kubectl create namespace mcp-servers
kubectl create secret generic nano-banana-2-secrets \
  --namespace mcp-servers \
  --from-literal=GEMINI_API_KEY="$GEMINI_API_KEY"
kubectl apply -k k8s/
```

The server starts and remains discoverable when the secret is absent, while
image tool calls return an explicit configuration error. `k8s/secret.example.yaml`
is documentation only and is not applied by Kustomize. The deployment uses one
replica because edit history is scoped to an in-memory MCP session.

Includes optional Kong Ingress integration for AI Gateway setups. See `k8s/`
directory.

## Configuration

Set the `GEMINI_API_KEY` environment variable. Get one from [Google AI Studio](https://aistudio.google.com/apikey).

Optional environment variables:
- `NANO_BANANA_MODEL` — Model ID (default: `gemini-3.1-flash-image-preview`)
- `NANO_BANANA_OUTPUT_DIR` — Where to save images (default: `./generated_imgs`)
- `NANO_BANANA_TRANSPORT` — `stdio` (default outside the container) or
  `streamable-http`
- `NANO_BANANA_BIND_ADDRESS` — HTTP bind address (default: `0.0.0.0:3000`)
- `NANO_BANANA_ALLOWED_HOSTS` — comma-separated `Host` values accepted by the
  MCP endpoint (defaults to loopback hosts to prevent DNS rebinding)

### Streamable HTTP

Run the binary directly as an HTTP MCP service:

```bash
NANO_BANANA_TRANSPORT=streamable-http \
NANO_BANANA_BIND_ADDRESS=0.0.0.0:3000 \
cargo run --release
```

Clients initialize at `http://localhost:3000/mcp`. Standard MCP
`initialize`, `tools/list`, and `tools/call` requests provide runtime
self-description; `/.well-known/mcp` supplements those protocol methods for
service discovery.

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
