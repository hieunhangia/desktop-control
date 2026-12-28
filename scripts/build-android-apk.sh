#!/usr/bin/env bash
set -euo pipefail

VARIANT="all"
RELEASE=0
ALL_ABIS=0
SKIP_RUST=0
SKIP_CHECKS=0

usage() {
    cat <<EOF
Usage: $0 [--variant <gewibu-voice-control-mobile|gehihi-voice-control-mobile|prompt-control-mobile|all>] [--release] [--all-abis] [--skip-rust] [--skip-checks] [-h|--help]

Options:
  --variant <name>  Variant to build: gewibu-voice-control-mobile, gehihi-voice-control-mobile, prompt-control-mobile, or all (default: all)
  --release         Build release APK (default: debug)
  --all-abis        Include arm64-v8a and x86_64 (default: arm64-v8a only)
  --skip-rust       Skip invoking build-android-rust.sh
  --skip-checks     Skip Gradle unit tests and lint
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
        --skip-rust)
            SKIP_RUST=1
            shift
            ;;
        --skip-checks)
            SKIP_CHECKS=1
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

GRADLE_FILE="${REPO_ROOT}/apps/android/app/build.gradle.kts"
read_gradle_prop() {
    local prop="$1"
    local val
    val="$(sed -nE "s/^[[:space:]]*${prop}[[:space:]]*=[[:space:]]*\"([^\"]+)\".*/\1/p" "${GRADLE_FILE}" | head -n 1)"
    if [[ -z "${val}" ]]; then
        echo "Error: failed to read ${prop} from ${GRADLE_FILE}" >&2
        exit 1
    fi
    echo "${val}"
}

NDK_VERSION="$(read_gradle_prop ndkVersion)"
BUILD_TOOLS_VERSION="$(read_gradle_prop buildToolsVersion)"

export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
if [[ ! -d "${ANDROID_HOME}" ]]; then
    echo "Error: ANDROID_HOME directory not found: ${ANDROID_HOME}" >&2
    exit 1
fi

if [[ "${SKIP_RUST}" -eq 0 ]]; then
    RUST_ARGS=(--variant "${VARIANT}")
    if [[ "${RELEASE}" -eq 1 ]]; then
        RUST_ARGS+=(--release)
    fi
    if [[ "${ALL_ABIS}" -eq 1 ]]; then
        RUST_ARGS+=(--all-abis)
    fi
    echo "==> Invoking build-android-rust.sh ${RUST_ARGS[*]}"
    bash "${SCRIPT_DIR}/build-android-rust.sh" "${RUST_ARGS[@]}"
else
    echo "Skipping native Rust build (--skip-rust)."
fi

if [[ "${ALL_ABIS}" -eq 1 ]]; then
    ANDROID_ABIS="arm64-v8a,x86_64"
    REQUESTED_ABIS=(arm64-v8a x86_64)
else
    ANDROID_ABIS="arm64-v8a"
    REQUESTED_ABIS=(arm64-v8a)
fi

if [[ "${RELEASE}" -eq 1 ]]; then
    BUILD_TYPE_CAP="Release"
    BUILD_TYPE_LOW="release"
else
    BUILD_TYPE_CAP="Debug"
    BUILD_TYPE_LOW="debug"
fi

# Pre-Gradle native library guards.
LEGACY_JNILIBS="${REPO_ROOT}/apps/android/app/src/main/jniLibs"
if [[ -d "${LEGACY_JNILIBS}" ]]; then
    LEGACY_SOS="$(find "${LEGACY_JNILIBS}" -name '*.so' | sort)"
    if [[ -n "${LEGACY_SOS}" ]]; then
        echo "Error: legacy shared library found under ${LEGACY_JNILIBS}:" >&2
        echo "${LEGACY_SOS}" >&2
        echo "Remove legacy .so files from src/main/jniLibs/ so variants stay isolated." >&2
        exit 1
    fi
fi

