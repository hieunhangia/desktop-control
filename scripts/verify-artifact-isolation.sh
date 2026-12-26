#!/usr/bin/env bash
set -euo pipefail

RELEASE=0
TREE_ONLY=0
SKIP_DESKTOP=0
SKIP_ANDROID=0
INCLUDE_WINDOWS=0
ALL_ABIS=0

usage() {
    cat <<EOF
Usage: $0 [options]

Enforce zero cross-variant leakage across Cargo dependency trees, source trees,
Desktop binaries (Linux ELF & optional Windows PE), Android native .so libraries,
and Android APKs.

Options:
  --release          Inspect release binaries/APKs instead of debug (default: debug)
  --tree-only        Run ONLY Cargo dependency tree + source isolation checks
  --skip-desktop     Skip Desktop binary byte-level scan
  --skip-android     Skip Android APK and .so deep scan
  --include-windows  Also scan target/x86_64-pc-windows-msvc/{debug,release}/{gewibu,gehihi}-voice-device-control.exe
  --all-abis         Require both arm64-v8a and x86_64 .so entries in APKs (default: arm64-v8a)
  -h, --help         Show this help message and exit
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --release)
            RELEASE=1
            shift
            ;;
        --tree-only)
            TREE_ONLY=1
            shift
            ;;
        --skip-desktop)
            SKIP_DESKTOP=1
            shift
            ;;
        --skip-android)
            SKIP_ANDROID=1
            shift
            ;;
        --include-windows)
            INCLUDE_WINDOWS=1
            shift
            ;;
        --all-abis)
            ALL_ABIS=1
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

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${REPO_ROOT}"

PROFILE="debug"
if [[ "${RELEASE}" -eq 1 ]]; then
    PROFILE="release"
fi

# ---------------------------------------------------------------------------
# 1. Cargo dependency tree isolation (always runs)
# ---------------------------------------------------------------------------
echo "==> [1/4] Cargo dependency tree isolation"

check_cargo_tree() {
    local pkg="$1"
    local forbidden_re="$2"
    local tree_out matches
    tree_out="$(cargo tree --locked -p "${pkg}" -e features)"
    matches="$(printf '%s\n' "${tree_out}" | grep -E "${forbidden_re}" || true)"
    if [[ -n "${matches}" ]]; then
        echo "Error: Cargo dependency tree leak detected in '${pkg}' (pattern: ${forbidden_re}):" >&2
        printf '%s\n' "${matches}" >&2
        exit 1
    fi
    echo "  PASS: ${pkg} dependency tree is isolated"
}

check_cargo_tree "gehihi-voice-device-control" \
    'variant-gewibu-voice-device-control|avatar-core|avatar-wgpu|voice-fx|playback-reference|cursor-tracking|\bglam\b|\bgltf\b|\bzip\b|agent-tools feature "avatar"'
check_cargo_tree "gewibu-voice-device-control" \
    'variant-voice-device-control'
check_cargo_tree "android-bridge-voice-device-control" \
    'variant-gewibu-voice-device-control|voice-fx|playback-reference|avatar-core|avatar-wgpu|uniffi feature "cli"'
check_cargo_tree "android-bridge-gewibu-voice-device-control" \
    'variant-voice-device-control|playback-reference|avatar-core|avatar-wgpu|uniffi feature "cli"'
check_cargo_tree "android-bridge-core" \
    'variant-gewibu-voice-device-control|variant-voice-device-control|voice-fx|playback-reference|\buniffi\b'

# ---------------------------------------------------------------------------
# 2. Source-tree isolation (always runs)
# ---------------------------------------------------------------------------
echo "==> [2/4] Source-tree isolation"

python3 - "${REPO_ROOT}" <<'PY'
import os
import re
import sys

repo_root = sys.argv[1]

SKIP_DIRS = {"target", "build", "jniLibs", ".gradle", ".git"}

