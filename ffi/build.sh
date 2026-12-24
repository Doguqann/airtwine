#!/usr/bin/env bash
# Builds the core for phones and the Kotlin side of the bridge.
# Usage: ffi/build.sh [arm64-v8a] [armeabi-v7a] [x86_64]
# Finds the NDK in ANDROID_NDK_HOME, or the newest one in the Android SDK.
# KOTLIN=no leaves the bridge as it is.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
main=android/app/src/main

case "$(uname -s)" in
    Linux) host=linux-x86_64 sdk="$HOME/Android/Sdk" library=libairtwine_ffi.so exe="" cmd="" ;;
    Darwin) host=darwin-x86_64 sdk="$HOME/Library/Android/sdk" library=libairtwine_ffi.dylib exe="" cmd="" ;;
    *) host=windows-x86_64 sdk="$(cygpath -m "$LOCALAPPDATA")/Android/Sdk" library=airtwine_ffi.dll exe=.exe cmd=.cmd ;;
esac
sdk="${ANDROID_HOME:-$sdk}"
ndk="${ANDROID_NDK_HOME:-$(ls -d "$sdk"/ndk/* 2>/dev/null | sort -V | tail -1)}"
tools="$ndk/toolchains/llvm/prebuilt/$host/bin"
[ -d "$tools" ] || { echo "no NDK found, set ANDROID_NDK_HOME" >&2; exit 1; }

if [ "${KOTLIN:-yes}" = yes ]; then
    cargo build -p airtwine-ffi --features bindgen
    "target/debug/uniffi-bindgen$exe" generate "target/debug/$library" \
        --language kotlin --no-format --out-dir "$main/java"
fi

for abi in "${@:-arm64-v8a}"; do
    case "$abi" in
        arm64-v8a) target=aarch64-linux-android clang=aarch64-linux-android29-clang ;;
        armeabi-v7a) target=armv7-linux-androideabi clang=armv7a-linux-androideabi29-clang ;;
        x86_64) target=x86_64-linux-android clang=x86_64-linux-android29-clang ;; # emulator
        *) echo "unknown: $abi" >&2; exit 1 ;;
    esac
    name="${target//-/_}"
    export "CC_$name=$tools/$clang$cmd" "AR_$name=$tools/llvm-ar$exe"
    export "CARGO_TARGET_$(echo "$name" | tr a-z A-Z)_LINKER=$tools/$clang$cmd"
    cargo build --release -p airtwine-ffi --lib --target "$target"
    mkdir -p "$main/jniLibs/$abi"
    cp "target/$target/release/libairtwine_ffi.so" "$main/jniLibs/$abi/"
done