for v in "${VARIANTS[@]}"; do
    case "${v}" in
        gewibu-voice-control-mobile) flavor_dir="gewibuVoiceControlMobile"; lib_slug="gewibu_voice_control_mobile" ;;
        gehihi-voice-control-mobile) flavor_dir="gehihiVoiceControlMobile"; lib_slug="gehihi_voice_control_mobile" ;;
        prompt-control-mobile) flavor_dir="promptControlMobile"; lib_slug="prompt_control_mobile" ;;
    esac
    jni_dir="${REPO_ROOT}/apps/android/app/src/${flavor_dir}/jniLibs"
    expected_so="libandroid_bridge_${lib_slug}.so"

    for abi in "${REQUESTED_ABIS[@]}"; do
        so_path="${jni_dir}/${abi}/${expected_so}"
        if [[ ! -f "${so_path}" ]]; then
            echo "Error: missing native library: ${so_path}" >&2
            echo "Re-run without --skip-rust or run: bash scripts/build-android-rust.sh --variant ${v}$([[ "${ALL_ABIS}" -eq 1 ]] && echo " --all-abis")" >&2
            exit 1
        fi
    done

    # Reject any foreign/cross-variant libandroid_bridge_*.so inside this flavor's jniLibs.
    while IFS= read -r found_so; do
        [[ -z "${found_so}" ]] && continue
        base_so="$(basename "${found_so}")"
        if [[ "${base_so}" != "${expected_so}" ]]; then
            echo "Error: unexpected native library '${base_so}' in ${jni_dir} (expected only '${expected_so}'): ${found_so}" >&2
            exit 1
        fi
    done < <(find "${jni_dir}" -name 'libandroid_bridge*.so' | sort)
done