CHECKS = [
    (
        "shared core crates",
        [
            "crates/live-session",
            "platforms/android-bridge-core",
            "platforms/wayland",
            "platforms/windows",
            "platforms/desktop-common",
        ],
        r"gewibu-voice-device-control|gewibu voice device control|gehihi-voice-device-control|gehihi voice device control|variant_gewibu_voice_device_control|variant_voice_device_control|ja-jp-assistant-7|cô gái anime|chào senpai|giọng điệu trung lập",
    ),
    (
        "voice-device-control Rust crates",
        [
            "apps/gehihi-voice-device-control",
            "platforms/android-bridge-voice-device-control",
        ],
        r"gewibu|wibu|avatar[-_ ]?(core|wgpu|state|dir|model)|voice[-_ ]?fx|anime_cute|anime_soft|anime_bright|ja-jp-assistant-7|cô gái anime|chào senpai|xong rồi nè|mtoon\.wgsl|springbone",
    ),
    (
        "android shared main & proguard",
        [
            "apps/android/app/src/main",
            "apps/android/app/proguard-rules.pro",
        ],
        r"gewibu-voice-device-control|gewibu_voice_device_control|gewibu voice device control|gehihi-voice-device-control|gehihi_voice_device_control|gehihi voice device control|com\.gewibuvoicedevicecontrol|com\.gehihivoicedevicecontrol|android_bridge_gewibu_voice_device_control|android_bridge_voice_device_control|voicefx|voice_fx|anime_cute|anime_soft|anime_bright|ja-jp-assistant-7|cô gái anime|chào senpai|giọng điệu trung lập",
    ),
    (
        "android voiceDeviceControl flavor & bindings",
        [
            "apps/android/app/src/voiceDeviceControl",
            "apps/android/uniffi-bindings-voice-device-control",
        ],
        r"gewibu|wibu|voicefx|voice_fx|anime_cute|anime_soft|anime_bright|ja-jp-assistant-7|cô gái anime|chào senpai|xong rồi nè|section_settings_voice_fx|inputvoicefxpreset|containervoicefxoverrides",
    ),
    (
        "android gewibuVoiceDeviceControl flavor & bindings",
        [
            "apps/android/app/src/gewibuVoiceDeviceControl",
            "apps/android/uniffi-bindings-gewibu-voice-device-control",
        ],
        r"gehihi-voice-device-control|gehihi_voice_device_control|gehihivoicedevicecontrol|gehihi voice device control|variant_voice_device_control|android_bridge_voice_device_control|com\.gehihivoicedevicecontrol|giọng điệu trung lập",
    ),
]

def iter_files(rel_path):
    full = os.path.join(repo_root, rel_path)
    if not os.path.exists(full):
        sys.stderr.write(f"Error: expected source path missing: {rel_path}\n")
        sys.exit(1)
    if os.path.isfile(full):
        yield full
        return
    for root, dirs, files in os.walk(full):
        dirs[:] = sorted(d for d in dirs if d not in SKIP_DIRS)
        for name in sorted(files):
            if name.endswith((".so", ".jar", ".aar", ".png", ".webp", ".jpg", ".jpeg", ".bin", ".class")):
                continue
            yield os.path.join(root, name)

failed = False
for label, paths, pattern in CHECKS:
    regex = re.compile(pattern, re.IGNORECASE)
    hits = []
    for rel in paths:
        for fpath in iter_files(rel):
            try:
                with open(fpath, "r", encoding="utf-8") as f:
                    for lineno, line in enumerate(f, 1):
                        if regex.search(line):
                            rel_file = os.path.relpath(fpath, repo_root)
                            hits.append(f"  {rel_file}:{lineno}: {line.strip()[:200]}")
            except UnicodeDecodeError:
                continue
    if hits:
        sys.stderr.write(f"Error: source-tree leak detected in {label} (pattern: {pattern}):\n")
        for h in hits[:50]:
            sys.stderr.write(h + "\n")
        if len(hits) > 50:
            sys.stderr.write(f"  ... ({len(hits) - 50} more matches)\n")
        failed = True
    else:
        print(f"  PASS: {label} source tree is isolated")

