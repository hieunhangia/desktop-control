#!/usr/bin/env bash
set -euo pipefail

SKIP_ANDROID=0
SKIP_WINDOWS=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --skip-android)
            SKIP_ANDROID=1
            shift
            ;;
        --skip-windows)
            SKIP_WINDOWS=1
            shift
            ;;
        -h|--help)
            echo "Usage: $0 [--skip-android] [--skip-windows]"
            exit 0
            ;;
        *)
            echo "Error: unknown argument '$1'" >&2
            exit 1
            ;;
    esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${REPO_ROOT}"

echo "==> [1/6] Static Artifact & Source Isolation (--tree-only)"
bash "${SCRIPT_DIR}/verify-artifact-isolation.sh" --tree-only

echo "==> [2/6] Isolated Feature-OFF Checks (--no-default-features)"
cargo clippy --locked -p agent-core -p http-client -p vlm-client -p llm-client -p prompt-agent -p voice-audio -p session-runtime -p agent-tools -p desktop-core -p desktop-platform -p desktop-ui -p platform-desktop-common -p platform-wayland -p android-device-core --no-default-features --all-targets -- -D warnings
cargo test --locked -p agent-core -p http-client -p vlm-client -p llm-client -p prompt-agent -p voice-audio -p session-runtime -p agent-tools -p desktop-core -p desktop-platform -p desktop-ui -p platform-desktop-common -p platform-wayland -p android-device-core --no-default-features

echo "==> [3/6] Isolated Per-Variant Clippy & Tests"
cargo clippy --locked -p gehihi-voice-control-desktop --all-targets -- -D warnings
cargo clippy --locked -p gewibu-voice-control-desktop --all-targets -- -D warnings
cargo clippy --locked -p prompt-control-desktop --all-targets -- -D warnings
cargo clippy --locked -p android-device-core --all-targets -- -D warnings
cargo clippy --locked -p android-bridge-core --all-targets -- -D warnings
cargo clippy --locked -p android-bridge-core --features bindgen-cli --all-targets -- -D warnings
cargo clippy --locked -p android-bridge-gehihi-voice-control-mobile --all-targets -- -D warnings
cargo clippy --locked -p android-bridge-gewibu-voice-control-mobile --all-targets -- -D warnings
cargo clippy --locked -p android-bridge-prompt-control-mobile --all-targets -- -D warnings
cargo test --locked -p gehihi-voice-control-desktop
cargo test --locked -p gewibu-voice-control-desktop
cargo test --locked -p prompt-control-desktop
cargo test --locked -p android-device-core
cargo test --locked -p android-bridge-core
cargo test --locked -p android-bridge-gehihi-voice-control-mobile
cargo test --locked -p android-bridge-gewibu-voice-control-mobile
cargo test --locked -p android-bridge-prompt-control-mobile

echo "==> [4/6] Full Workspace Clippy & Tests"
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace

if [[ "${SKIP_WINDOWS}" -eq 0 ]]; then
    echo "==> [5/6] Windows Platform Cross-Check (x86_64-pc-windows-msvc)"
    cargo check --locked --target x86_64-pc-windows-msvc -p platform-windows -p platform-desktop-common --no-default-features
    cargo check --locked --target x86_64-pc-windows-msvc -p platform-windows -p platform-desktop-common --features platform-windows/cursor-tracking
    if cargo xwin --version >/dev/null 2>&1; then
        cargo xwin check --locked --target x86_64-pc-windows-msvc -p gehihi-voice-control-desktop
        cargo xwin check --locked --target x86_64-pc-windows-msvc -p gewibu-voice-control-desktop
        cargo xwin check --locked --target x86_64-pc-windows-msvc -p prompt-control-desktop
    else
        echo "Warning: cargo-xwin is not installed; skipping Windows desktop binary cross-check." >&2
    fi
else
    echo "==> [5/6] Skipping Windows cross-check (--skip-windows)"
fi

if [[ "${SKIP_ANDROID}" -eq 0 ]]; then
    echo "==> [6/6] Android Kotlin Checks"
    ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
    if [[ -d "${ANDROID_HOME}" ]]; then
        ANDROID_HOME="${ANDROID_HOME}" "${REPO_ROOT}/apps/android/gradlew" \
            -p "${REPO_ROOT}/apps/android" \
            testGewibuVoiceControlMobileDebugUnitTest testGehihiVoiceControlMobileDebugUnitTest testPromptControlMobileDebugUnitTest lintGewibuVoiceControlMobileDebug lintGehihiVoiceControlMobileDebug lintPromptControlMobileDebug --no-daemon
    else
        echo "Warning: ANDROID_HOME not found at ${ANDROID_HOME}; skipping Gradle checks."
    fi
else
    echo "==> [6/6] Skipping Android checks (--skip-android)"
fi

echo ""
echo "All requested checks passed!"
