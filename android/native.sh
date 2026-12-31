#!/bin/bash
# Builds the shared core for Android into app/src/main/jniLibs. Needs ANDROID_HOME with the NDK, and
# the Rust targets. Usage: native.sh [armeabi-v7a arm64-v8a x86 x86_64]
set -e
cd "$(dirname "$0")"
mkdir -p app/src/main/assets
cargo run -q --locked -p ipanatv-core --example licences -- aarch64-linux-android ipanatv-android app/src/main/assets/licences.txt \
  "libVLC 3.7.8 of the VLC media player, https://code.videolan.org/videolan/libvlc-android" ../tools/LGPL-2.1.txt "Media3, AndroidX, Kotlin and Guava" Apache-2.0 \
  "Apps2Samsung 3.2.1 and TizenSdb, from which the installer for Samsung TVs learned its steps, https://github.com/Apps2Samsung/Apps2Samsung" ../tools/MIT-Apps2Samsung.txt \
  "samsung-tv-cert, the same, https://github.com/titlog/samsung-tv-cert" ../tools/MIT-samsung-tv-cert.txt
bin="$(ls -d "$ANDROID_HOME"/ndk/29.*/toolchains/llvm/prebuilt/*/bin | tail -1)"
for abi in ${@:-armeabi-v7a arm64-v8a}; do
  case $abi in
    armeabi-v7a) target=armv7-linux-androideabi clang=armv7a-linux-androideabi26-clang;;
    arm64-v8a) target=aarch64-linux-android clang=aarch64-linux-android26-clang;;
    x86) target=i686-linux-android clang=i686-linux-android26-clang;;
    x86_64) target=x86_64-linux-android clang=x86_64-linux-android26-clang;;
  esac
  name=${target//-/_}
  export "CC_$name=$bin/$clang" "AR_$name=$bin/llvm-ar" "CARGO_TARGET_${name^^}_LINKER=$bin/$clang"
  cargo build --profile android --locked -p ipanatv-android --target $target
  mkdir -p app/src/main/jniLibs/$abi
  cp ../target/$target/android/libipanatv.so app/src/main/jniLibs/$abi/
done