if failed:
    sys.exit(1)
PY

if [[ "${TREE_ONLY}" -eq 1 ]]; then
    echo ""
    echo "Tree & source isolation checks passed (--tree-only)."
    exit 0
fi

# ---------------------------------------------------------------------------
# 3. Desktop binary byte-level scan
# ---------------------------------------------------------------------------
if [[ "${SKIP_DESKTOP}" -eq 0 ]]; then
    echo "==> [3/4] Desktop binary byte-level isolation scan (${PROFILE})"

    DESKTOP_TARGETS=(
        "voice-device-control:${REPO_ROOT}/target/${PROFILE}/gehihi-voice-device-control:linux"
        "gewibu-voice-device-control:${REPO_ROOT}/target/${PROFILE}/gewibu-voice-device-control:linux"
    )
    if [[ "${INCLUDE_WINDOWS}" -eq 1 ]]; then
        DESKTOP_TARGETS+=(
            "voice-device-control:${REPO_ROOT}/target/x86_64-pc-windows-msvc/${PROFILE}/gehihi-voice-device-control.exe:windows"
            "gewibu-voice-device-control:${REPO_ROOT}/target/x86_64-pc-windows-msvc/${PROFILE}/gewibu-voice-device-control.exe:windows"
        )
    fi

    MISSING_DESKTOP=0
    for entry in "${DESKTOP_TARGETS[@]}"; do
        IFS=":" read -r v bin_path tgt <<< "${entry}"
        if [[ ! -f "${bin_path}" ]]; then
            echo "Error: missing Desktop binary: ${bin_path}" >&2
            if [[ "${RELEASE}" -eq 1 ]]; then
                echo "Hint: build it with: bash scripts/build-desktop.sh --variant ${v} --target ${tgt} --release" >&2
            else
                echo "Hint: build it with: bash scripts/build-desktop.sh --variant ${v} --target ${tgt}" >&2
            fi
            MISSING_DESKTOP=1
        fi
    done
    if [[ "${MISSING_DESKTOP}" -ne 0 ]]; then
        exit 1
    fi

    python3 - "${REPO_ROOT}" "${PROFILE}" "${DESKTOP_TARGETS[@]}" <<'PY'
import re
import sys

repo_root = sys.argv[1]
profile = sys.argv[2]
entries = sys.argv[3:]

# In release builds with LTO, LLVM lowers the 5-byte `variant_voice_device_control::DEFAULT_VOICE.to_string()`
# ("Aoede") into inline x86_64 immediate stores:
#   mov byte ptr [reg+4], 'e'  ; c6 40..47 04 65
#   mov dword ptr [reg], 'Aoed'; c7 00..07 41 6f 65 64
INLINE_AOEDE_X86_64_RE = re.compile(
    rb"\xc6[\x40-\x47]\x04e\xc7[\x00-\x07]Aoed|\xc7[\x00-\x07]Aoed\xc6[\x40-\x47]\x04e"
)

RULES = {
    "voice-device-control": {
        "required": [
            "gehihi voice device control",
            "gehihi-voice-device-control",
            "Aoede",
            "giọng điệu trung lập",
        ],
        "forbidden": [
            "gewibu-voice-device-control",
            "gewibu_voice_device_control",
            "gewibu voice device control",
            "variant_gewibu_voice_device_control",
            "com.gewibuvoicedevicecontrol.android",
            "ja-jp-assistant-7",
            "anime_cute",
            "anime_soft",
            "anime_bright",
            "GEHIHI_VOICE_FX",
            "GEHIHI_AVATAR",
            "GEHIHI_VRM",
            "TOOL_SET_AVATAR_STATE",
            "set_avatar_state",
            "avatar_core",
            "avatar_wgpu",
            "VoiceFxProcessor",
            "VoiceFxSettings",
            "Xong rồi nè",
            "cô gái anime",
            "chào senpai",
            "mtoon.wgsl",
            "SpringBone",
        ],
    },
    "gewibu-voice-device-control": {
        "required": [
            "gewibu voice device control",
            "gewibu-voice-device-control",
            "ja-jp-assistant-7",
            "cô gái anime",
            "anime_cute",
            "set_avatar_state",
        ],
        "forbidden": [
            "gehihi-voice-device-control",
            "gehihi_voice_device_control",
            "gehihi voice device control",
            "variant_voice_device_control",
            "com.gehihivoicedevicecontrol.android",
            "giọng điệu trung lập",
            "Kết nối đã sẵn sàng. Hãy chào người dùng thật ngắn gọn",
        ],
    },
}

