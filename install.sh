#!/bin/sh
# Universal installer for vixel (Linux x86_64/arm64, macOS Apple Silicon/Intel, Git Bash Windows)
# Works seamlessly with both Public repositories and Private repositories (via GITHUB_TOKEN / gh CLI).
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/TonPC64/vixel/main/install.sh | sh
#   curl -fsSL https://raw.githubusercontent.com/TonPC64/vixel/main/install.sh | VIXEL_VERSION=v0.1.0 sh

set -eu

REPO="${VIXEL_REPO:-TonPC64/vixel}"
VERSION="${VIXEL_VERSION:-latest}"
AUTH_TOKEN="${GITHUB_TOKEN:-${GH_TOKEN:-}}"

log() {
    printf '\033[1;32m==>\033[0m %s\n' "$*"
}

warn() {
    printf '\033[1;33mwarn:\033[0m %s\n' "$*" >&2
}

err() {
    printf '\033[1;31merror:\033[0m %s\n' "$*" >&2
    exit 1
}

need_cmd() {
    if ! command -v "$1" >/dev/null 2>&1; then
        err "required command '$1' not found"
    fi
}

fetch_public_url() {
    url="$1"
    dest="$2"
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL "$url" -o "$dest" 2>/dev/null
    elif command -v wget >/dev/null 2>&1; then
        wget -qO "$dest" "$url" 2>/dev/null
    else
        return 1
    fi
}

fetch_github_api_asset() {
    asset_name="$1"
    dest="$2"
    token="$3"

    if [ "$VERSION" = "latest" ]; then
        rel_api="https://api.github.com/repos/${REPO}/releases/latest"
    else
        case "$VERSION" in
            v*) tag="$VERSION" ;;
            *) tag="v${VERSION}" ;;
        esac
        rel_api="https://api.github.com/repos/${REPO}/releases/tags/${tag}"
    fi

    meta="$(curl -fsSL -H "Authorization: Bearer ${token}" -H "Accept: application/vnd.github+json" "$rel_api")" || return 1
    # Extract asset API URL matching exact asset name
    asset_url="$(printf '%s\n' "$meta" | awk -v name="\"name\": \"${asset_name}\"" '
        $0 ~ "\"url\": \"https://api.github.com/repos/.*/releases/assets/" {
            u = $0
            sub(/.*"url": "/, "", u)
            sub(/".*/, "", u)
        }
        index($0, name) > 0 && u != "" {
            print u
            exit
        }
    ')"
    [ -n "$asset_url" ] || return 1

    curl -fsSL \
        -H "Authorization: Bearer ${token}" \
        -H "Accept: application/octet-stream" \
        "$asset_url" -o "$dest"
}

download_release_assets() {
    archive_name="$1"
    out_dir="$2"

    if [ "$VERSION" = "latest" ]; then
        base_url="https://github.com/${REPO}/releases/latest/download"
    else
        case "$VERSION" in
            v*) tag="$VERSION" ;;
            *) tag="v${VERSION}" ;;
        esac
        base_url="https://github.com/${REPO}/releases/download/${tag}"
    fi

    # 1. Fast public release download
    if fetch_public_url "${base_url}/${archive_name}" "${out_dir}/${archive_name}"; then
        fetch_public_url "${base_url}/SHA256SUMS.txt" "${out_dir}/SHA256SUMS.txt" || true
        return 0
    fi

    # 2. Authenticated GitHub API download via GITHUB_TOKEN / GH_TOKEN (supports private repos)
    if [ -n "$AUTH_TOKEN" ] && command -v curl >/dev/null 2>&1; then
        if fetch_github_api_asset "$archive_name" "${out_dir}/${archive_name}" "$AUTH_TOKEN"; then
            fetch_github_api_asset "SHA256SUMS.txt" "${out_dir}/SHA256SUMS.txt" "$AUTH_TOKEN" || true
            return 0
        fi
    fi

    # 3. Fallback to authenticated `gh` CLI if installed locally
    if command -v gh >/dev/null 2>&1; then
        if [ "$VERSION" = "latest" ]; then
            gh release download -R "$REPO" -p "$archive_name" -p "SHA256SUMS.txt" -D "$out_dir" --clobber >/dev/null 2>&1 && return 0
        else
            case "$VERSION" in
                v*) tag="$VERSION" ;;
                *) tag="v${VERSION}" ;;
            esac
            gh release download "$tag" -R "$REPO" -p "$archive_name" -p "SHA256SUMS.txt" -D "$out_dir" --clobber >/dev/null 2>&1 && return 0
        fi
    fi

    err "failed to download ${archive_name} from ${REPO} (${VERSION}). If the repository is private, set GITHUB_TOKEN or authenticate with 'gh auth login'."
}

