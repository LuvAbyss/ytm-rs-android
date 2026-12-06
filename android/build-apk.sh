#!/usr/bin/env bash
# Builds the Android app: cargo-apk's APK, plus what cargo-apk can't put in one. That is the
# app's own Java (the sign-in window and the playback service, compiled to classes.dex by
# build.rs) and the playback service's <service> in the manifest. Without them the app runs,
# but its music stops with the screen off and sign-in has no window.
#
#   android/build-apk.sh             debug build:   target/debug/apk/ytm-rs.apk
#   android/build-apk.sh --release   release build: target/release/apk/ytm-rs.apk
#
# Arguments go on to `cargo apk build`. Needs what that needs, plus ANDROID_HOME (the SDK,
# with build-tools and a platform) and a JDK (JAVA_HOME, else java on PATH). Release builds
# are signed with CARGO_APK_RELEASE_KEYSTORE and CARGO_APK_RELEASE_KEYSTORE_PASSWORD, as
# cargo-apk does; debug builds with the SDK's debug key.
set -euo pipefail

cd "$(dirname "$0")/.."
# The desktop's release profile (fat LTO, one codegen unit) re-optimizes the whole app as
# one piece, about ten minutes on each build. For the phone, thin LTO over 16 units: much
# the same app, in a few minutes. Set either variable to override.
export CARGO_PROFILE_RELEASE_LTO="${CARGO_PROFILE_RELEASE_LTO:-thin}"
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS="${CARGO_PROFILE_RELEASE_CODEGEN_UNITS:-16}"
cargo apk build -p ytm-rs-android "$@"

profile=debug
for arg in "$@"; do
    if [ "$arg" = --release ]; then profile=release; fi
done
apk="target/$profile/apk"
sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:?set ANDROID_HOME to the Android SDK}}"
tools="$(ls -d "$sdk"/build-tools/* | sort -V | tail -n 1)"
android_jar="$(ls -d "$sdk"/platforms/android-* | sort -V | tail -n 1)/android.jar"
tool() { if [ -e "$tools/$1.exe" ]; then echo "$tools/$1.exe"; else echo "$tools/$1"; fi; }
java="${JAVA_HOME:+$JAVA_HOME/bin/}java"
# The newest, if older builds of the crate left theirs.
dex="$(ls -t $(find "target/aarch64-linux-android/$profile/build" -path '*/out/classes.dex') | head -n 1)"

work="$apk/full"
rm -rf "$work"
mkdir -p "$work/lib"
cp -r "$apk/lib/." "$work/lib/"
cp "$dex" "$work/classes.dex"
service='<service android:name="io.github.grapedjuice.ytmrs.PlaybackService" android:foregroundServiceType="mediaPlayback" android:exported="false"/>'
# Each build installs over the last as an update: Android wants a higher versionCode than
# the one installed (cargo-apk's comes from the crate version alone). Minutes since 1970
# keep rising, and stay under Android's limit of 2100000000 until the year 5900.
version_code=$(( $(date +%s) / 60 ))
sed -e 's/android:hasCode="false"/android:hasCode="true"/' -e "s#</application>#$service</application>#" \
    -e "s/android:versionCode=\"[0-9]*\"/android:versionCode=\"$version_code\"/" \
    "$apk/AndroidManifest.xml" > "$work/AndroidManifest.xml"
grep -q 'hasCode="true"' "$work/AndroidManifest.xml" && grep -q PlaybackService "$work/AndroidManifest.xml" \
    && grep -q "versionCode=\"$version_code\"" "$work/AndroidManifest.xml" \
    || { echo "build-apk.sh: cargo-apk's manifest has changed; update the edits here" >&2; exit 1; }

"$(tool aapt)" package -f -F "$work/unaligned.apk" -M "$work/AndroidManifest.xml" -S android/res -I "$android_jar"
# Added from inside $work, so they land at lib/... and classes.dex in the APK.
(cd "$work" && "$(tool aapt)" add unaligned.apk classes.dex lib/*/*.so)
"$(tool zipalign)" -f 4 "$work/unaligned.apk" "$apk/ytm-rs.apk"

if [ "$profile" = release ]; then
    ks="${CARGO_APK_RELEASE_KEYSTORE:?set CARGO_APK_RELEASE_KEYSTORE}"
    pass="${CARGO_APK_RELEASE_KEYSTORE_PASSWORD:?set CARGO_APK_RELEASE_KEYSTORE_PASSWORD}"
else
    ks="$HOME/.android/debug.keystore"
    pass=android
fi
"$java" -jar "$tools/lib/apksigner.jar" sign --ks "$ks" --ks-pass "pass:$pass" "$apk/ytm-rs.apk"
echo "$apk/ytm-rs.apk"