repo_root_posix = (repo_root + "/").encode("utf-8")
repo_root_win = (repo_root + "\\").encode("utf-8")
repo_root_nul = (repo_root + "\x00").encode("utf-8")
repo_target_posix = (repo_root + "/target/").encode("utf-8")
repo_target_win = (repo_root + "\\target\\").encode("utf-8")

failed = False
for entry in entries:
    variant, bin_path, tgt = entry.split(":", 2)
    rule = RULES[variant]
    with open(bin_path, "rb") as f:
        raw = f.read()

    # In unstripped debug builds, rustc/build-scripts embed the checkout directory path
    # (e.g. DW_AT_comp_dir "<REPO_ROOT>\0" or "<REPO_ROOT>/target/debug/build/...").
    # In release builds, third-party build scripts (e.g. glutin) may still embed OUT_DIR
    # ("<REPO_ROOT>/target/<triple>/release/build/..."). Mask ONLY exact path prefixes
    # so checkout names do not cause false positives while standalone strings and
    # "<REPO_ROOT>/apps/gewibu-voice-device-control/..." remain strictly caught.
    scan_data = raw
    masked_count = 0
    if profile == "debug":
        patterns = (
            (repo_root_posix, b"<REPO_ROOT>/"),
            (repo_root_win, b"<REPO_ROOT>\\"),
            (repo_root_nul, b"<REPO_ROOT>\x00"),
        )
    else:
        patterns = (
            (repo_target_posix, b"<REPO_ROOT>/target/"),
            (repo_target_win, b"<REPO_ROOT>\\target\\"),
        )
    for pat, repl in patterns:
        c = scan_data.count(pat)
        if c:
            scan_data = scan_data.replace(pat, repl)
            masked_count += c

    missing_req = []
    notes = []
    for m in rule["required"]:
        if m.encode("utf-8") in raw:
            continue
        if m == "Aoede" and profile == "release" and INLINE_AOEDE_X86_64_RE.search(raw):
            notes.append("Aoede matched as x86_64 inline immediate store")
            continue
        missing_req.append(m)
    found_forb = []
    for m in rule["forbidden"]:
        needle = m.encode("utf-8")
        idx = scan_data.find(needle)
        if idx != -1:
            snippet = scan_data[max(0, idx - 32):idx + len(needle) + 32]
            found_forb.append((m, snippet))

    if missing_req or found_forb:
        sys.stderr.write(f"Error: Desktop binary isolation failed for {bin_path} ({variant}/{tgt}):\n")
        for m in missing_req:
            sys.stderr.write(f"  MISSING required marker: {m!r}\n")
        for m, snippet in found_forb:
            sys.stderr.write(f"  FORBIDDEN marker found: {m!r} (context: {snippet!r})\n")
        failed = True
    else:
        if masked_count:
            notes.append(f"masked {masked_count} exact <REPO_ROOT> path prefix(es)")
        note = f" ({'; '.join(notes)})" if notes else ""
        print(f"  PASS: {bin_path} ({variant}/{tgt}){note}")

if failed:
    sys.exit(1)
PY
else
    echo "==> [3/4] Skipping Desktop binary scan (--skip-desktop)"
fi

