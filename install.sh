#!/usr/bin/env bash
set -euo pipefail

# nano-banana-2-mcp-rs installer
# Usage: curl -fsSL https://raw.githubusercontent.com/whatnick/nano-banana-2-mcp-rs/main/install.sh | bash
#
# Environment variables:
#   INSTALL_DIR  - Where to install the binary (default: ~/.local/bin)
#   VERSION      - Specific version to install (default: latest)
#   GEMINI_API_KEY - If set, will configure MCP JSON for supported clients

REPO="whatnick/nano-banana-2-mcp-rs"
BINARY_NAME="nano-banana-2-mcp-rs"
DEFAULT_INSTALL_DIR="${HOME}/.local/bin"
INSTALL_DIR="${INSTALL_DIR:-$DEFAULT_INSTALL_DIR}"

# Colors
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
BLUE='\033[0;34m'
NC='\033[0m' # No Color

info() { echo -e "${BLUE}[info]${NC} $*"; }
success() { echo -e "${GREEN}[ok]${NC} $*"; }
warn() { echo -e "${YELLOW}[warn]${NC} $*"; }
error() { echo -e "${RED}[error]${NC} $*" >&2; }

detect_platform() {
    local os arch

    case "$(uname -s)" in
        Linux*)  os="linux" ;;
        Darwin*) os="darwin" ;;
        MINGW*|MSYS*|CYGWIN*) os="windows" ;;
        *) error "Unsupported OS: $(uname -s)"; exit 1 ;;
    esac

    case "$(uname -m)" in
        x86_64|amd64) arch="x86_64" ;;
        arm64|aarch64) arch="aarch64" ;;
        *) error "Unsupported architecture: $(uname -m)"; exit 1 ;;
    esac

    echo "${os}-${arch}"
}

get_latest_version() {
    local url="https://api.github.com/repos/${REPO}/releases/latest"
    if command -v curl &>/dev/null; then
        curl -fsSL "$url" | grep '"tag_name"' | sed -E 's/.*"([^"]+)".*/\1/'
    elif command -v wget &>/dev/null; then
        wget -qO- "$url" | grep '"tag_name"' | sed -E 's/.*"([^"]+)".*/\1/'
    else
        error "Neither curl nor wget found. Please install one."
        exit 1
    fi
}

download() {
    local url="$1" dest="$2"
    if command -v curl &>/dev/null; then
        curl -fsSL "$url" -o "$dest"
    elif command -v wget &>/dev/null; then
        wget -qO "$dest" "$url"
    fi
}

install_binary() {
    local platform version archive_name download_url tmp_dir

    platform=$(detect_platform)
    info "Detected platform: ${platform}"

    if [ -n "${VERSION:-}" ]; then
        version="${VERSION}"
    else
        info "Fetching latest version..."
        version=$(get_latest_version)
    fi

    if [ -z "$version" ]; then
        error "Could not determine version to install"
        exit 1
    fi

    info "Installing ${BINARY_NAME} ${version}..."

    # Construct archive name
    if [[ "$platform" == "windows"* ]]; then
        archive_name="${BINARY_NAME}-${platform}.zip"
    else
        archive_name="${BINARY_NAME}-${platform}.tar.gz"
    fi

    download_url="https://github.com/${REPO}/releases/download/${version}/${archive_name}"
    info "Downloading from: ${download_url}"

    tmp_dir=$(mktemp -d)
    trap "rm -rf ${tmp_dir}" EXIT

    download "$download_url" "${tmp_dir}/${archive_name}"

    # Extract
    if [[ "$archive_name" == *.zip ]]; then
        unzip -q "${tmp_dir}/${archive_name}" -d "${tmp_dir}"
    else
        tar xzf "${tmp_dir}/${archive_name}" -C "${tmp_dir}"
    fi

    # Install
    mkdir -p "$INSTALL_DIR"
    mv "${tmp_dir}/${BINARY_NAME}" "${INSTALL_DIR}/${BINARY_NAME}"
    chmod +x "${INSTALL_DIR}/${BINARY_NAME}"

    success "Installed ${BINARY_NAME} to ${INSTALL_DIR}/${BINARY_NAME}"

    # Check if INSTALL_DIR is in PATH
    if [[ ":$PATH:" != *":${INSTALL_DIR}:"* ]]; then
        warn "${INSTALL_DIR} is not in your PATH."
        warn "Add it with: export PATH=\"${INSTALL_DIR}:\$PATH\""
    fi
}

configure_mcp() {
    local config_dir config_file binary_path

    binary_path="${INSTALL_DIR}/${BINARY_NAME}"

    # Detect MCP client config locations
    if [[ "$(uname -s)" == "Darwin" ]]; then
        # macOS: Claude Desktop
        config_dir="${HOME}/Library/Application Support/Claude"
    else
        # Linux: Claude Desktop / Kiro
        config_dir="${HOME}/.config/claude"
    fi

    # Kiro config (cross-platform)
    local kiro_config_dir="${HOME}/.kiro"
    local kiro_config_file="${kiro_config_dir}/settings.json"

    echo ""
    info "MCP Configuration"
    echo "  Add the following to your MCP client configuration:"
    echo ""
    echo "  {"
    echo "    \"mcpServers\": {"
    echo "      \"nano-banana-2\": {"
    echo "        \"command\": \"${binary_path}\","
    echo "        \"env\": {"
    echo "          \"GEMINI_API_KEY\": \"YOUR_API_KEY_HERE\""
    echo "        }"
    echo "      }"
    echo "    }"
    echo "  }"
    echo ""

    if [ -n "${GEMINI_API_KEY:-}" ]; then
        info "GEMINI_API_KEY detected. Generating MCP config snippet..."

        local mcp_json="{
  \"mcpServers\": {
    \"nano-banana-2\": {
      \"command\": \"${binary_path}\",
      \"env\": {
        \"GEMINI_API_KEY\": \"${GEMINI_API_KEY}\"
      }
    }
  }
}"
        local snippet_file="${HOME}/.nano-banana-2-mcp.json"
        echo "$mcp_json" > "$snippet_file"
        success "MCP config saved to ${snippet_file}"
        info "Merge this into your client's MCP configuration file."
    fi
}

main() {
    echo ""
    echo "╔══════════════════════════════════════════╗"
    echo "║   nano-banana-2-mcp-rs Installer        ║"
    echo "║   Gemini Image Generation MCP Server    ║"
    echo "╚══════════════════════════════════════════╝"
    echo ""

    install_binary
    configure_mcp

    echo ""
    success "Installation complete!"
    info "Run '${BINARY_NAME} --help' or configure your MCP client to get started."
    info "Get your Gemini API key at: https://aistudio.google.com/apikey"
}

main "$@"
