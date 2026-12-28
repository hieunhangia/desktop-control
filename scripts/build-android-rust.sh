#!/usr/bin/env bash
set -euo pipefail

VARIANT="all"
RELEASE=0
ALL_ABIS=0
SKIP_BINDGEN=0

usage() {
    cat <<EOF
Usage: $0 [--variant <gewibu-voice-control-mobile|gehihi-voice-control-mobile|prompt-control-mobile|all>] [--release] [--all-abis] [--skip-bindgen] [-h|--help]

Options:
  --variant <name>  Variant to build: gewibu-voice-control-mobile, gehihi-voice-control-mobile, prompt-control-mobile, or all (default: all)
  --release         Build in release mode (default: debug)
  --all-abis        Build both arm64-v8a and x86_64 (default: arm64-v8a only)
  --skip-bindgen    Skip regenerating Kotlin UniFFI bindings
  -h, --help        Show this help message and exit
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --variant)
            if [[ $# -lt 2 ]]; then
                echo "Error: --variant requires a value (gewibu-voice-control-mobile|gehihi-voice-control-mobile|prompt-control-mobile|all)" >&2
                usage >&2
                exit 1
            fi
            VARIANT="$2"
            shift 2
            ;;
        --release)
            RELEASE=1
            shift
            ;;
        --all-abis)
            ALL_ABIS=1
            shift
            ;;
        --skip-bindgen)
            SKIP_BINDGEN=1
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
    gewibu-voice-control-mobile) VARIANTS=(gewibu-voice-control-mobile) ;;
    gehihi-voice-control-mobile) VARIANTS=(gehihi-voice-control-mobile) ;;
    prompt-control-mobile) VARIANTS=(prompt-control-mobile) ;;
    all) VARIANTS=(gewibu-voice-control-mobile gehihi-voice-control-mobile prompt-control-mobile) ;;
    *)
        echo "Error: invalid --variant '${VARIANT}' (expected gewibu-voice-control-mobile, gehihi-voice-control-mobile, prompt-control-mobile, or all)" >&2
        usage >&2
        exit 1
        ;;
esac

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${REPO_ROOT}"

# Pre-flight: cargo-ndk
if ! cargo ndk --version >/dev/null 2>&1; then
    echo "Error: cargo-ndk is not installed or not on PATH." >&2
    echo "Install it with: cargo install cargo-ndk" >&2
    exit 1
fi

# Pre-flight: ANDROID_HOME
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
if [[ ! -d "${ANDROID_HOME}" ]]; then
    echo "Error: ANDROID_HOME directory not found: ${ANDROID_HOME}" >&2
    echo "Set ANDROID_HOME to your Android SDK path." >&2
    exit 1
fi

