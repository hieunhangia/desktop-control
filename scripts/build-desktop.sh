#!/usr/bin/env bash
set -euo pipefail

VARIANT="all"
TARGET="linux"
RELEASE=0

usage() {
    cat <<EOF
Usage: $0 [--variant <gewibu-voice-control-desktop|gehihi-voice-control-desktop|prompt-control-desktop|all>] [--target <linux|windows|all>] [--release] [-h|--help]

Options:
  --variant <name>  Variant to build: gewibu-voice-control-desktop, gehihi-voice-control-desktop, prompt-control-desktop, or all (default: all)
  --target <name>   Target OS to build: linux, windows, or all (default: linux)
  --release         Build in release mode (default: debug)
  -h, --help        Show this help message and exit
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --variant)
            if [[ $# -lt 2 ]]; then
                echo "Error: --variant requires a value (gewibu-voice-control-desktop|gehihi-voice-control-desktop|prompt-control-desktop|all)" >&2
                usage >&2
                exit 1
            fi
            VARIANT="$2"
            shift 2
            ;;
        --target)
            if [[ $# -lt 2 ]]; then
                echo "Error: --target requires a value (linux|windows|all)" >&2
                usage >&2
                exit 1
            fi
            TARGET="$2"
            shift 2
            ;;
        --release)
            RELEASE=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Error: unknown argument '$1'" >&2
            usage >&2
            exit 1
            ;;
    esac
done

case "${VARIANT}" in
    gewibu-voice-control-desktop) VARIANTS=(gewibu-voice-control-desktop) ;;
    gehihi-voice-control-desktop) VARIANTS=(gehihi-voice-control-desktop) ;;
    prompt-control-desktop) VARIANTS=(prompt-control-desktop) ;;
    all) VARIANTS=(gewibu-voice-control-desktop gehihi-voice-control-desktop prompt-control-desktop) ;;
    *)
        echo "Error: invalid --variant '${VARIANT}' (expected gewibu-voice-control-desktop, gehihi-voice-control-desktop, prompt-control-desktop, or all)" >&2
        usage >&2
        exit 1
        ;;
esac

case "${TARGET}" in
    linux) TARGETS=(linux) ;;
    windows) TARGETS=(windows) ;;
    all) TARGETS=(linux windows) ;;
    *)
        echo "Error: invalid --target '${TARGET}' (expected linux, windows, or all)" >&2
        usage >&2
        exit 1
        ;;
esac

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${REPO_ROOT}"

PROFILE="debug"
CARGO_PROFILE_ARGS=()
if [[ "${RELEASE}" -eq 1 ]]; then
    PROFILE="release"
    CARGO_PROFILE_ARGS=(--release)
fi

BUILT_ARTIFACTS=()

for tgt in "${TARGETS[@]}"; do
    case "${tgt}" in
        linux)
            for v in "${VARIANTS[@]}"; do
                case "${v}" in
                    gewibu-voice-control-desktop) pkg="gewibu-voice-control-desktop" ;;
                    gehihi-voice-control-desktop) pkg="gehihi-voice-control-desktop" ;;
                    prompt-control-desktop) pkg="prompt-control-desktop" ;;
                esac
                echo "==> Building ${pkg} (linux, ${PROFILE})"
                cargo build --locked -p "${pkg}" "${CARGO_PROFILE_ARGS[@]}"
                artifact="${REPO_ROOT}/target/${PROFILE}/${pkg}"
                if [[ ! -f "${artifact}" ]]; then
                    echo "Error: expected binary not found: ${artifact}" >&2
                    exit 1
                fi
                BUILT_ARTIFACTS+=("${artifact}")
            done
            ;;
        windows)
            if ! cargo xwin --version >/dev/null 2>&1; then
                echo "Error: cargo-xwin is not installed or not on PATH." >&2
                echo "Install it with:" >&2
                echo "  rustup target add x86_64-pc-windows-msvc" >&2
                echo "  cargo install --locked cargo-xwin" >&2
                exit 1
            fi
            INSTALLED_TARGETS="$(rustup target list --installed)"
            if ! grep -qx "x86_64-pc-windows-msvc" <<< "${INSTALLED_TARGETS}"; then
                echo "Error: Rust target 'x86_64-pc-windows-msvc' is not installed." >&2
                echo "Install it with: rustup target add x86_64-pc-windows-msvc" >&2
                exit 1
            fi
            for v in "${VARIANTS[@]}"; do
                case "${v}" in
                    gewibu-voice-control-desktop) pkg="gewibu-voice-control-desktop" ;;
                    gehihi-voice-control-desktop) pkg="gehihi-voice-control-desktop" ;;
                    prompt-control-desktop) pkg="prompt-control-desktop" ;;
                esac
                echo "==> Building ${pkg} (windows x86_64-pc-windows-msvc, ${PROFILE})"
                RUSTFLAGS="${RUSTFLAGS:+${RUSTFLAGS} }-C target-feature=+crt-static" \
                    cargo xwin build --locked --target x86_64-pc-windows-msvc -p "${pkg}" "${CARGO_PROFILE_ARGS[@]}"
                artifact="${REPO_ROOT}/target/x86_64-pc-windows-msvc/${PROFILE}/${pkg}.exe"
                if [[ ! -f "${artifact}" ]]; then
                    echo "Error: expected binary not found: ${artifact}" >&2
                    exit 1
                fi
                BUILT_ARTIFACTS+=("${artifact}")
            done
            ;;
    esac
done

echo ""
echo "Built desktop binaries:"
for artifact in "${BUILT_ARTIFACTS[@]}"; do
    size="$(du -h "${artifact}" | awk '{print $1}')"
    echo "  ${artifact} (${size})"
done