# ---------------------------------------------------------------------------
# 4. Android APK & .so deep scan
# ---------------------------------------------------------------------------
if [[ "${SKIP_ANDROID}" -eq 0 ]]; then
    echo "==> [4/4] Android APK & .so deep isolation scan (${PROFILE})"

    VDC_APK="${REPO_ROOT}/apps/android/app/build/outputs/apk/voiceDeviceControl/${PROFILE}/app-voiceDeviceControl-${PROFILE}.apk"
    GEWIBU_APK="${REPO_ROOT}/apps/android/app/build/outputs/apk/gewibuVoiceDeviceControl/${PROFILE}/app-gewibuVoiceDeviceControl-${PROFILE}.apk"

    RELEASE_HINT=""
    if [[ "${RELEASE}" -eq 1 ]]; then
        RELEASE_HINT=" --release"
    fi
    ABIS_HINT=""
    if [[ "${ALL_ABIS}" -eq 1 ]]; then
        ABIS_HINT=" --all-abis"
    fi

    MISSING_APK=0
    if [[ ! -f "${GEWIBU_APK}" ]]; then
        echo "Error: missing Android APK: ${GEWIBU_APK}" >&2
        echo "Hint: build it with: bash scripts/build-android-apk.sh --variant gewibu-voice-device-control${RELEASE_HINT}${ABIS_HINT}" >&2
        MISSING_APK=1
    fi
    if [[ ! -f "${VDC_APK}" ]]; then
        echo "Error: missing Android APK: ${VDC_APK}" >&2
        echo "Hint: build it with: bash scripts/build-android-apk.sh --variant voice-device-control${RELEASE_HINT}${ABIS_HINT}" >&2
        MISSING_APK=1
    fi
    if [[ "${MISSING_APK}" -ne 0 ]]; then
        exit 1
    fi

    # Auto-discover aapt2 (PATH first, then $ANDROID_HOME/build-tools/)
    AAPT2_BIN=""
    if command -v aapt2 >/dev/null 2>&1; then
        AAPT2_BIN="$(command -v aapt2)"
    else
        ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
        if [[ -d "${ANDROID_HOME}/build-tools" ]]; then
            AAPT2_BIN="$(find "${ANDROID_HOME}/build-tools" -maxdepth 2 -name aapt2 -type f -executable 2>/dev/null | sort -V | tail -n 1 || true)"
        fi
    fi

    REQUESTED_ABIS=(arm64-v8a)
    if [[ "${ALL_ABIS}" -eq 1 ]]; then
        REQUESTED_ABIS=(arm64-v8a x86_64)
    fi

    python3 - "${REPO_ROOT}" "${PROFILE}" "${AAPT2_BIN}" "${GEWIBU_APK}" "${VDC_APK}" "${REQUESTED_ABIS[@]}" <<'PY'
import re
import subprocess
import sys
import zipfile

repo_root = sys.argv[1]
profile = sys.argv[2]
aapt2_bin = sys.argv[3]
gewibu_apk = sys.argv[4]
vdc_apk = sys.argv[5]
abis = sys.argv[6:]