detect_asset() {
    os="$(uname -s)"
    arch="$(uname -m)"

    case "$arch" in
        x86_64|amd64) arch="x86_64" ;;
        aarch64|arm64) arch="aarch64" ;;
        *) err "unsupported CPU architecture: $arch (supported: x86_64, aarch64/arm64)" ;;
    esac

    case "$os" in
        Linux)
            if [ "$arch" = "x86_64" ]; then
                if [ "${VIXEL_LIBC:-musl}" = "gnu" ]; then
                    ASSET_BASE="vixel-linux-x86_64"
                else
                    ASSET_BASE="vixel-linux-x86_64-musl"
                fi
            else
                ASSET_BASE="vixel-linux-aarch64"
            fi
            EXT="tar.gz"
            BIN_NAME="vixel"
            ;;
        Darwin)
            if [ "$arch" = "aarch64" ]; then
                ASSET_BASE="vixel-macos-aarch64"
            else
                ASSET_BASE="vixel-macos-x86_64"
            fi
            EXT="tar.gz"
            BIN_NAME="vixel"
            ;;
        MINGW*|MSYS*|CYGWIN*)
            if [ "$arch" != "x86_64" ]; then
                err "Windows prebuilt binary currently requires x86_64"
            fi
            ASSET_BASE="vixel-windows-x86_64"
            EXT="zip"
            BIN_NAME="vixel.exe"
            ;;
        *)
            err "unsupported operating system: $os"
            ;;
    esac
}

verify_checksum() {
    archive_file="$1"
    sums_file="$2"
    filename="$(basename "$archive_file")"

    [ -f "$sums_file" ] || return 0
    expected="$(grep " ${filename}\$" "$sums_file" 2>/dev/null | awk '{print $1}' || true)"
    if [ -z "$expected" ]; then
        warn "entry for ${filename} not found in SHA256SUMS.txt; skipping checksum check"
        return 0
    fi

    if command -v sha256sum >/dev/null 2>&1; then
        actual="$(sha256sum "$archive_file" | awk '{print $1}')"
    elif command -v shasum >/dev/null 2>&1; then
        actual="$(shasum -a 256 "$archive_file" | awk '{print $1}')"
    elif command -v openssl >/dev/null 2>&1; then
        actual="$(openssl dgst -sha256 "$archive_file" | awk '{print $NF}')"
    else
        warn "no sha256 tool found; skipping checksum verification"
        return 0
    fi

    if [ "$expected" != "$actual" ]; then
        err "SHA256 mismatch for ${filename} (expected ${expected}, got ${actual})"
    fi
    log "Verified SHA256 checksum (${actual})"
}

select_install_dir() {
    if [ -n "${VIXEL_INSTALL_DIR:-}" ]; then
        INSTALL_DIR="$VIXEL_INSTALL_DIR"
        return
    fi

    if [ -w "/usr/local/bin" ]; then
        INSTALL_DIR="/usr/local/bin"
        return
    fi

    if [ "$(id -u 2>/dev/null || echo 1)" = "0" ] && [ -d "/usr/local/bin" ]; then
        INSTALL_DIR="/usr/local/bin"
        return
    fi

    INSTALL_DIR="${HOME}/.local/bin"
}

main() {
    detect_asset
    ARCHIVE="${ASSET_BASE}.${EXT}"

    TMP_DIR="$(mktemp -d 2>/dev/null || mktemp -d -t 'vixel-install')"
    trap 'rm -rf "$TMP_DIR"' EXIT INT TERM

    log "Detected device target: ${ASSET_BASE} (${VERSION})"
    log "Downloading ${ARCHIVE}..."
    download_release_assets "$ARCHIVE" "$TMP_DIR"

    verify_checksum "${TMP_DIR}/${ARCHIVE}" "${TMP_DIR}/SHA256SUMS.txt"

    if [ "$EXT" = "tar.gz" ]; then
        need_cmd tar
        tar -xzf "${TMP_DIR}/${ARCHIVE}" -C "$TMP_DIR"
    else
        need_cmd unzip
        unzip -q "${TMP_DIR}/${ARCHIVE}" -d "$TMP_DIR"
    fi

    BIN_SRC="${TMP_DIR}/${ASSET_BASE}/${BIN_NAME}"
    if [ ! -f "$BIN_SRC" ]; then
        err "extracted archive missing binary at ${BIN_SRC}"
    fi
    chmod +x "$BIN_SRC"

    select_install_dir
    mkdir -p "$INSTALL_DIR"
    cp "$BIN_SRC" "${INSTALL_DIR}/${BIN_NAME}"

    log "Installed ${BIN_NAME} to ${INSTALL_DIR}/${BIN_NAME}"
    "${INSTALL_DIR}/${BIN_NAME}" --version || true

    SERVER_BIN_NAME="vixel-server${BIN_NAME#vixel}"
    SERVER_BIN_SRC="${TMP_DIR}/${ASSET_BASE}/${SERVER_BIN_NAME}"
    if [ -f "$SERVER_BIN_SRC" ]; then
        chmod +x "$SERVER_BIN_SRC"
        cp "$SERVER_BIN_SRC" "${INSTALL_DIR}/${SERVER_BIN_NAME}"
        log "Installed ${SERVER_BIN_NAME} to ${INSTALL_DIR}/${SERVER_BIN_NAME}"
    fi

    case ":${PATH}:" in
        *":${INSTALL_DIR}:"*) ;;
        *)
            printf '\nAdd %s to your PATH:\n  export PATH="%s:$PATH"\n' "$INSTALL_DIR" "$INSTALL_DIR"
            ;;
    esac
}

main "$@"
