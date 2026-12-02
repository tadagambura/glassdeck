#!/usr/bin/env bash
# Builds android/build/GlassDeck.apk with just the Android SDK and a JDK.
#   ANDROID_HOME=~/Android/Sdk ./android/build.sh
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
repo="$(dirname "$here")"
sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}"
bt="$(ls -d "$sdk"/build-tools/* | sort -V | tail -1)"
platform="$(ls -d "$sdk"/platforms/android-* | grep -E 'android-[0-9]+$' | sort -V | tail -1)"
jar="$platform/android.jar"
target="${platform##*-}"

version_name="$(sed -n "s/^const VERSION = '\(.*\)';/\1/p" "$repo/ui/app.js")"
version_code="$(git -C "$repo" rev-list --count HEAD 2>/dev/null || echo 1)"

out="$here/build"
rm -rf "$out"
mkdir -p "$out/classes" "$out/gen" "$out/dex" "$out/assets"

echo "build-tools $(basename "$bt"), android-$target, v$version_name ($version_code)"

# the UI ships inside the app
cp -r "$repo/ui/." "$out/assets/"

"$bt/aapt2" compile --dir "$here/res" -o "$out/res.zip"
"$bt/aapt2" link -I "$jar" --manifest "$here/AndroidManifest.xml" -o "$out/base.apk" \
  --java "$out/gen" -A "$out/assets" "$out/res.zip" \
  --min-sdk-version 29 --target-sdk-version "$target" \
  --version-code "$version_code" --version-name "$version_name"

# file lists go through @argfiles so paths with spaces work
find "$here/src" "$out/gen" -name '*.java' | sed 's/.*/"&"/' > "$out/sources.txt"
javac -nowarn --release 11 -classpath "$jar" -d "$out/classes" @"$out/sources.txt"
(cd "$out/classes" && "$bt/d8" --release --min-api 29 --lib "$jar" --output "$out/dex" $(find . -name '*.class'))

cp "$out/base.apk" "$out/unsigned.apk"
(cd "$out/dex" && zip -q "$out/unsigned.apk" classes.dex)
"$bt/zipalign" -f -p 4 "$out/unsigned.apk" "$out/aligned.apk"

# Signing key: $GLASSDECK_KEYSTORE if set (CI), else a local one made on first build.
ks="${GLASSDECK_KEYSTORE:-$here/glassdeck.keystore}"
pass="${GLASSDECK_KEYSTORE_PASS:-glassdeck}"
if [ ! -f "$ks" ]; then
  keytool -genkeypair -keystore "$ks" -storepass "$pass" -keypass "$pass" -alias glassdeck \
    -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=GlassDeck" >/dev/null 2>&1
fi
"$bt/apksigner" sign --ks "$ks" --ks-pass "pass:$pass" --ks-key-alias glassdeck --out "$out/GlassDeck.apk" "$out/aligned.apk"
"$bt/apksigner" verify "$out/GlassDeck.apk"
echo "built $out/GlassDeck.apk ($(du -h "$out/GlassDeck.apk" | cut -f1))"