APK_RULES = {
    "voice-device-control": {
        "path": vdc_apk,
        "expected_so": "libandroid_bridge_voice_device_control.so",
        "forbidden_sos": ["libandroid_bridge_gewibu_voice_device_control.so", "libandroid_bridge.so"],
        "package": "com.gehihivoicedevicecontrol.android",
        "label": "gehihi voice device control",
        "required_so": [
            "android_bridge_voice_device_control",
            "gehihi-voice-device-control",
            "Aoede",
            "giọng điệu trung lập",
        ],
        "required_dex_arsc": [
            "gehihi_voice_device_control_config",
            "gehihi_voice_device_control_agent",
            "com.gehihivoicedevicecontrol.android",
            "android_bridge_voice_device_control",
            "gehihi-voice-device-control",
            "gehihi voice device control",
        ],
        "forbidden": [
            "gewibu-voice-device-control",
            "gewibu_voice_device_control",
            "gewibu voice device control",
            "com.gewibuvoicedevicecontrol.android",
            "android_bridge_gewibu_voice_device_control",
            "AndroidVoiceFxConfig",
            "VoiceFxProcessor",
            "VoiceFxSettings",
            "anime_cute",
            "anime_soft",
            "anime_bright",
            "ja-jp-assistant-7",
            "cô gái anime",
            "chào senpai",
            "Xong rồi nè",
            "avatar_core",
            "avatar_wgpu",
            "section_settings_voice_fx",
            "inputVoiceFxPreset",
            "containerVoiceFxOverrides",
        ],
    },
    "gewibu-voice-device-control": {
        "path": gewibu_apk,
        "expected_so": "libandroid_bridge_gewibu_voice_device_control.so",
        "forbidden_sos": ["libandroid_bridge_voice_device_control.so", "libandroid_bridge.so"],
        "package": "com.gewibuvoicedevicecontrol.android",
        "label": "gewibu voice device control",
        "required_so": [
            "android_bridge_gewibu_voice_device_control",
            "gewibu-voice-device-control",
            "ja-jp-assistant-7",
            "cô gái anime",
            "anime_cute",
        ],
        "required_dex_arsc": [
            "gewibu_voice_device_control_config",
            "gewibu_voice_device_control_agent",
            "com.gewibuvoicedevicecontrol.android",
            "android_bridge_gewibu_voice_device_control",
            "gewibu-voice-device-control",
            "gewibu voice device control",
            "AndroidVoiceFxConfig",
        ],
        "forbidden": [
            "gehihi-voice-device-control",
            "gehihi_voice_device_control",
            "gehihi voice device control",
            "com.gehihivoicedevicecontrol.android",
            "android_bridge_voice_device_control",
            "giọng điệu trung lập",
            "Kết nối đã sẵn sàng. Hãy chào người dùng thật ngắn gọn",
            "avatar_core",
            "avatar_wgpu",
        ],
    },
}

repo_root_posix = (repo_root + "/").encode("utf-8")
repo_root_win = (repo_root + "\\").encode("utf-8")
repo_root_nul = (repo_root + "\x00").encode("utf-8")

def contains_utf8_or_utf16(data, text):
    if text.encode("utf-8") in data:
        return "utf-8"
    if text.encode("utf-16-le") in data:
        return "utf-16le"
    return None

def check_manifest_metadata(apk_path, zf, expected_pkg, expected_label):
    errors = []
    if aapt2_bin:
        proc = subprocess.run(
            [aapt2_bin, "dump", "badging", apk_path],
            capture_output=True,
            text=True,
        )
        if proc.returncode != 0:
            errors.append(f"aapt2 dump badging failed: {proc.stderr.strip()}")
            return errors
        out = proc.stdout
        m_pkg = re.search(r"package:\s+name='([^']+)'", out)
        actual_pkg = m_pkg.group(1) if m_pkg else None
        if actual_pkg != expected_pkg:
            errors.append(f"manifest package mismatch: expected {expected_pkg!r}, got {actual_pkg!r}")
        m_lbl = re.search(r"application-label:'([^']+)'", out)
        actual_lbl = m_lbl.group(1) if m_lbl else None
        if actual_lbl != expected_label:
            errors.append(f"manifest label mismatch: expected {expected_label!r}, got {actual_lbl!r}")
        return errors

    # Fallback when aapt2 is unavailable: binary UTF-16LE / UTF-8 scan of AndroidManifest.xml + resources.arsc
    manifest = zf.read("AndroidManifest.xml") if "AndroidManifest.xml" in zf.namelist() else b""
    arsc = zf.read("resources.arsc") if "resources.arsc" in zf.namelist() else b""
    if not contains_utf8_or_utf16(manifest, expected_pkg):
        errors.append(f"AndroidManifest.xml missing expected package {expected_pkg!r}")
    if not (contains_utf8_or_utf16(manifest, expected_label) or contains_utf8_or_utf16(arsc, expected_label)):
        errors.append(f"AndroidManifest.xml/resources.arsc missing expected label {expected_label!r}")
    return errors

