#!/bin/bash
# Build a local offline probe from a separate, pinned Horizon checkout.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
src=$(cd "${1:?Pass the Horizon checkout and device or simulator}" && pwd)
case ${2:-device} in
    device) sdk=iphoneos; target=aarch64-apple-ios; arch=arm64-apple-ios17.0 ;;
    simulator) sdk=iphonesimulator; target=aarch64-apple-ios-sim; arch=arm64-apple-ios17.0-simulator ;;
    *) echo 'Choose device or simulator' >&2; exit 2 ;;
esac
pin=4e159faaf5f882b33a205a520631c2f12ee1f5d9
if [[ $(git -C "$src" rev-parse HEAD) != "$pin" ]]; then
    echo "Expected Horizon at $pin" >&2
    exit 1
fi
export IPHONEOS_DEPLOYMENT_TARGET=17.0
SDKROOT=$(xcrun --sdk "$sdk" --show-sdk-path)
export SDKROOT
out="$here/../../target/ios/$sdk"
mkdir -p "$out"
out=$(cd "$out" && pwd)
runtime="$out/$target/release/libhorizon_ios.dylib"
# Apply the launch observer only to an isolated copy of the pinned source.
# An older framework cannot signal that a world has been presented.
stage=$(mktemp -d "$out/stage.XXXXXX")
trap 'rm -rf -- "$stage"' EXIT
app="$stage/Payload/Frogspawn.app"
framework="$app/Frameworks/HorizonGame.framework"
mkdir -p "$framework"
cp "$here/Info.plist" "$app/"
xcrun --sdk "$sdk" actool "$here/Assets.xcassets" --compile "$app" \
    --platform "$sdk" --target-device iphone --app-icon AppIcon \
    --minimum-deployment-target "$IPHONEOS_DEPLOYMENT_TARGET" \
    --output-partial-info-plist "$stage/icons.plist"
(cd "$stage" && /usr/libexec/PlistBuddy -c "Merge icons.plist" "$app/Info.plist")
# Fail early on an incomplete icon catalog, before compiling the runtime.
test -s "$app/Assets.car"
plutil -extract CFBundleIcons.CFBundlePrimaryIcon.CFBundleIconName raw -o - "$app/Info.plist" | grep -Fx AppIcon
mkdir "$stage/runtime"
git -C "$src" archive "$pin" | tar -xf - -C "$stage/runtime"
(cd "$stage/runtime" && patch -p1 < "$here/launch.patch" &&
    cargo build --locked --release --target "$target" --target-dir "$out" -p horizon-ios)
mkdir -p "$app/data"
cp -R "$here/../../data/blocks" "$app/data/"
if [[ $sdk == iphonesimulator ]]; then
    plutil -replace CFBundleSupportedPlatforms.0 -string iPhoneSimulator "$app/Info.plist"
fi
cp "$runtime" "$framework/HorizonGame"
install_name_tool -id @rpath/HorizonGame.framework/HorizonGame "$framework/HorizonGame"
info="$framework/Info.plist"
plutil -create xml1 "$info"
plutil -insert CFBundleIdentifier -string io.github.Mars7x.FrogspawnPreview.HorizonGame "$info"
plutil -insert CFBundleExecutable -string HorizonGame "$info"
plutil -insert CFBundleName -string HorizonGame "$info"
plutil -insert CFBundlePackageType -string FMWK "$info"
plutil -insert CFBundleVersion -string 1 "$info"
plutil -insert CFBundleShortVersionString -string 0.1.0 "$info"
plutil -insert MinimumOSVersion -string "$IPHONEOS_DEPLOYMENT_TARGET" "$info"
xcrun --sdk "$sdk" clang -target "$arch" -isysroot "$SDKROOT" -O2 -fobjc-arc -fblocks \
    -c "$here/main.m" -o "$stage/bridge.o"
cargo rustc --manifest-path "$here/../../Cargo.toml" -p frogspawn --locked --release --target "$target" \
    --target-dir "$out" --bin frogspawn -- \
    -C "link-arg=$stage/bridge.o" -C "link-arg=-F$app/Frameworks" \
    -C link-arg=-framework -C link-arg=Security \
    -C link-arg=-framework -C link-arg=HorizonGame \
    -C link-arg=-Wl,-rpath,@executable_path/Frameworks -C link-arg=-Wl,-stack_size,0x4000000
cp "$out/$target/release/frogspawn" "$app/Frogspawn"
cp "$src/LICENSE" "$src/THIRD_PARTY_NOTICES.md" "$app/"
cp "$src/ios/THIRD_PARTY_NOTICES.md" "$app/iOS-NOTICES.md"
codesign --force --sign - "$framework"
codesign --force --sign - "$app"
if [[ $sdk == iphonesimulator ]]; then
    ditto "$app" "$out/Frogspawn.app"
    echo "$out/Frogspawn.app"
else
    (cd "$stage" && ditto -c -k --keepParent Payload FrogspawnPreview.ipa)
    mv "$stage/FrogspawnPreview.ipa" "$out/"
    echo "$out/FrogspawnPreview.ipa (requires device signing)"
fi