# Pre-flight: ANDROID_NDK_HOME
GRADLE_FILE="${REPO_ROOT}/apps/android/app/build.gradle.kts"
PREFERRED_NDK="$(sed -nE 's/^[[:space:]]*ndkVersion[[:space:]]*=[[:space:]]*"([^"]+)".*/\1/p' "${GRADLE_FILE}" | head -n 1 || true)"
if [[ -z "${ANDROID_NDK_HOME:-}" ]]; then
    if [[ -n "${PREFERRED_NDK}" && -d "${ANDROID_HOME}/ndk/${PREFERRED_NDK}" ]]; then
        export ANDROID_NDK_HOME="${ANDROID_HOME}/ndk/${PREFERRED_NDK}"
    elif [[ -d "${ANDROID_HOME}/ndk" ]]; then
        HIGHEST_NDK="$(find "${ANDROID_HOME}/ndk" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -n 1 || true)"
        if [[ -n "${HIGHEST_NDK}" && -d "${HIGHEST_NDK}" ]]; then
            export ANDROID_NDK_HOME="${HIGHEST_NDK}"
        fi
    fi
fi

if [[ -z "${ANDROID_NDK_HOME:-}" || ! -d "${ANDROID_NDK_HOME}" ]]; then
    echo "Error: ANDROID_NDK_HOME is not set and no NDK was found under ${ANDROID_HOME}/ndk/." >&2
    echo "Install NDK ${PREFERRED_NDK:-required by build.gradle.kts} via Android SDK Manager or export ANDROID_NDK_HOME." >&2
    exit 1
fi
export ANDROID_NDK_HOME

# Pre-flight: rustup Android targets
REQUIRED_TARGETS=(aarch64-linux-android)
if [[ "${ALL_ABIS}" -eq 1 ]]; then
    REQUIRED_TARGETS+=(x86_64-linux-android)
fi
INSTALLED_TARGETS="$(rustup target list --installed)"
for target in "${REQUIRED_TARGETS[@]}"; do
    if ! grep -qx "${target}" <<< "${INSTALLED_TARGETS}"; then
        echo "Error: Rust target '${target}' is not installed." >&2
        echo "Install it with: rustup target add ${target}" >&2
        exit 1
    fi
done

ensure_page_size_rustflags() {
    local var_name="$1"
    local current="${!var_name:-}"
    local flag

    for flag in \
        "-C link-arg=-Wl,-z,max-page-size=16384" \
        "-C link-arg=-Wl,-z,common-page-size=16384"; do
        local needle="${flag#-C link-arg=-Wl,-z,}"
        if [[ "${current}" != *"${needle}"* ]]; then
            if [[ -n "${current}" ]]; then
                current="${current} ${flag}"
            else
                current="${flag}"
            fi
        fi
    done

    export "${var_name}=${current}"
}

find_llvm_readelf() {
    local candidate
    for candidate in "${ANDROID_NDK_HOME}"/toolchains/llvm/prebuilt/*/bin/llvm-readelf; do
        if [[ -x "${candidate}" ]]; then
            echo "${candidate}"
            return 0
        fi
    done
    return 1
}

verify_16kb_alignment() {
    local readelf_bin="$1"
    local so_path="$2"

    local load_lines
    load_lines="$("${readelf_bin}" -lW "${so_path}" | awk '$1 == "LOAD"')"
    if [[ -z "${load_lines}" ]]; then
        echo "Error: no LOAD segments found in ${so_path}" >&2
        return 1
    fi

    local line align_hex align_dec min_align=$((0x4000)) failed=0
    while IFS= read -r line; do
        align_hex="$(awk '{print $NF}' <<< "${line}")"
        if [[ ! "${align_hex}" =~ ^0x[0-9a-fA-F]+$ ]]; then
            echo "Error: unable to parse LOAD alignment from '${line}' in ${so_path}" >&2
            failed=1
            continue
        fi
        align_dec=$((align_hex))
        if (( align_dec < min_align )); then
            echo "Error: ${so_path} has LOAD segment with alignment ${align_hex} (< 0x4000):" >&2
            echo "  ${line}" >&2
            failed=1
        fi
    done <<< "${load_lines}"

    if (( failed != 0 )); then
        echo "Hint: rebuild with -C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,-z,common-page-size=16384" >&2
        return 1
    fi

    echo "  Verified 16KB alignment (0x4000+): ${so_path}"
}

TARGET_ARGS=(-t arm64-v8a)
BUILT_ABIS=(arm64-v8a)
ensure_page_size_rustflags CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS
if [[ "${ALL_ABIS}" -eq 1 ]]; then
    ensure_page_size_rustflags CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS
    TARGET_ARGS+=(-t x86_64)
    BUILT_ABIS+=(x86_64)
fi

CARGO_PROFILE_ARGS=()
if [[ "${RELEASE}" -eq 1 ]]; then
    CARGO_PROFILE_ARGS=(--release)
fi

READELF_BIN=""
if READELF_BIN="$(find_llvm_readelf)"; then
    :
else
    echo "Warning: llvm-readelf not found under ${ANDROID_NDK_HOME}/toolchains/llvm/prebuilt/*/bin; skipping 16KB alignment check." >&2
fi

echo "Using ANDROID_HOME=${ANDROID_HOME}"
echo "Using ANDROID_NDK_HOME=${ANDROID_NDK_HOME}"

for v in "${VARIANTS[@]}"; do
    case "${v}" in
        gewibu-voice-control-mobile)
            flavor_dir="gewibuVoiceControlMobile"
            lib_slug="gewibu_voice_control_mobile"
            ;;
        gehihi-voice-control-mobile)
            flavor_dir="gehihiVoiceControlMobile"
            lib_slug="gehihi_voice_control_mobile"
            ;;
        prompt-control-mobile)
            flavor_dir="promptControlMobile"
            lib_slug="prompt_control_mobile"
            ;;
    esac
    pkg="android-bridge-${v}"
    so_name="libandroid_bridge_${lib_slug}.so"
    out_dir="${REPO_ROOT}/apps/android/app/src/${flavor_dir}/jniLibs"

    echo ""
    echo "==> Building ${pkg} into ${out_dir}"
    rm -rf "${out_dir}"
    mkdir -p "${out_dir}"

    # Strictly isolated per-variant cargo-ndk invocation to prevent Cargo feature unification.
    cargo ndk -P 30 "${TARGET_ARGS[@]}" -o "${out_dir}" build --locked -p "${pkg}" "${CARGO_PROFILE_ARGS[@]}"

    for abi in "${BUILT_ABIS[@]}"; do
        so_path="${out_dir}/${abi}/${so_name}"
        if [[ ! -f "${so_path}" ]]; then
            echo "Error: expected built library not found: ${so_path}" >&2
            exit 1
        fi
        if [[ -n "${READELF_BIN}" ]]; then
            verify_16kb_alignment "${READELF_BIN}" "${so_path}"
        fi
    done

    if [[ "${SKIP_BINDGEN}" -eq 0 ]]; then
        bindings_out="${REPO_ROOT}/apps/android/uniffi-bindings-${v}/src/main/java"
        bindings_pkg_dir="${bindings_out}/com/gehihi/android/uniffi"
        expected_kt="${bindings_pkg_dir}/android_bridge_${lib_slug}.kt"
        config_path="${REPO_ROOT}/platforms/${pkg}/uniffi.toml"
        bindgen_lib="${out_dir}/arm64-v8a/${so_name}"
        if [[ "${RELEASE}" -eq 1 ]]; then
            echo "==> Building unstripped host ${pkg} library for UniFFI metadata extraction"
            cargo build --locked -p "${pkg}" --lib
            if [[ -f "${REPO_ROOT}/target/debug/libandroid_bridge_${lib_slug}.so" ]]; then
                bindgen_lib="${REPO_ROOT}/target/debug/libandroid_bridge_${lib_slug}.so"
            elif [[ -f "${REPO_ROOT}/target/debug/libandroid_bridge_${lib_slug}.dylib" ]]; then
                bindgen_lib="${REPO_ROOT}/target/debug/libandroid_bridge_${lib_slug}.dylib"
            else
                echo "Error: host libandroid_bridge_${lib_slug} library not found under ${REPO_ROOT}/target/debug" >&2
                exit 1
            fi
        fi

        echo "==> Generating UniFFI Kotlin bindings for ${v} into ${bindings_out}"
        rm -f "${bindings_pkg_dir}"/*.kt
        mkdir -p "${bindings_out}"

        cargo run --locked -p android-bridge-core --features bindgen-cli --bin uniffi-bindgen -- generate \
            --library "${bindgen_lib}" \
            --language kotlin \
            --no-format \
            --config "${config_path}" \
            --out-dir "${bindings_out}"

        if [[ ! -f "${expected_kt}" ]]; then
            echo "Error: expected generated Kotlin bindings not found: ${expected_kt}" >&2
            exit 1
        fi
        echo "  Verified bindings: ${expected_kt}"
    else
        echo "Skipping UniFFI bindgen for ${v} (--skip-bindgen)."
    fi
done

echo ""
echo "Android Rust build completed for: ${VARIANTS[*]}"