failed = False
for variant, rule in APK_RULES.items():
    apk_path = rule["path"]
    errors = []
    masked_count = 0

    with zipfile.ZipFile(apk_path, "r") as zf:
        names = zf.namelist()

        # 1. ZIP .so entry check
        for abi in abis:
            req_so = f"lib/{abi}/{rule['expected_so']}"
            if req_so not in names:
                errors.append(f"missing required native library entry: {req_so}")
        for n in names:
            if n.startswith("lib/") and n.endswith(".so"):
                base = n.rsplit("/", 1)[-1]
                if base in rule["forbidden_sos"]:
                    errors.append(f"forbidden native library entry found: {n}")

        # 2. Manifest metadata check
        errors.extend(check_manifest_metadata(apk_path, zf, rule["package"], rule["label"]))

        # 3. Payload classification
        so_entries = [n for n in names if n.startswith("lib/") and n.endswith(".so")]
        dex_arsc_entries = [
            n for n in names
            if (n.startswith("classes") and n.endswith(".dex")) or n == "resources.arsc"
        ]
        scan_entries = [
            n for n in names
            if n.endswith(".so")
            or (n.startswith("classes") and n.endswith(".dex"))
            or n == "resources.arsc"
            or n == "AndroidManifest.xml"
            or n.startswith("res/")
        ]

        # Pre-load relevant blobs once per APK for fast multi-marker scanning
        so_blobs = [(n, zf.read(n)) for n in so_entries]
        dex_arsc_blobs = [(n, zf.read(n)) for n in dex_arsc_entries]
        all_blobs = {}
        for n, b in so_blobs:
            all_blobs[n] = b
        for n, b in dex_arsc_blobs:
            all_blobs[n] = b
        for n in scan_entries:
            if n not in all_blobs:
                all_blobs[n] = zf.read(n)

        # Required markers in .so
        for marker in rule["required_so"]:
            needle = marker.encode("utf-8")
            if not any(needle in b for _, b in so_blobs):
                errors.append(f"missing required .so marker: {marker!r}")

        # Required markers in DEX / resources.arsc
        for marker in rule["required_dex_arsc"]:
            if not any(contains_utf8_or_utf16(b, marker) for _, b in dex_arsc_blobs):
                errors.append(f"missing required DEX/resources.arsc marker: {marker!r}")

        # Forbidden markers across entire APK payload (UTF-8 and UTF-16LE)
        for entry_name, raw in all_blobs.items():
            scan_data = raw
            if profile == "debug" and entry_name.endswith(".so"):
                for pat, repl in (
                    (repo_root_posix, b"<REPO_ROOT>/"),
                    (repo_root_win, b"<REPO_ROOT>\\"),
                    (repo_root_nul, b"<REPO_ROOT>\x00"),
                ):
                    c = scan_data.count(pat)
                    if c:
                        scan_data = scan_data.replace(pat, repl)
                        masked_count += c

            for marker in rule["forbidden"]:
                enc = contains_utf8_or_utf16(scan_data, marker)
                if enc is not None:
                    needle = marker.encode(enc)
                    idx = scan_data.find(needle)
                    ctx = scan_data[max(0, idx - 24):idx + len(needle) + 24]
                    errors.append(
                        f"forbidden marker {marker!r} ({enc}) found in {entry_name} (context: {ctx!r})"
                    )

    if errors:
        sys.stderr.write(f"Error: Android APK isolation failed for {apk_path} ({variant}):\n")
        for e in errors:
            sys.stderr.write(f"  {e}\n")
        failed = True
    else:
        meta_src = "aapt2" if aapt2_bin else "manifest-bytes"
        note = f", masked {masked_count} exact <REPO_ROOT>/ debug .so path prefix(es)" if masked_count else ""
        print(f"  PASS: {apk_path} ({variant}, abis={','.join(abis)}, metadata={meta_src}{note})")

if failed:
    sys.exit(1)
PY
else
    echo "==> [4/4] Skipping Android APK & .so scan (--skip-android)"
fi

echo ""
echo "Artifact isolation verification passed!"