# Locate optional llvm-readelf for APK 16KB page-size verification and apksigner.
NDK_DIR="${ANDROID_NDK_HOME:-${ANDROID_HOME}/ndk/${NDK_VERSION}}"
READELF_BIN=""
for candidate in "${NDK_DIR}"/toolchains/llvm/prebuilt/*/bin/llvm-readelf; do
    if [[ -x "${candidate}" ]]; then
        READELF_BIN="${candidate}"
        break
    fi
done

APKSIGNER_BIN=""
if [[ -x "${ANDROID_HOME}/build-tools/${BUILD_TOOLS_VERSION}/apksigner" ]]; then
    APKSIGNER_BIN="${ANDROID_HOME}/build-tools/${BUILD_TOOLS_VERSION}/apksigner"
else
    APKSIGNER_BIN="$(find "${ANDROID_HOME}/build-tools" -maxdepth 2 -name apksigner -type f -executable 2>/dev/null | sort -V | tail -n 1 || true)"
fi

TMP_ROOT="$(mktemp -d)"
trap 'rm -rf "${TMP_ROOT}"' EXIT

BUILT_APKS=()

for v in "${VARIANTS[@]}"; do
    case "${v}" in
        gewibu-voice-control-mobile)
            flavor_dir="gewibuVoiceControlMobile"
            lib_slug="gewibu_voice_control_mobile"
            V_CAP="GewibuVoiceControlMobile"
            ;;
        gehihi-voice-control-mobile)
            flavor_dir="gehihiVoiceControlMobile"
            lib_slug="gehihi_voice_control_mobile"
            V_CAP="GehihiVoiceControlMobile"
            ;;
        prompt-control-mobile)
            flavor_dir="promptControlMobile"
            lib_slug="prompt_control_mobile"
            V_CAP="PromptControlMobile"
            ;;
    esac
    expected_so="libandroid_bridge_${lib_slug}.so"

    if [[ "${SKIP_CHECKS}" -eq 0 ]]; then
        echo ""
        echo "==> Running Gradle checks for ${v} (test${V_CAP}DebugUnitTest lint${V_CAP}${BUILD_TYPE_CAP})"
        "${REPO_ROOT}/apps/android/gradlew" -p "${REPO_ROOT}/apps/android" \
            "-PandroidAbis=${ANDROID_ABIS}" \
            "test${V_CAP}DebugUnitTest" "lint${V_CAP}${BUILD_TYPE_CAP}" --no-daemon
    else
        echo "Skipping Gradle checks for ${v} (--skip-checks)."
    fi

    echo ""
    echo "==> Building APK for ${v} (assemble${V_CAP}${BUILD_TYPE_CAP}, ABIs=${ANDROID_ABIS})"
    "${REPO_ROOT}/apps/android/gradlew" -p "${REPO_ROOT}/apps/android" \
        "-PandroidAbis=${ANDROID_ABIS}" \
        "assemble${V_CAP}${BUILD_TYPE_CAP}" --no-daemon

    apk_path="${REPO_ROOT}/apps/android/app/build/outputs/apk/${flavor_dir}/${BUILD_TYPE_LOW}/app-${flavor_dir}-${BUILD_TYPE_LOW}.apk"
    if [[ ! -f "${apk_path}" ]]; then
        echo "Error: expected APK not found: ${apk_path}" >&2
        exit 1
    fi

    # Verify APK contains expected variant .so for each requested ABI and rejects any other libandroid_bridge*.so.
    python3 -c '
import fnmatch, sys, zipfile
apk, expected_so = sys.argv[1], sys.argv[2]
abis = sys.argv[3:]
with zipfile.ZipFile(apk) as z:
    names = z.namelist()
for abi in abis:
    req = f"lib/{abi}/{expected_so}"
    if req not in names:
        sys.stderr.write(f"Error: {apk} missing expected library {req}\n")
        sys.exit(1)
foreign = [
    n for n in names
    if n.startswith("lib/") and n.endswith(".so")
    and fnmatch.fnmatch(n.rsplit("/", 1)[-1], "libandroid_bridge*.so")
    and n.rsplit("/", 1)[-1] != expected_so
]
if foreign:
    sys.stderr.write(f"Error: {apk} contains foreign or legacy bridge libraries: {foreign}\n")
    sys.exit(1)
' "${apk_path}" "${expected_so}" "${REQUESTED_ABIS[@]}"

    # Verify 16KB ELF LOAD alignment on every .so inside the APK.
    if [[ -n "${READELF_BIN}" ]]; then
        tmp_so_dir="${TMP_ROOT}/${v}"
        mkdir -p "${tmp_so_dir}"
        python3 -c '
import sys, zipfile
apk, out = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(apk) as z:
    for n in z.namelist():
        if n.startswith("lib/") and n.endswith(".so"):
            z.extract(n, out)
' "${apk_path}" "${tmp_so_dir}"
        so_failed=0
        while IFS= read -r so_file; do
            [[ -z "${so_file}" ]] && continue
            rel_so="${so_file#"${tmp_so_dir}/"}"
            load_lines="$("${READELF_BIN}" -lW "${so_file}" | awk '$1 == "LOAD"')"
            if [[ -z "${load_lines}" ]]; then
                echo "Error: no LOAD segments found in APK library ${rel_so}" >&2
                so_failed=1
                continue
            fi
            file_failed=0
            while IFS= read -r line; do
                [[ -z "${line}" ]] && continue
                align_hex="$(awk '{print $NF}' <<< "${line}")"
                if [[ ! "${align_hex}" =~ ^0x[0-9a-fA-F]+$ ]]; then
                    echo "Error: unable to parse LOAD alignment from '${line}' in APK library ${rel_so}" >&2
                    file_failed=1
                    continue
                fi
                align_dec=$((align_hex))
                if (( align_dec < 0x4000 )); then
                    echo "Error: APK library ${rel_so} has LOAD alignment ${align_hex} (< 0x4000)!" >&2
                    file_failed=1
                fi
            done <<< "${load_lines}"
            if (( file_failed != 0 )); then
                so_failed=1
            else
                echo "  Verified 16KB alignment: ${rel_so}"
            fi
        done < <(find "${tmp_so_dir}" -name '*.so' | sort)
        if (( so_failed != 0 )); then
            exit 1
        fi
    else
        echo "Warning: llvm-readelf not found under ${NDK_DIR}/toolchains/llvm/prebuilt/*/bin; skipping APK 16KB alignment check." >&2
    fi

    if [[ -n "${APKSIGNER_BIN}" ]]; then
        "${APKSIGNER_BIN}" verify --print-certs "${apk_path}"
        echo "  Verified APK signature with apksigner (${APKSIGNER_BIN})"
    else
        echo "Warning: apksigner not found under ${ANDROID_HOME}/build-tools; skipping signature check." >&2
    fi

    BUILT_APKS+=("${apk_path}")
done

echo ""
echo "Built Android APKs:"
for apk_path in "${BUILT_APKS[@]}"; do
    apk_size="$(du -h "${apk_path}" | awk '{print $1}')"
    echo "  ${apk_path} (${apk_size})"
done
