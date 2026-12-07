#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ANDROID_DIR="${ROOT_DIR}/android"
APP_SRC="${ANDROID_DIR}/app/src/main"
BUILD_OUT="${ANDROID_DIR}/build"
DIST_DIR="${ROOT_DIR}/dist"

ANDROID_SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-/opt/android-sdk}}"
BUILD_TOOLS_VER="${ANDROID_BUILD_TOOLS_VER:-$(ls -1 "${ANDROID_SDK}/build-tools" | sort -V | tail -n 1)}"
BUILD_TOOLS="${ANDROID_SDK}/build-tools/${BUILD_TOOLS_VER}"
PLATFORM_VER="${ANDROID_PLATFORM_VER:-android-35}"
ANDROID_JAR="${ANDROID_SDK}/platforms/${PLATFORM_VER}/android.jar"

if [[ -z "${ANDROID_NDK_HOME:-}" ]]; then
  if [[ -d "${ANDROID_SDK}/ndk" ]]; then
    LATEST_NDK="$(ls -1 "${ANDROID_SDK}/ndk" | sort -V | tail -n 1)"
    export ANDROID_NDK_HOME="${ANDROID_SDK}/ndk/${LATEST_NDK}"
  fi
fi

echo "==> [1/6] Building native Rust Android core (libducklingweb.so) via cargo-ndk..."
cd "${ROOT_DIR}"
cargo ndk \
  -t arm64-v8a \
  -t armeabi-v7a \
  -t x86_64 \
  -o "${APP_SRC}/jniLibs" \
  build --release --lib

STRIP_BIN="$(find "${ANDROID_NDK_HOME}" -name "llvm-strip" | head -n 1 || true)"
if [[ -n "${STRIP_BIN}" ]]; then
  find "${APP_SRC}/jniLibs" -name "*.so" -exec "${STRIP_BIN}" --strip-unneeded {} +
fi

echo "==> [2/6] Compiling Android resources with aapt2..."
rm -rf "${BUILD_OUT}"
mkdir -p "${BUILD_OUT}/compiled_res" "${BUILD_OUT}/gen" "${BUILD_OUT}/classes" "${BUILD_OUT}/dex" "${BUILD_OUT}/apk_stage" "${DIST_DIR}"

"${BUILD_TOOLS}/aapt2" compile \
  --dir "${APP_SRC}/res" \
  -o "${BUILD_OUT}/compiled_res/resources.zip"

"${BUILD_TOOLS}/aapt2" link \
  -I "${ANDROID_JAR}" \
  --manifest "${APP_SRC}/AndroidManifest.xml" \
  --java "${BUILD_OUT}/gen" \
  --min-sdk-version 26 \
  --target-sdk-version 35 \
  -o "${BUILD_OUT}/base.apk" \
  "${BUILD_OUT}/compiled_res/resources.zip"

echo "==> [3/6] Compiling Java Activity & JNI Bridge with javac..."
find "${APP_SRC}/java" "${BUILD_OUT}/gen" -name "*.java" > "${BUILD_OUT}/sources.txt"
javac \
  --release 11 \
  -cp "${ANDROID_JAR}" \
  -d "${BUILD_OUT}/classes" \
  @"${BUILD_OUT}/sources.txt"

echo "==> [4/6] Converting bytecode to DEX with d8..."
find "${BUILD_OUT}/classes" -name "*.class" > "${BUILD_OUT}/classes.txt"
"${BUILD_TOOLS}/d8" \
  --lib "${ANDROID_JAR}" \
  --min-api 26 \
  --release \
  --output "${BUILD_OUT}/dex" \
  @"${BUILD_OUT}/classes.txt"

echo "==> [5/6] Packaging native Rust libraries & DEX into universal APK..."
cp "${BUILD_OUT}/base.apk" "${BUILD_OUT}/unsigned.apk"
cp "${BUILD_OUT}/dex/classes.dex" "${BUILD_OUT}/apk_stage/classes.dex"
mkdir -p "${BUILD_OUT}/apk_stage/lib"
cp -r "${APP_SRC}/jniLibs/"* "${BUILD_OUT}/apk_stage/lib/"

python3 - "${BUILD_OUT}/unsigned.apk" "${BUILD_OUT}/apk_stage" <<'PY'
import os, sys, zipfile

apk_path = sys.argv[1]
stage_dir = sys.argv[2]

with zipfile.ZipFile(apk_path, "a") as zf:
    dex_file = os.path.join(stage_dir, "classes.dex")
    zf.write(dex_file, "classes.dex", compress_type=zipfile.ZIP_DEFLATED)
    lib_root = os.path.join(stage_dir, "lib")
    for root, _, files in os.walk(lib_root):
        for f in sorted(files):
            if not f.endswith(".so"):
                continue
            full = os.path.join(root, f)
            rel = os.path.relpath(full, stage_dir).replace("\\", "/")
            # Store .so libraries compressed cleanly (or uncompressed 16KB aligned via zipalign)
            zf.write(full, rel, compress_type=zipfile.ZIP_DEFLATED)
PY

"${BUILD_TOOLS}/zipalign" -f -p 4 \
  "${BUILD_OUT}/unsigned.apk" \
  "${BUILD_OUT}/aligned.apk"

echo "==> [6/6] Signing APK (v1 + v2 + v3 signatures) with apksigner..."
KEYSTORE="${BUILD_OUT}/duckling-release.keystore"
KEY_PASS="${ANDROID_KEYSTORE_PASS:-ducklingweb2026}"
KEY_ALIAS="${ANDROID_KEY_ALIAS:-duckling}"

if [[ -n "${ANDROID_KEYSTORE_PATH:-}" && -f "${ANDROID_KEYSTORE_PATH}" ]]; then
  KEYSTORE="${ANDROID_KEYSTORE_PATH}"
else
  keytool -genkeypair \
    -v \
    -keystore "${KEYSTORE}" \
    -alias "${KEY_ALIAS}" \
    -keyalg RSA \
    -keysize 2048 \
    -validity 10000 \
    -storepass "${KEY_PASS}" \
    -keypass "${KEY_PASS}" \
    -dname "CN=ducklingWeb, OU=The duckling Group, O=Duckling, L=Berlin, ST=Berlin, C=DE" >/dev/null 2>&1
fi

FINAL_APK="${DIST_DIR}/ducklingWeb-android-universal.apk"
"${BUILD_TOOLS}/apksigner" sign \
  --ks "${KEYSTORE}" \
  --ks-key-alias "${KEY_ALIAS}" \
  --ks-pass "pass:${KEY_PASS}" \
  --key-pass "pass:${KEY_PASS}" \
  --v1-signing-enabled true \
  --v2-signing-enabled true \
  --v3-signing-enabled true \
  --out "${FINAL_APK}" \
  "${BUILD_OUT}/aligned.apk"

"${BUILD_TOOLS}/apksigner" verify --verbose "${FINAL_APK}"
ls -lh "${FINAL_APK}"
echo "==> Done! Signed Android APK ready at: ${FINAL_APK}"
